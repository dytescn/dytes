//! 大文件分片下载：探测 `large/<sha256>/info`，下载切片、合并并校验。
//!
//! 发布端对超过 30 MiB 的导出文件只上传 1 MiB 切片与 `info`，不再上传原文件；
//! 下载端据清单条目的 `sha256` 探测 `info`，存在时走分片路径，否则按普通文件下载。

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fs;
use std::path::Path;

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
    if info.chunks == 0 {
        bail!("分片信息 chunks 为 0: {key}");
    }
    Ok(Some(info))
}

/// 下载一个导出文件。
///
/// - `sha256` 存在且远端有 `info`：下载全部分片，合并到
///   `dest_dir/dest_filename`，校验 SHA-256 与总大小；
/// - 否则：按普通文件下载到 `dest_dir`，文件名取远端 basename，
///   由调用方沿用原有的重命名与 `checksums` 校验逻辑。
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
    if !download_file(remote_path, dest_dir).await {
        bail!("下载 {} 失败", remote_path);
    }
    Ok(())
}

async fn download_large(
    sha256: &str,
    info: &LargeInfo,
    dest_dir: &str,
    dest_filename: &str,
) -> Result<()> {
    let dest_path = Path::new(dest_dir).join(dest_filename);
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("创建目录失败: {}", parent.display()))?;
    }

    let temp_dir =
        std::env::temp_dir().join(format!("dytes-large-{}-{}", std::process::id(), sha256));
    if temp_dir.exists() {
        let _ = fs::remove_dir_all(&temp_dir);
    }
    fs::create_dir_all(&temp_dir)
        .with_context(|| format!("创建分片临时目录失败: {}", temp_dir.display()))?;
    let temp_dir_str = temp_dir
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("临时目录路径不是合法 UTF-8: {}", temp_dir.display()))?
        .to_string();

    let result = async {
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

    let _ = fs::remove_dir_all(&temp_dir);
    if let Err(error) = &result {
        let _ = fs::remove_file(&dest_path);
        return Err(anyhow::anyhow!("分片下载失败: {error:#}"));
    }
    result
}
