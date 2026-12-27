use crate::utils::checksum::{verify_download, FileChecksum};
use crate::utils::dytes::{DytesConfig, ExportEntry};
use crate::update::env::get_app_dir;
use crate::update::executable;
use crate::update::loader::fetch_text;
use crate::update::lock::{get_package_version_from_lock, update_package_in_lock};
use crate::utils::version::{check_version, clean_declared as parse_version};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// 一次导出下载的映射：S3 文件名、本地入口名、内容摘要。
#[derive(Debug)]
struct ExportFile<'a> {
    s3_name: String,
    dest_name: &'a str,
    sha256: Option<&'a str>,
}

/// 计算实际要下载的文件：S3 文件名 → 本地文件名。
///
/// Lite 构建更新 `dytes` 自身时必须使用发布流程上传的 `dytes-lite.exe`，
/// 否则 `dytes update` 会把 Lite 覆盖成完整版。其它包沿用「文件名即入口名」。
fn export_files<'a>(
    name: &str,
    platform: &str,
    exports: &'a std::collections::HashMap<String, ExportEntry>,
    checksums: &'a std::collections::HashMap<String, FileChecksum>,
) -> Result<Vec<ExportFile<'a>>> {
    if crate::IS_LITE
        && name == "dytes"
        && crate::utils::platform::platform_os(platform) == Some("windows")
    {
        if let Some(entry) = exports
            .values()
            .find(|entry| entry.file.to_ascii_lowercase().ends_with(".exe"))
        {
            return Ok(vec![ExportFile {
                s3_name: "dytes-lite.exe".to_string(),
                dest_name: &entry.file,
                // Lite 产物不进入 `large/` 索引，按普通文件下载。
                sha256: None,
            }]);
        }
    }
    exports
        .values()
        .map(|entry| {
            let fallback_sha256 =
                crate::utils::checksum::find_checksum(&entry.file, checksums)
                    .map(|checksum| checksum.sha256.as_str());
            let sha256 = entry.sha256().or(fallback_sha256);
            if sha256.is_none() {
                println!(
                    "  清单条目与 checksums 均缺少 sha256，尝试按旧普通路径下载: {}",
                    entry.file
                );
            } else if entry.sha256().is_none() {
                println!(
                    "  清单条目缺少 sha256，已从 checksums 回退: {}",
                    entry.file
                );
            }
            Ok(ExportFile {
                s3_name: entry.file.clone(),
                dest_name: &entry.file,
                sha256,
            })
        })
        .collect()
}

