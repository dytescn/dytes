//! 内容寻址分片下载：探测 `large/<sha256>/info`，下载切片、合并并校验。
//!
//! 发布端对所有导出文件都上传 4 MiB 切片与 `info`（小于 4 MiB 只有 1 片，
//! 空文件为 0 片）；下载端据清单条目的 `sha256` 探测 `info`，存在时走分片路径，
//! 否则按普通文件下载（兼容没有 `info` 的旧包 / Lite 产物）。

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::update::loader::download_file;
use crate::utils::checksum::{verify_file, FileChecksum};
use crate::utils::merge::merge_parts;

/// `large/<sha256>/info` 的内容。
#[derive(Debug, Clone, Deserialize)]
pub struct LargeInfo {
    pub chunks: usize,
    pub size: u64,
}

/// 分片信息对象路径。
pub fn info_path(sha256: &str) -> String {
    format!("large/{}/info", sha256)
}

/// 分片对象路径（序号固定 5 位，与发布端一致）。
pub fn part_path(sha256: &str, index: usize) -> String {
    format!("large/{}/{:05}", sha256, index)
}

/// 读取远端分片信息；不存在返回 `None`。
pub async fn fetch_info(sha256: &str) -> Result<Option<LargeInfo>> {
    let key = info_path(sha256);
    let Some(text) = crate::update::loader::fetch_optional_text(&key).await? else {
        return Ok(None);
    };
    let info: LargeInfo =
        serde_json::from_str(&text).with_context(|| format!("解析分片信息失败: {key}"))?;
    if info.chunks == 0 && info.size != 0 {
        bail!(
            "分片信息不完整（chunks 为 0，size 为 {}）: {key}",
            info.size
        );
    }
    Ok(Some(info))
}

/// 下载一个导出文件。
///
/// - `sha256` 存在且远端有 `info`：下载全部分片，合并到
///   `dest_dir/dest_filename`，校验 SHA-256 与总大小；
/// - 否则：按普通文件下载，并在下载成功后移动到 `dest_dir/dest_filename`。
///
/// 普通文件不能沿用远端 basename：清单里的导出目标可能带子目录（I-23），
/// 也可能与远端对象名不同（如 sys 旧布局的扩展名替换、Lite 的 `dytes-lite.exe`）。
/// 统一按 `dest_filename` 落盘，保证下载路径与调用方的校验路径一致。
pub async fn download_export(
    remote_path: &str,
    dest_dir: &str,
    dest_filename: &str,
    sha256: Option<&str>,
) -> Result<()> {
    if let Some(sha256) = sha256 {
        if let Some(info) = fetch_info(sha256).await? {
            return download_large(sha256, &info, dest_dir, dest_filename).await;
        }
    }
    download_plain(remote_path, dest_dir, dest_filename).await
}

/// 普通文件下载：先落到远端 basename，再移动到清单目标名。
async fn download_plain(remote_path: &str, dest_dir: &str, dest_filename: &str) -> Result<()> {
    if !download_file(remote_path, dest_dir).await {
        bail!("下载 {} 失败", remote_path);
    }

    let relative = relative_target(dest_filename)?;
    let dest_path = Path::new(dest_dir).join(&relative);
    let downloaded_path = Path::new(dest_dir).join(remote_basename(remote_path));

    if downloaded_path == dest_path {
        return Ok(());
    }

    if let Some(parent) = dest_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("创建目标目录失败: {}", parent.display()))?;
    }
    if dest_path.exists() {
        tokio::fs::remove_file(&dest_path)
            .await
            .with_context(|| format!("删除旧目标文件失败: {}", dest_path.display()))?;
    }
    tokio::fs::rename(&downloaded_path, &dest_path)
        .await
        .with_context(|| {
            format!(
                "移动下载文件失败: {} -> {}",
                downloaded_path.display(),
                dest_path.display()
            )
        })?;
    Ok(())
}

/// 远端对象名 / URL 的 basename，与 `download_file` 的落盘规则一致。
fn remote_basename(remote_path: &str) -> &str {
    let path = remote_path.split(['?', '#']).next().unwrap_or(remote_path);
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(remote_path)
}

