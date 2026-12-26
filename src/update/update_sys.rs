use crate::utils::checksum::verify_download;
use crate::utils::dytes::DytesConfig;
use crate::update::env::get_app_dir;
use crate::update::executable;
use crate::update::loader::fetch_text;
use crate::update::lock::{get_package_version_from_lock, update_package_in_lock};
use crate::utils::version::{check_version, clean_declared as parse_version};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// sys 包更新结果：包本地目录与需要执行的 init 脚本
pub struct SysUpdateResult {
    pub package_name: String,
    pub package_dir: String,
    pub init_scripts: Vec<String>,
}

/// 获取当前操作系统对应的库文件扩展名。
///
/// 桌面 Linux ARM64（`arm` 平台）统一使用 `.alib`；其余平台沿用系统惯例：
/// Windows `.dll`、macOS `.dylib`、x86_64 Linux `.so`。
fn get_lib_extension() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "dll"
    }
    #[cfg(target_os = "macos")]
    {
        "dylib"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "alib"
    }
    #[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
    {
        "so"
    }
}

/// 根据操作系统匹配库文件名；非库文件（setup.json / dytes.json 等）保持原名。
fn match_lib_filename(dest_filename: &str) -> String {
    let ext = get_lib_extension();
    let path = Path::new(dest_filename);

    let Some(file_ext) = path.extension().and_then(|value| value.to_str()) else {
        return format!("{dest_filename}.{ext}");
    };

    if !matches!(
        file_ext.to_ascii_lowercase().as_str(),
        "dll" | "so" | "alib" | "dylib"
    ) {
        return dest_filename.to_string();
    }

    match path.file_stem().and_then(|value| value.to_str()) {
        Some(base_name) => format!("{base_name}.{ext}"),
        None => format!("{dest_filename}.{ext}"),
    }
}


/// 包本地目录：libary/<name>，用于保存 dytes.json 与 init 脚本
fn package_dir(name: &str) -> String {
    let app_dir = get_app_dir();
    format!("{}/libary/{}", app_dir.trim_end_matches('/'), name)
}

/// 把云端 dytes.json 保存到本地包目录
fn save_manifest(name: &str, text: &str) -> Result<String> {
    let dir = package_dir(name);
    fs::create_dir_all(&dir)?;
    fs::write(format!("{}/dytes.json", dir), text)?;
    println!("  已保存包清单: {}/dytes.json", dir);
    Ok(dir)
}

fn init_file_name(script: &str) -> Option<String> {
    Path::new(script.trim_start_matches("./"))
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
}

