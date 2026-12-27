use crate::utils::checksum::verify_download;
use crate::utils::dytes::DytesConfig;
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
    let Some(groups) =
        crate::utils::platform::select_export_groups(&remote_app_info, &platform)
    else {
        anyhow::bail!("包 {} 未发布平台 {}", name, platform);
    };
    let exports = crate::utils::platform::export_entries(&groups);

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
        exports
            .iter()
            .map(|item| item.entry.file.as_str())
            .collect::<Vec<_>>()
    );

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
                for item in &exports {
                    let path = format!("{}/{}", app_dir.trim_end_matches('/'), item.entry.file);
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
    for item in &exports {
        let dest_filename = &item.entry.file;
        let base_path = crate::utils::platform::remote_base(
            &format!("core/{}", name),
            &remote_app_info.version,
            item.platform,
        );
        let s3_path = format!("{}{}", base_path, dest_filename);

        // 下载到 ./{文件名}，确保路径正确
        let dest_path = format!("{}/{}", app_dir.trim_end_matches('/'), dest_filename);
        let dest = Path::new(&dest_path);

        let fallback_sha256 =
            crate::utils::checksum::find_checksum(dest_filename, &remote_app_info.checksums)
                .map(|checksum| checksum.sha256.as_str());
        let sha256 = item.entry.sha256().or(fallback_sha256);
        if sha256.is_none() {
            println!(
                "  清单条目与 checksums 均缺少 sha256，尝试按旧普通路径下载: {}",
                s3_path
            );
        } else if item.entry.sha256().is_none() {
            println!(
                "  清单条目缺少 sha256，已从 checksums 回退: {}",
                dest_filename
            );
        }

        println!("  下载: {} -> {}", s3_path, dest_path);

        // 先下载到同目录临时文件并校验，再替换目标；Windows 上正在运行的应用
        // 可执行文件（piksel.exe / cyctron.exe）无法直接覆盖，通过 rename 替换。
        let temp_name = format!(".{}.download.{}", dest_filename, std::process::id());
        let temp_dir = Path::new(&app_dir).join(format!(".dytes-download-{}", std::process::id()));
        let temp_path = if sha256.is_some() {
            Path::new(&app_dir).join(&temp_name)
        } else {
            fs::create_dir_all(&temp_dir)?;
            temp_dir.join(dest_filename)
        };
        let _ = fs::remove_file(&temp_path);
        let download_result = match sha256 {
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
        if let Err(error) = download_result {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_dir_all(&temp_dir);
            anyhow::bail!("下载 {} 失败: {error:#}", dest_filename);
        }

        if let Err(error) = verify_download(&temp_path, dest_filename, &remote_app_info.checksums) {
            let _ = fs::remove_file(&temp_path);
            let _ = fs::remove_dir_all(&temp_dir);
            return Err(error);
        }
        if current_exe.as_ref().is_some_and(|exe| paths_refer_to_same_file(exe, dest)) {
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
        // Linux / Linux ARM64 / macOS 的 .bin / .arm / .app 产物额外创建无后缀命令入口。
        executable::install_command_alias(Path::new(&app_dir), dest_filename)?;
        println!("  下载完成: {}", dest_filename);
    }

    // 4. 构建 loader 数据
    let mut loader = Vec::new();
    for item in &exports {
        loader.push(vec![item.source.to_string(), item.entry.file.clone()]);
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
