use crate::utils::checksum::verify_download;
use crate::utils::dytes::DytesConfig;
use crate::update::env::get_app_dir;
use crate::update::executable;
use crate::update::loader::{download_file, fetch_text};
use crate::update::lock::{get_package_version_from_lock, update_package_in_lock};
use crate::utils::version::{check_version, clean_declared as parse_version};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

/// Unix 下给可执行产物设置执行位。
///
/// S3 / 下载落盘不会保留源文件的权限，`cyctron`、`update` 等无扩展名的
/// 可执行文件默认是 0644，启动时会 `Permission denied`。
#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)?;
    Ok(())
}

/// 只对非文本导出设置执行位，避免把 `setup.json` / `mcp.md` 误标为可执行。
#[cfg(unix)]
fn ensure_executable_if_binary(path: &Path) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "json" | "md" | "ts" | "txt" | "toml" | "yml" | "yaml" | "dll" | "so" | "dylib"
    ) {
        return Ok(());
    }
    ensure_executable(path)
}

#[cfg(not(unix))]
fn ensure_executable_if_binary(_path: &Path) -> Result<()> {
    Ok(())
}

/// 计算实际要下载的文件：S3 文件名 → 本地文件名。
///
/// Lite 构建更新 `dytes` 自身时必须使用发布流程上传的 `dytes-lite.exe`，
/// 否则 `dytes update` 会把 Lite 覆盖成完整版。其它包沿用「文件名即入口名」。
fn export_files(
    name: &str,
    platform: &str,
    exports: &std::collections::HashMap<String, String>,
) -> Vec<(String, String)> {
    if crate::IS_LITE
        && name == "dytes"
        && crate::utils::platform::normalize_platform(platform) == "windows"
    {
        if let Some(dest) = exports
            .values()
            .find(|value| value.to_ascii_lowercase().ends_with(".exe"))
        {
            return vec![("dytes-lite.exe".to_string(), dest.clone())];
        }
    }
    exports
        .values()
        .map(|dest| (dest.clone(), dest.clone()))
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
    let files = export_files(&name, &platform, exports);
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
                for (_, dest_filename) in &files {
                    let path = format!("{}/{}", app_dir.trim_end_matches('/'), dest_filename);
                    let _ = ensure_executable_if_binary(Path::new(&path));
                }
                return Ok(());
            }
        }
    }

    // 2. 获取应用目录 - 直接放到 ./
    let app_dir = get_app_dir();
    fs::create_dir_all(&app_dir)?;

    // 3. 下载导出的文件（使用 S3 路径）
    for (s3_filename, dest_filename) in &files {
        let s3_path = format!("{}{}", base_path, s3_filename);

        // 下载到 ./{文件名}，确保路径正确
        let dest_path = format!("{}/{}", app_dir.trim_end_matches('/'), dest_filename);

        println!("  下载: {} -> {}", s3_path, dest_path);

        // 下载文件到 app_dir
        if !download_file(&s3_path, &app_dir).await {
            anyhow::bail!("下载 {} 失败", s3_filename);
        }

        // Lite 产物的 S3 文件名与本地入口名不同：下载后改成标准入口名。
        let downloaded_path = Path::new(&app_dir).join(s3_filename);
        if downloaded_path != Path::new(&dest_path) {
            let _ = fs::remove_file(&dest_path);
            fs::rename(&downloaded_path, &dest_path)
                .with_context(|| format!("重命名 {} 失败", downloaded_path.display()))?;
        }

        verify_download(
            std::path::Path::new(&dest_path),
            s3_filename,
            &remote_app_info.checksums,
        )?;
        // S3 不保留执行位：cyctron / dytes / update 等 core 产物需要 0755。
        ensure_executable_if_binary(Path::new(&dest_path))?;
        // Linux / macOS 的 .bin / .app 产物额外创建无后缀命令入口。
        executable::install_command_alias(Path::new(&app_dir), dest_filename)?;
        println!("  下载完成: {}", dest_filename);
    }

    // 4. 构建 loader 数据
    let mut loader = Vec::new();
    for (s3_filename, dest) in &files {
        loader.push(vec![s3_filename.clone(), dest.clone()]);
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

    fn exports(source: &str, dest: &str) -> HashMap<String, String> {
        HashMap::from([(source.to_string(), dest.to_string())])
    }

    #[test]
    #[allow(clippy::assertions_on_constants)]
    fn lite_build_is_marked() {
        assert!(crate::IS_LITE, "lite/build.rs 应设置 DYTES_EDITION");
    }

    #[test]
    fn lite_uses_lite_binary_for_dytes() {
        let files = export_files("dytes", "windows", &exports("./dytes.exe", "dytes.exe"));
        if crate::IS_LITE {
            assert_eq!(
                files,
                vec![("dytes-lite.exe".to_string(), "dytes.exe".to_string())]
            );
        } else {
            assert_eq!(
                files,
                vec![("dytes.exe".to_string(), "dytes.exe".to_string())]
            );
        }
    }

    #[test]
    fn other_packages_keep_export_name() {
        assert_eq!(
            export_files("cyctron", "windows", &exports("./cyctron.exe", "cyctron.exe")),
            vec![("cyctron.exe".to_string(), "cyctron.exe".to_string())]
        );
    }
}