pub async fn update_sys_info(
    name: String,
    declared_version: String,
) -> Result<Option<SysUpdateResult>> {
    println!("更新系统库: {} (声明版本 {})", name, declared_version);

    // 1. 获取远程包信息（使用 S3 路径）
    let s3_path = format!("system/{}/dytes.json", name);
    println!("  从 S3 获取: {}", s3_path);

    let remote_text = fetch_text(&s3_path)
        .await
        .with_context(|| format!("获取 system/{}/dytes.json 失败", name))?;
    let remote_app_info: DytesConfig = serde_json::from_str(&remote_text)
        .with_context(|| format!("解析 system/{}/dytes.json 失败", name))?;

    // 仅清单包：没有产物，只保存清单并登记版本。
    if remote_app_info.exports.is_empty() && remote_app_info.platform_exports.is_empty() {
        save_manifest(&name, &remote_text)?;
        update_package_in_lock(
            remote_app_info.uuid.as_deref(),
            &name,
            &remote_app_info.version,
            Some(&declared_version),
            "sys",
            Vec::new(),
        )?;
        println!("  仅清单包已安装: {} v{}", name, remote_app_info.version);
        return Ok(None);
    }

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
                let saved_dir = save_manifest(&name, &remote_text)?;
                let app_dir = get_app_dir();
                let lib_dir = format!("{}/libary", app_dir.trim_end_matches('/'));
                let mut init_scripts = Vec::new();
                for script in &remote_app_info.init {
                    if let Some(file_name) = init_file_name(script) {
                        let in_package = Path::new(&saved_dir).join(&file_name);
                        let in_lib = Path::new(&lib_dir).join(&file_name);
                        if in_package.exists() || in_lib.exists() {
                            init_scripts.push(format!("./{file_name}"));
                        }
                    }
                }
                return Ok(if init_scripts.is_empty() {
                    None
                } else {
                    Some(SysUpdateResult {
                        package_name: name,
                        package_dir: saved_dir,
                        init_scripts,
                    })
                });
            }
        }
    }

    // 2. 获取应用目录 - libary/
    let app_dir = get_app_dir();
    let lib_dir = format!("{}/libary", app_dir.trim_end_matches('/'));
    fs::create_dir_all(&lib_dir)?;

    // 3. 下载导出的文件（使用 S3 路径）
    for item in &exports {
        let dest_filename = &item.entry.file;
        // 平台专用包直接使用清单中的文件名；旧布局按当前系统替换扩展名
        let remote_filename = if item.platform.is_some() {
            dest_filename.clone()
        } else {
            match_lib_filename(dest_filename)
        };

        // 构建 S3 路径
        let base_path = crate::utils::platform::remote_base(
            &format!("system/{}", name),
            &remote_app_info.version,
            item.platform,
        );
        let s3_path = format!("{}{}", base_path, remote_filename);

        // 本地目标路径保留 exports 中的子目录（I-23）。
        let dest_path = Path::new(&lib_dir).join(dest_filename);
        let dest_dir = dest_path.parent().unwrap_or(Path::new(&lib_dir));
        fs::create_dir_all(dest_dir)?;
        let dest_dir_str = dest_dir
            .to_str()
            .context("库目录不是有效 UTF-8")?;
        let dest_name = dest_path
            .file_name()
            .and_then(|value| value.to_str())
            .context("库文件名不是有效 UTF-8")?;

        println!("  下载: {} -> {}", s3_path, dest_path.display());

        // 清单条目可能因旧发布或跨平台合并缺失 sha256（#48）：
        // 先从 checksums 回退，仍缺失时保留旧普通路径下载（兼容旧包）。
        let fallback_sha256 =
            crate::utils::checksum::find_checksum(dest_filename, &remote_app_info.checksums)
                .map(|checksum| checksum.sha256.as_str());
        let sha256 = item.entry.sha256().or(fallback_sha256);
        if item.entry.sha256().is_none() && sha256.is_some() {
            println!(
                "  清单条目缺少 sha256，已从 checksums 回退: {}",
                dest_filename
            );
        }

        // 下载文件到目标目录（有 sha256 时走内容寻址分片；兼容缺少校验值的旧清单）
        match sha256 {
            Some(sha256) => {
                if let Err(error) = crate::update::large_download::download_export(
                    &s3_path,
                    dest_dir_str,
                    dest_name,
                    sha256,
                )
                .await
                {
                    anyhow::bail!("下载系统库 {} 失败: {error:#}", remote_filename);
                }
            }
            None => {
                println!(
                    "  清单条目与 checksums 均缺少 sha256，尝试按旧普通路径下载: {}",
                    s3_path
                );
                let mut downloaded = crate::update::large_download::download_plain(
                    &s3_path,
                    dest_dir_str,
                    dest_name,
                )
                .await;
                if downloaded.is_err() && remote_filename != *dest_filename {
                    let legacy_path = format!("{}{}", base_path, dest_filename);
                    println!("  旧普通路径下载失败，尝试清单原始文件名: {}", legacy_path);
                    downloaded = crate::update::large_download::download_plain(
                        &legacy_path,
                        dest_dir_str,
                        dest_name,
                    )
                    .await;
                }
                if let Err(error) = downloaded {
                    anyhow::bail!("下载系统库 {} 失败: {error:#}", dest_filename);
                }
            }
        }

        // 如果下载的文件名与目标文件名不同，需要重命名
        let remote_name = Path::new(&remote_filename)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(remote_filename.as_str());
        let downloaded_path = dest_dir.join(remote_name);
        if downloaded_path != dest_path && downloaded_path.exists() {
            if dest_path.exists() {
                std::fs::remove_file(&dest_path)?;
            }
            std::fs::rename(&downloaded_path, &dest_path)?;
            println!("  重命名: {} -> {}", remote_filename, dest_filename);
        }

        verify_download(&dest_path, dest_filename, &remote_app_info.checksums)?;
        // sys 包的 sidecar（ffmpeg / ffprobe 等）落盘后需要执行位（I-32）。
        executable::ensure_executable_if_binary(&dest_path)?;
        println!("  下载完成: {}", dest_filename);
    }

    // 4. 保存包清单，并把 init 脚本移动到本地包目录，避免多个 sys 包互相覆盖
    let package_dir = save_manifest(&name, &remote_text)?;
    let init_files: HashSet<String> = remote_app_info
        .init
        .iter()
        .filter_map(|script| init_file_name(script))
        .collect();

    let mut init_scripts = Vec::new();
    for file_name in &init_files {
        let downloaded_path = format!("{}/{}", lib_dir, file_name);
        let target_path = format!("{}/{}", package_dir, file_name);

        if std::path::Path::new(&downloaded_path).exists() {
            if std::path::Path::new(&target_path).exists() {
                fs::remove_file(&target_path)?;
            }
            fs::rename(&downloaded_path, &target_path)?;
            println!("  init 脚本: {} -> {}", downloaded_path, target_path);
            init_scripts.push(format!("./{file_name}"));
        } else if std::path::Path::new(&target_path).exists() {
            init_scripts.push(format!("./{file_name}"));
        } else {
            println!("  警告: init 脚本 {} 未下载，跳过", file_name);
        }
    }

    // 5. 构建 loader 数据；init 脚本记录实际位置（包目录）
    let mut loader = Vec::new();
    for item in &exports {
        let dest = &item.entry.file;
        let file_name = Path::new(dest)
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_default();

        if init_files.contains(&file_name) {
            loader.push(vec![
                item.source.to_string(),
                format!("{}/{}", name, file_name),
            ]);
        } else {
            loader.push(vec![item.source.to_string(), dest.clone()]);
        }
    }

    // 6. 写入锁文件 - 使用 utils::lock
    update_package_in_lock(
        remote_app_info.uuid.as_deref(),
        &name,
        &remote_app_info.version,
        Some(&declared_version),
        "sys",
        loader,
    )?;

    println!("  系统库更新完成: {} v{}", name, remote_app_info.version);

    if init_scripts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(SysUpdateResult {
            package_name: name,
            package_dir,
            init_scripts,
        }))
    }
}