pub async fn update_os_info(name: String, declared_version: String) -> Result<()> {
    println!("更新核心包: {} (声明版本 {})", name, declared_version);

    // 1. 获取远程包信息（使用 S3 路径）
    let s3_path = format!("core/{}/dytes.json", name);
    println!("  从 S3 获取: {}", s3_path);

    let remote_text = fetch_text(&s3_path)
        .await
        .with_context(|| format!("获取 {}/dytes.json 失败", name))?;
    let remote_app_info: DytesConfig = serde_json::from_str(&remote_text)
        .with_context(|| format!("解析 {}/dytes.json 失败", name))?;

    let platform = crate::utils::platform::current_platform();
    let Some((exports, platform_tag)) =
        crate::utils::platform::select_exports(&remote_app_info, &platform)
    else {
        anyhow::bail!("包 {} 未发布平台 {}", name, platform);
    };
    let base_path = crate::utils::platform::remote_base(
        &format!("core/{}", name),
        &remote_app_info.version,
        platform_tag,
    );

    println!("  远程版本: {}", remote_app_info.version);
    println!("  平台: {}", platform);
    println!("  导出文件: {:?}", exports);

    // Lite 构建更新 dytes 自身时改用 Lite 产物，避免被完整版覆盖。
    let files = export_files(&name, &platform, exports, &remote_app_info.checksums)?;
    if crate::IS_LITE && name == "dytes" {
        println!("  Lite 构建：使用产物 {:?}", files);
    }

    // 声明版本可能滞后于远程实际版本，以远程版本为准判断是否真的需要更新
    if let Ok(Some(lock_version)) = get_package_version_from_lock(&name) {
        if let (Some(local), Some(remote)) = (
            parse_version(&lock_version),
            parse_version(&remote_app_info.version),
        ) {
            if !check_version(&local, &remote) {
                println!("  已是最新版本 (v{})，跳过下载", local);
                // 兼容旧安装：下载时未设置执行位的 core 产物在此补一次。
                let app_dir = get_app_dir();
                for file in &files {
                    let path = format!("{}/{}", app_dir.trim_end_matches('/'), file.dest_name);
                    let _ = executable::ensure_executable_if_binary(Path::new(&path));
                }
                return Ok(());
            }
        }
    }

    // 2. 获取应用目录 - 直接放到 ./
    let app_dir = get_app_dir();
    fs::create_dir_all(&app_dir)?;

    // 3. 下载导出的文件（使用 S3 路径）
    let current_exe = std::env::current_exe().ok();
    for file in &files {
        let s3_filename = &file.s3_name;
        let dest_filename = file.dest_name;
        let s3_path = format!("{}{}", base_path, s3_filename);

        // 下载到 ./{文件名}，确保路径正确
        let dest_path = format!("{}/{}", app_dir.trim_end_matches('/'), dest_filename);
        let dest = Path::new(&dest_path);

        println!("  下载: {} -> {}", s3_path, dest_path);

        // 先下载到临时文件并校验，再通过 rename 替换目标；Windows 上运行中的
        // piksel.exe / cyctron.exe 不能直接覆盖。
        let temp_name = format!(".{}.download.{}", dest_filename, std::process::id());
        let temp_dir = Path::new(&app_dir).join(format!(".dytes-download-{}", std::process::id()));
        let temp_path = if file.sha256.is_some() {
            Path::new(&app_dir).join(&temp_name)
        } else {
            fs::create_dir_all(&temp_dir)?;
            temp_dir.join(dest_filename)
        };
        let _ = fs::remove_file(&temp_path);
        let result = match file.sha256 {
            Some(sha256) => {
                crate::update::large_download::download_export(
                    &s3_path,
                    &app_dir,
                    &temp_name,
                    sha256,
                )
                .await
            }
            None => {
                let temp_dir_str = temp_dir.to_str().context("临时目录不是有效 UTF-8")?;
                crate::update::large_download::download_plain(&s3_path, temp_dir_str, dest_filename)
                    .await
            }
        };
        if let Err(error) = result {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_dir_all(&temp_dir);
            anyhow::bail!("下载 {} 失败: {error:#}", dest_filename);
        }

        if let Err(error) = verify_download(&temp_path, s3_filename, &remote_app_info.checksums) {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(error);
        }
        if current_exe
            .as_ref()
            .is_some_and(|exe| paths_refer_to_same_file(exe, dest))
        {
            executable::cleanup_backup(dest);
        }
        if let Err(error) = executable::replace_file(&temp_path, dest) {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(error);
        }
        let _ = fs::remove_dir_all(&temp_dir);
        // S3 不保留执行位：cyctron / dytes / update 等 core 产物需要 0755。
        executable::ensure_executable_if_binary(dest)?;
        // Linux / macOS 的 .bin / .app 产物额外创建无后缀命令入口。
        executable::install_command_alias(Path::new(&app_dir), dest_filename)?;
        println!("  下载完成: {}", dest_filename);
    }

    // 4. 构建 loader 数据
    let mut loader = Vec::new();
    for file in &files {
        loader.push(vec![file.s3_name.clone(), file.dest_name.to_string()]);
    }

    // 5. 写入锁文件 - 使用 utils::lock
    update_package_in_lock(
        remote_app_info.uuid.as_deref(),
        &name,
        &remote_app_info.version,
        Some(&declared_version),
        "core",
        loader,
    )?;

    println!("  更新完成: {} v{}", name, remote_app_info.version);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn exports(source: &str, dest: &str) -> HashMap<String, ExportEntry> {
        let mut entry = ExportEntry::new(dest);
        entry.sha256 = Some("0".repeat(64));
        HashMap::from([(source.to_string(), entry)])
    }

    fn pairs(files: &[ExportFile<'_>]) -> Vec<(String, String)> {
        files
            .iter()
            .map(|file| (file.s3_name.clone(), file.dest_name.to_string()))
            .collect()
    }

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn lite_build_is_marked() {
        assert!(crate::IS_LITE, "lite/build.rs 应设置 DYTES_EDITION");
    }

    #[test]
    fn lite_uses_lite_binary_for_dytes() {
        let exports = exports("./dytes.exe", "dytes.exe");
        let no_checksums = HashMap::new();
        let files = export_files("dytes", "windows", &exports, &no_checksums).unwrap();
        if crate::IS_LITE {
            assert_eq!(
                pairs(&files),
                vec![("dytes-lite.exe".to_string(), "dytes.exe".to_string())]
            );
        } else {
            assert_eq!(
                pairs(&files),
                vec![("dytes.exe".to_string(), "dytes.exe".to_string())]
            );
        }
    }

    #[test]
    fn other_packages_keep_export_name() {
        let exports = exports("./cyctron.exe", "cyctron.exe");
        let no_checksums = HashMap::new();
        let files = export_files("cyctron", "windows", &exports, &no_checksums).unwrap();
        assert_eq!(
            pairs(&files),
            vec![("cyctron.exe".to_string(), "cyctron.exe".to_string())]
        );
    }

    #[test]
    fn falls_back_to_checksums_without_export_sha256() {
        let platform = crate::utils::platform::current_platform();
        let mut entry = ExportEntry::new("screen.bin");
        entry.sha256 = None;
        let exports = HashMap::from([("./target/release/screen".to_string(), entry)]);
        let checksums = HashMap::from([(
            format!("{platform}/screen.bin"),
            FileChecksum {
                sha256: "a".repeat(64),
                size: 1,
                sampled: false,
                sample_bytes: 0,
            },
        )]);
        let files = export_files("screen", &platform, &exports, &checksums).unwrap();
        assert_eq!(files[0].sha256.map(str::len), Some(64));
    }

    #[test]
    fn allows_plain_download_without_any_sha256() {
        let platform = crate::utils::platform::current_platform();
        let mut entry = ExportEntry::new("screen.bin");
        entry.sha256 = None;
        let exports = HashMap::from([("./target/release/screen".to_string(), entry)]);
        let no_checksums = HashMap::new();
        let files = export_files("screen", &platform, &exports, &no_checksums).unwrap();
        assert!(files[0].sha256.is_none());
    }
}