/// 把清单目标名转换为安全的相对路径：允许子目录，拒绝绝对路径、盘符与 `..`。
fn relative_target(dest_filename: &str) -> Result<PathBuf> {
    let mut target = PathBuf::new();
    for component in Path::new(dest_filename).components() {
        match component {
            Component::Normal(part) => target.push(part),
            Component::CurDir => {}
            _ => bail!(
                "不支持的导出目标路径（禁止绝对路径、盘符与 ..）: {}",
                dest_filename
            ),
        }
    }
    if target.as_os_str().is_empty() {
        bail!("导出目标文件名为空");
    }
    Ok(target)
}

async fn download_large(
    sha256: &str,
    info: &LargeInfo,
    dest_dir: &str,
    dest_filename: &str,
) -> Result<()> {
    let dest_path = Path::new(dest_dir).join(relative_target(dest_filename)?);
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建目录失败: {}", parent.display()))?;
    }

    let result = async {
        if info.size == 0 {
            // 空文件没有切片：直接创建 0 字节目标文件。
            tokio::fs::write(&dest_path, b"")
                .await
                .with_context(|| format!("创建空目标文件失败: {}", dest_path.display()))?;
        } else {
            let temp_dir =
                std::env::temp_dir().join(format!("dytes-large-{}-{}", std::process::id(), sha256));
            if temp_dir.exists() {
                let _ = fs::remove_dir_all(&temp_dir);
            }
            fs::create_dir_all(&temp_dir)
                .with_context(|| format!("创建分片临时目录失败: {}", temp_dir.display()))?;
            let temp_dir_str = temp_dir
                .to_str()
                .ok_or_else(|| {
                    anyhow::anyhow!("临时目录路径不是合法 UTF-8: {}", temp_dir.display())
                })?
                .to_string();

            let download = async {
                let mut parts = Vec::with_capacity(info.chunks);
                for index in 0..info.chunks {
                    let object = part_path(sha256, index);
                    if !download_file(&object, &temp_dir_str).await {
                        bail!("下载分片失败: {object}");
                    }
                    let local = temp_dir.join(format!("{index:05}"));
                    if !local.is_file() {
                        bail!("分片未落盘: {}", local.display());
                    }
                    parts.push(local);
                }

                let written = merge_parts(&parts, &dest_path)?;
                if written != info.size {
                    bail!(
                        "合并后大小不匹配: 期望 {} 字节，实际 {} 字节",
                        info.size,
                        written
                    );
                }
                Ok(())
            }
            .await;

            let _ = fs::remove_dir_all(&temp_dir);
            download?;
        }

        verify_file(
            &dest_path,
            &FileChecksum {
                sha256: sha256.to_string(),
                size: info.size,
                sampled: false,
                sample_bytes: 0,
            },
        )?;
        Ok(())
    }
    .await;

    if let Err(error) = &result {
        let _ = fs::remove_file(&dest_path);
        return Err(anyhow::anyhow!("分片下载失败: {error:#}"));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{relative_target, remote_basename};
    use std::path::PathBuf;

    #[test]
    fn remote_basename_matches_download_file_rules() {
        assert_eq!(remote_basename("core/dytes/1.0/win/x.dll"), "x.dll");
        assert_eq!(remote_basename("https://host/a/b.bin?token=1"), "b.bin");
        assert_eq!(remote_basename("plain.exe"), "plain.exe");
    }

    #[test]
    fn relative_target_keeps_subdirectories() {
        assert_eq!(
            relative_target("assets/css/base.css").unwrap(),
            PathBuf::from("assets/css/base.css")
        );
        assert_eq!(
            relative_target("./index.html").unwrap(),
            PathBuf::from("index.html")
        );
    }

    #[test]
    fn relative_target_rejects_escaping_paths() {
        assert!(relative_target("../evil.dll").is_err());
        assert!(relative_target("assets/../../evil.dll").is_err());
        assert!(relative_target("").is_err());
        #[cfg(windows)]
        assert!(relative_target("C:/evil.dll").is_err());
    }
}
