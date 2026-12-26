use crate::utils::checksum::{find_checksum, verify_download, FileChecksum};
use crate::utils::dytes::{DytesConfig, ExportEntry};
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

/// 按当前版本 checksums 过滤 exports：同一目标文件只保留与当前 checksum 匹配的条目，
/// 跳过历史版本遗留条目，避免旧文件覆盖新文件后在校验阶段被删除（dytes#53）。
pub fn select_current_exports<'a>(
    exports: &'a HashMap<String, ExportEntry>,
    checksums: &HashMap<String, FileChecksum>,
) -> Vec<(&'a String, &'a ExportEntry)> {
    let mut selected = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    for (source, entry) in exports {
        if let Some(expected) = find_checksum(&entry.file, checksums) {
            if let Some(entry_sha) = entry.sha256() {
                if entry_sha != expected.sha256 {
                    println!(
                        "  跳过旧版本导出条目: {}（{} 校验值不匹配当前版本）",
                        source, entry.file
                    );
                    continue;
                }
            }
        }
        if seen_files.insert(entry.file.clone()) {
            selected.push((source, entry));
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
    // 同一目标文件可能残留多个版本的 exports 条目（dytes#53）：只下载与当前版本
    // checksums 匹配的条目，避免旧版本文件覆盖新文件后校验失败删除目标文件。
    let mut selected = Vec::new();
    for item in &entries {
        if let Some(expected) =
            find_checksum(&item.entry.file, &remote_app_info.checksums)
        {
            if let Some(entry_sha) = item.entry.sha256() {
                if entry_sha != expected.sha256 {
                    println!(
                        "  跳过旧版本导出条目: {}（{} 校验值不匹配当前版本）",
                        item.source, item.entry.file
                    );
                    continue;
                }
            }
        }
        selected.push(*item);
    }
    if selected.is_empty() && !entries.is_empty() {
        anyhow::bail!(
            "exports 中没有与当前版本 checksums 匹配的导出条目: {}",
            name
        );
    }

    for item in &selected {
        let source = item.source;
        let entry = item.entry;
        let dest_filename = &entry.file;
        let base_path = crate::utils::platform::remote_base(
            &format!("webs/{}", name),
            &remote_app_info.version,
            item.platform,
        );
        let s3_path = format!("{}{}", base_path, dest_filename);
        // exports 的 value 可含子目录，下载目录必须取目标文件的父目录（I-23）。
        let target = crate::utils::export_path::resolve(Path::new(&web_dir), dest_filename);
        fs::create_dir_all(&target.dir)?;
        let dest_dir = target
            .dir
            .to_str()
            .context("Web 目录不是有效 UTF-8")?;

        let fallback_sha256 =
            crate::utils::checksum::find_checksum(dest_filename, &remote_app_info.checksums)
                .map(|checksum| checksum.sha256.as_str());
        let sha256 = entry.sha256().or(fallback_sha256).ok_or_else(|| {
            anyhow::anyhow!(
                "清单条目缺少 sha256，且 checksums 中没有 {} 的记录",
                dest_filename
            )
        })?;
        if entry.sha256().is_none() {
            println!(
                "  清单条目缺少 sha256，已从 checksums 回退: {}",
                dest_filename
            );
        }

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
        loader.push(vec![item.source.to_string(), item.entry.file.clone()]);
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
