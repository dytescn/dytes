//! 可执行程序的平台后缀与命令入口。
//!
//! 发布产物按平台命名：Windows `.exe`、桌面 Linux `.bin`、Linux ARM64 `.arm`、
//! macOS `.app`；Unix 上额外创建无后缀命令入口（例如 `dytes.bin` → `dytes`），
//! 使命令行始终使用 `dytes`，不带平台后缀。

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

/// 去掉发布产物的平台后缀，得到命令入口名。
///
/// `.exe` 由 Windows 自身解析，不需要别名；`.bin` / `.arm` / `.app` 返回无后缀名。
pub fn command_alias(filename: &str) -> Option<&str> {
    filename
        .strip_suffix(".bin")
        .or_else(|| filename.strip_suffix(".arm"))
        .or_else(|| filename.strip_suffix(".app"))
}

/// 为 `.bin` / `.arm` / `.app` 产物创建无后缀命令入口（Unix）。
///
/// exFAT / FAT32 不支持符号链接（`symlink(2)` 返回 EPERM），此时依次回退为
/// shell 包装脚本、复制产物，避免命令入口创建失败中断整个安装 / 更新。
#[cfg(unix)]
pub fn install_command_alias(dir: &Path, filename: &str) -> Result<()> {
    let Some(alias) = command_alias(filename) else {
        return Ok(());
    };
    let target = dir.join(filename);
    if !target.is_file() {
        return Ok(());
    }
    let link = dir.join(alias);
    let _ = fs::remove_file(&link);

    // 产物本身需要执行位；exFAT / FAT32 上 chmod 无效，忽略错误继续。
    let _ = set_executable(&target);

    // 1) 符号链接：支持 symlink 的文件系统。
    if std::os::unix::fs::symlink(filename, &link).is_ok() {
        return Ok(());
    }

    // 2) exFAT / FAT32 等不支持符号链接：写入 shell 包装脚本。
    if write_wrapper_script(&link, filename).is_ok() {
        let _ = set_executable(&link);
        return Ok(());
    }

    // 3) 最后回退为复制；产物已通过校验，复制不改变内容。
    fs::copy(&target, &link)
        .with_context(|| format!("创建命令入口失败: {}", link.display()))?;
    let _ = set_executable(&link);
    Ok(())
}

/// 包装脚本内容：以自身所在目录定位真实产物，并透传参数。
#[cfg(any(unix, test))]
fn wrapper_script(filename: &str) -> String {
    format!("#!/bin/sh\nexec \"$(dirname \"$0\")/{filename}\" \"$@\"\n")
}

/// 写入无后缀命令入口的包装脚本（用于不支持符号链接的文件系统）。
#[cfg(unix)]
fn write_wrapper_script(link: &Path, filename: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o755)
        .open(link)?;
    file.write_all(wrapper_script(filename).as_bytes())?;
    file.sync_all()
}

/// 尽量给文件加执行位；仅 Unix 需要。
#[cfg(unix)]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
}

/// 对可执行产物恢复 0755；文本与库文件跳过（I-32：sys 包的 sidecar
/// `ffmpeg` / `ffprobe` 需要执行位）。
#[cfg(unix)]
pub(crate) fn ensure_executable_if_binary(path: &Path) -> Result<()> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "json" | "md" | "ts" | "txt" | "toml" | "yml" | "yaml" | "dll" | "so" | "alib" | "dylib"
    ) {
        return Ok(());
    }
    set_executable(path)
        .with_context(|| format!("设置执行位失败: {}", path.display()))?;
    Ok(())
}

/// Windows 通过扩展名判断可执行性，不需要额外设置。
#[cfg(not(unix))]
pub(crate) fn ensure_executable_if_binary(_path: &Path) -> Result<()> {
    Ok(())
}

fn backup_path(target: &Path) -> std::path::PathBuf {
    let name = target
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "target".to_string());
    target.with_file_name(format!("{name}.old"))
}

/// 用临时文件替换目标文件，兼容 Windows 上目标正在运行（被占用）的情况。
///
/// - Unix：直接原子 rename；
/// - Windows：先把目标改名为 `<name>.old`，再把临时文件 rename 为目标，成功后
///   删除 `.old`；目标改名失败（仍被锁定时）启动一个延迟替换进程，在 dytes
///   退出后执行 `move /Y`。
pub fn replace_file(temp: &Path, target: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        if !target.exists() {
            fs::rename(temp, target)
                .with_context(|| format!("替换 {} 失败", target.display()))?;
            return Ok(());
        }
        let backup = backup_path(target);
        let _ = fs::remove_file(&backup);
        match fs::rename(target, &backup) {
            Ok(()) => match fs::rename(temp, target) {
                Ok(()) => {
                    let _ = fs::remove_file(&backup);
                    Ok(())
                }
                Err(error) => {
                    let _ = fs::rename(&backup, target);
                    bail!("替换 {} 失败: {error}", target.display());
                }
            },
            Err(error) => {
                // 目标仍被锁定时，交给下一个进程退出后再替换。
                let script = format!(
                    "ping 127.0.0.1 -n 3 >nul & move /Y \"{}\" \"{}\"",
                    temp.display(),
                    target.display()
                );
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                std::process::Command::new("cmd")
                    .args(["/C", &script])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .with_context(|| format!("启动替换进程失败: {error}"))?;
                println!("  当前进程退出后将自动替换: {}", target.display());
                Ok(())
            }
        }
    }

    #[cfg(not(windows))]
    {
        fs::rename(temp, target).with_context(|| format!("替换 {} 失败", target.display()))?;
        Ok(())
    }
}

/// 清理上次运行遗留的 Windows `.old` 备份（正在运行的旧进程退出后可删除）。
pub fn cleanup_backup(target: &Path) {
    #[cfg(windows)]
    {
        let _ = fs::remove_file(backup_path(target));
    }
    #[cfg(not(windows))]
    {
        let _ = target;
    }
}

#[cfg(not(unix))]
pub fn install_command_alias(_dir: &Path, _filename: &str) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_platform_suffixes() {
        assert_eq!(command_alias("dytes.bin"), Some("dytes"));
        assert_eq!(command_alias("dytes.arm"), Some("dytes"));
        assert_eq!(command_alias("cyctron.app"), Some("cyctron"));
        assert_eq!(command_alias("dytes.exe"), None);
        assert_eq!(command_alias("database.dll"), None);
    }

    #[test]
    fn wrapper_script_execs_sibling_binary() {
        assert_eq!(
            wrapper_script("cyctron.bin"),
            "#!/bin/sh\nexec \"$(dirname \"$0\")/cyctron.bin\" \"$@\"\n"
        );
    }

    #[test]
    fn replace_file_swaps_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("piksel.exe");
        let temp = dir.path().join(".piksel.exe.download");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&temp, b"new").unwrap();

        replace_file(&temp, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!temp.exists());
    }
}
