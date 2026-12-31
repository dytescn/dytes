use crate::utils::checksum::{find_checksum, verify_download, FileChecksum};
use crate::utils::dytes::DytesConfig;
use crate::update::env::get_app_dir;
use crate::update::loader::fetch_text;
use crate::update::lock::{get_package_version_from_lock, update_package_in_lock};
use crate::utils::version::{check_version, clean_declared as parse_version};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Web 资源更新结果，包含是否需要执行 init 脚本
pub struct WebUpdateResult {
    pub package_name: String,
    pub web_dir: String,
    pub init_scripts: Vec<String>,
}

/// 选中的 Web 导出：目标文件、内容寻址 sha256 与来源条目名（日志与 loader 用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedWebExport {
    pub platform: Option<String>,
    pub source: String,
    pub file: String,
    pub sha256: String,
}

/// 按当前版本 checksums 选择 Web 导出条目。
///
/// 同一目标文件在清单的 `exports` 中可能残留多个历史版本条目（dytes#53），
/// 必须遍历该文件的全部条目，选出 sha256 与当前 checksums 匹配的那条；不能先用
/// `export_entries` 去重（HashMap 迭代顺序不确定，会随机命中旧版本条目并全部被跳过）。
/// 若清单只保留了历史条目（新版本改了同名文件但没追加导出条目），则回退到
/// checksums 中的内容寻址 sha256 下载当前版本；没有 checksums 记录时沿用条目自身 sha256。
pub fn select_web_exports(
    groups: &[crate::utils::platform::ExportGroup<'_>],
    checksums: &HashMap<String, FileChecksum>,
) -> Vec<SelectedWebExport> {
    let mut selected = Vec::new();
    let mut decided: HashSet<&str> = HashSet::new();
    for group in groups {
        for (source, entry) in group.exports {
            if !decided.insert(entry.file.as_str()) {
                continue;
            }
            let expected = find_checksum(&entry.file, checksums);
            // 1) 该文件的全部历史条目里，找与当前版本 checksums 匹配的一条
            let matched = group.exports.iter().find_map(|(candidate_source, candidate)| {
                if candidate.file.as_str() != entry.file.as_str() {
                    return None;
                }
                let sha = candidate.sha256()?;
                let expected = expected?;
                (sha == expected.sha256.as_str())
                    .then(|| (candidate_source.clone(), sha.to_string()))
            });
            if let Some((matched_source, sha256)) = matched {
                selected.push(SelectedWebExport {
                    platform: group.platform.map(str::to_string),
                    source: matched_source,
                    file: entry.file.clone(),
                    sha256,
                });
                continue;
            }
            // 2) 导出条目与当前版本不匹配：回退到 checksums 的内容寻址 sha256
            if let Some(expected) = expected {
                println!(
                    "  导出条目与当前版本校验值不匹配，改用清单 checksums: {}（{}）",
                    source, entry.file
                );
                selected.push(SelectedWebExport {
                    platform: group.platform.map(str::to_string),
                    source: source.clone(),
                    file: entry.file.clone(),
                    sha256: expected.sha256.clone(),
                });
                continue;
            }
            // 3) 没有 checksums 记录：沿用条目自身 sha256
            match entry.sha256() {
                Some(sha256) => selected.push(SelectedWebExport {
                    platform: group.platform.map(str::to_string),
                    source: source.clone(),
                    file: entry.file.clone(),
                    sha256: sha256.to_string(),
                }),
                None => println!("  跳过缺少 sha256 的导出条目: {}", source),
            }
        }
    }
    selected
}

pub async fn update_webs_info(
    name: String,
    declared_version: String,
) -> Result<Option<WebUpdateResult>> {
    println!("更新 Web 资源: {} (声明版本 {})", name, declared_version);

    // 1. 获取远程包信息（使用 S3 路径）
    let s3_path = format!("webs/{}/dytes.json", name);
    println!("  从 S3 获取: {}", s3_path);

    let remote_text = fetch_text(&s3_path)
        .await
        .with_context(|| format!("获取 webs/{}/dytes.json 失败", name))?;
    let remote_app_info: DytesConfig = serde_json::from_str(&remote_text)
        .with_context(|| format!("解析 webs/{}/dytes.json 失败", name))?;

    // 仅清单包：没有产物，只保存清单并登记版本。
    if remote_app_info.exports.is_empty() && remote_app_info.platform_exports.is_empty() {
        let app_dir = get_app_dir();
        let web_dir = format!("{}/web/{}", app_dir.trim_end_matches('/'), name);
        fs::create_dir_all(&web_dir)?;
        fs::write(format!("{}/dytes.json", web_dir), &remote_text)?;
        update_package_in_lock(
            remote_app_info.uuid.as_deref(),
            &name,
            &remote_app_info.version,
            Some(&declared_version),
            "web",
            Vec::new(),
        )?;
        println!(
            "  仅清单 Web 包已安装: {} v{}",
            name, remote_app_info.version
        );
        return Ok(None);
    }

    let platform = crate::utils::platform::current_platform();
    let Some(groups) =
        crate::utils::platform::select_export_groups(&remote_app_info, &platform)
    else {
        anyhow::bail!("包 {} 未发布平台 {}", name, platform);
    };
    let entries = crate::utils::platform::export_entries(&groups);

    println!("  远程版本: {}", remote_app_info.version);
    println!("  平台: {}", platform);
    println!(
        "  平台分类: {}",
        groups
            .iter()
            .map(|group| group.platform.unwrap_or("exports"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "  导出文件: {:?}",
        entries
            .iter()
            .map(|item| item.entry.file.as_str())
            .collect::<Vec<_>>()
    );

    // 依赖由 update::run::dytes 的依赖计划统一展开与排序，这里不再递归安装。

    // 声明版本可能滞后于远程实际版本，以远程版本为准判断是否真的需要更新
    if let Ok(Some(lock_version)) = get_package_version_from_lock(&name) {
        if let (Some(local), Some(remote)) = (
            parse_version(&lock_version),
            parse_version(&remote_app_info.version),
        ) {
            if !check_version(&local, &remote) {
                println!("  已是最新版本 (v{})，跳过下载", local);
                return Ok(None);
            }
        }
    }

    // 2. 获取应用目录 - web/{库名}/
    let app_dir = get_app_dir();
    let web_dir = format!("{}/web/{}", app_dir.trim_end_matches('/'), name);
    fs::create_dir_all(&web_dir)?;

    // 3. 下载导出的文件（使用 S3 路径）
    // 同一目标文件可能残留多个版本的 exports 条目（dytes#53）：按当前版本
    // checksums 选条目，必要时回退 checksums 的内容寻址 sha256。
    let selected = select_web_exports(&groups, &remote_app_info.checksums);
    if selected.is_empty() && !entries.is_empty() {
        anyhow::bail!(
            "exports 中没有与当前版本 checksums 匹配的导出条目: {}",
            name
        );
    }

    for item in &selected {
        let source = item.source.as_str();
        let dest_filename = &item.file;
        let base_path = crate::utils::platform::remote_base(
            &format!("webs/{}", name),
            &remote_app_info.version,
            item.platform.as_deref(),
        );
        let s3_path = format!("{}{}", base_path, dest_filename);
        // exports 的 value 可含子目录，下载目录必须取目标文件的父目录（I-23）。
        let target = crate::utils::export_path::resolve(Path::new(&web_dir), dest_filename);
        fs::create_dir_all(&target.dir)?;
        let dest_dir = target
            .dir
            .to_str()
            .context("Web 目录不是有效 UTF-8")?;

        let sha256 = item.sha256.as_str();

        // 下载前备份已有文件；校验失败时恢复，避免目标文件被删除。
        let backup = target.path.with_extension("bak");
        let has_backup = target.path.exists() && fs::copy(&target.path, &backup).is_ok();

        println!(
            "  下载: {} -> {}（条目: {}）",
            s3_path,
            target.path.display(),
            source
        );

        let result = async {
            crate::update::large_download::download_export(
                &s3_path,
                dest_dir,
                &target.name,
                sha256,
            )
            .await?;
            verify_download(&target.path, dest_filename, &remote_app_info.checksums)?;
            Ok::<(), anyhow::Error>(())
        }
        .await;

        match result {
            Ok(()) => {
                if has_backup {
                    let _ = fs::remove_file(&backup);
                }
                println!("  下载完成: {}", dest_filename);
            }
            Err(error) => {
                if has_backup {
                    let _ = fs::rename(&backup, &target.path);
                } else {
                    let _ = fs::remove_file(&target.path);
                }
                anyhow::bail!("下载 Web 资源 {} 失败: {error:#}", dest_filename);
            }
        }
    }

    // 4. 如果有 init 脚本，也走与主文件相同的内容寻址下载（#48）。
    for init_script in &remote_app_info.init {
        // init 值可能带 "./" 或子目录；对象名与本地目标都保留相对路径。
        let init_path = init_script.trim_start_matches("./");
        let target = crate::utils::export_path::resolve(Path::new(&web_dir), init_path);
        fs::create_dir_all(&target.dir)?;
        let dest_dir = target.dir.to_str().context("Web 目录不是有效 UTF-8")?;
        let init_group = groups
            .iter()
            .find(|group| {
                group.exports.values().any(|entry| {
                    entry.file == init_path
                        || Path::new(&entry.file).file_name()
                            == Path::new(init_path).file_name()
                })
            })
            .or_else(|| groups.first());
        let init_base_path = crate::utils::platform::remote_base(
            &format!("webs/{}", name),
            &remote_app_info.version,
            init_group.and_then(|group| group.platform),
        );
        let s3_path = format!("{}{}", init_base_path, init_path);
        // init 脚本通常也在 exports 中，发布后只保留 large/<sha>；
        // 清单条目没有独立 sha256 时从 checksums 回退。
        let sha256 = crate::utils::checksum::find_checksum(init_path, &remote_app_info.checksums)
            .map(|checksum| checksum.sha256.as_str())
            .ok_or_else(|| anyhow::anyhow!("init 脚本缺少 sha256: {}", init_path))?;

        println!("  下载初始化脚本: {} -> {}", s3_path, target.path.display());

        if let Err(error) =
            crate::update::large_download::download_export(&s3_path, dest_dir, &target.name, sha256)
                .await
        {
            anyhow::bail!("下载初始化脚本 {} 失败: {error:#}", init_script);
        }
        verify_download(&target.path, init_path, &remote_app_info.checksums)?;
    }

    // 5. 构建 loader 数据（仅包含当前版本选中的导出条目）
    let mut loader = Vec::new();
    for item in &selected {
        loader.push(vec![item.source.clone(), item.file.clone()]);
    }

    // 6. 写入锁文件
    update_package_in_lock(
        remote_app_info.uuid.as_deref(),
        &name,
        &remote_app_info.version,
        Some(&declared_version),
        "web",
        loader,
    )?;

    println!("  Web 资源下载完成: {} v{}", name, remote_app_info.version);

    // 7. 返回需要执行 init 脚本的信息
    if !remote_app_info.init.is_empty() {
        Ok(Some(WebUpdateResult {
            package_name: name,
            web_dir,
            init_scripts: remote_app_info.init,
        }))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::dytes::ExportEntry;
    use crate::utils::platform::ExportGroup;

    fn exports(items: &[(&str, &str, Option<&str>)]) -> HashMap<String, ExportEntry> {
        items
            .iter()
            .map(|(source, file, sha)| {
                (
                    source.to_string(),
                    ExportEntry {
                        file: file.to_string(),
                        sha256: sha.map(str::to_string),
                    },
                )
            })
            .collect()
    }

    fn checksum(sha: &str) -> FileChecksum {
        FileChecksum {
            sha256: sha.to_string(),
            size: 1,
            sampled: false,
            sample_bytes: 0,
        }
    }

    #[test]
    fn selects_matching_version_among_many_export_entries() {
        let table = exports(&[
            ("./assets/a_1.js", "app.js", Some("old")),
            ("./assets/a_2.js", "app.js", Some("new")),
            ("./setup.json", "setup.json", Some("setup")),
        ]);
        let checksums = HashMap::from([
            ("app.js".to_string(), checksum("new")),
            ("setup.json".to_string(), checksum("setup")),
        ]);
        let groups = vec![ExportGroup {
            platform: None,
            exports: &table,
        }];
        let selected = select_web_exports(&groups, &checksums);
        let app = selected
            .iter()
            .find(|item| item.file == "app.js")
            .expect("应选中 app.js");
        assert_eq!(app.sha256, "new");
        assert_eq!(app.source, "./assets/a_2.js");
        assert_eq!(selected.len(), 2);
    }

    #[test]
    fn falls_back_to_checksum_when_only_stale_entries_exist() {
        let table = exports(&[("./assets/old.js", "app.js", Some("stale"))]);
        let checksums = HashMap::from([("app.js".to_string(), checksum("current"))]);
        let groups = vec![ExportGroup {
            platform: None,
            exports: &table,
        }];
        let selected = select_web_exports(&groups, &checksums);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].file, "app.js");
        assert_eq!(selected[0].sha256, "current");
    }

    #[test]
    fn keeps_entry_sha_when_no_checksum_record() {
        let table = exports(&[("./assets/x.js", "x.js", Some("sha-x"))]);
        let groups = vec![ExportGroup {
            platform: None,
            exports: &table,
        }];
        let selected = select_web_exports(&groups, &HashMap::new());
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].sha256, "sha-x");
    }
}
