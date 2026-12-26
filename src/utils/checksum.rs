//! 文件校验：SHA-256 全量摘要。
//!
//! 生成摘要时始终读取完整文件，不再按文件大小抽样；`sampled` /
//! `sample_bytes` 字段保留用于兼容历史清单，校验 `sampled = true` 的旧条目时
//! 仍按旧的“大小 + 首尾片段”规则重算。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 历史抽样摘要的阈值（仅用于兼容旧清单，不再用于生成新摘要）。
pub const FULL_HASH_LIMIT: u64 = 8 * 1024 * 1024;

/// 历史抽样摘要首尾各取的字节数（仅用于校验 `sampled = true` 的旧清单）。
pub const SAMPLE_CHUNK_BYTES: u64 = 4 * 1024 * 1024;

/// 单个文件的摘要信息，序列化到远端 `dytes.json` 的 `checksums`。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileChecksum {
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub sampled: bool,
    #[serde(default)]
    pub sample_bytes: u64,
}

/// 计算文件摘要：始终读取完整文件，生成全量 SHA-256。
pub fn digest_file(path: &Path) -> Result<FileChecksum> {
    let size = fs::metadata(path)
        .with_context(|| format!("读取文件大小失败: {}", path.display()))?
        .len();
    let mut file = File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?;

    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("读取文件失败: {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(FileChecksum {
        sha256: hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        size,
        sampled: false,
        sample_bytes: 0,
    })
}

/// 历史清单的抽样摘要：文件大小（u64 LE）+ 首 4 MiB + 尾 4 MiB。
///
/// 仅用于校验 `sampled = true` 的旧清单；新摘要一律使用全量 SHA-256。
fn digest_sampled_legacy(path: &Path, size: u64) -> Result<String> {
    if size < SAMPLE_CHUNK_BYTES * 2 {
        bail!(
            "抽样摘要要求文件至少 {} 字节: {}",
            SAMPLE_CHUNK_BYTES * 2,
            path.display()
        );
    }
    let mut file = File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());

    let chunk = SAMPLE_CHUNK_BYTES as usize;
    let mut head = vec![0u8; chunk];
    file.read_exact(&mut head)
        .with_context(|| format!("读取文件头部失败: {}", path.display()))?;
    hasher.update(&head);

    file.seek(SeekFrom::Start(size - SAMPLE_CHUNK_BYTES))
        .with_context(|| format!("定位文件尾部失败: {}", path.display()))?;
    let mut tail = vec![0u8; chunk];
    file.read_exact(&mut tail)
        .with_context(|| format!("读取文件尾部失败: {}", path.display()))?;
    hasher.update(&tail);

    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// 校验本地文件。
///
/// 大小必须一致；`expected.sampled = true` 的历史条目按抽样规则重算，
/// 其余条目按全量 SHA-256 校验。
pub fn verify_file(path: &Path, expected: &FileChecksum) -> Result<()> {
    let actual_size = fs::metadata(path)
        .with_context(|| format!("读取文件大小失败: {}", path.display()))?
        .len();
    if actual_size != expected.size {
        bail!(
            "文件大小不匹配: {}（期望 {}，实际 {}）",
            path.display(),
            expected.size,
            actual_size
        );
    }
    let actual_sha = if expected.sampled {
        digest_sampled_legacy(path, actual_size)?
    } else {
        digest_file(path)?.sha256
    };
    if actual_sha != expected.sha256 {
        bail!(
            "SHA-256 不匹配: {}（期望 {}，实际 {}）",
            path.display(),
            expected.sha256,
            actual_sha
        );
    }
    Ok(())
}

/// 按指定平台分类查找 checksum：依次尝试该平台的全部分类前缀，最后回退旧清单的 `<key>`。
///
/// 例如 `mac_x64` 会依次查找 `mac_x64/<key>`、`macos/<key>`、`<key>`；
/// Linux / macOS 可能发布同名产物（例如 `cyctron`），新清单使用平台前缀
/// 区分；旧清单没有前缀时仍然兼容。
pub fn find_checksum_for_platform<'a>(
    key: &str,
    checksums: &'a std::collections::HashMap<String, FileChecksum>,
    platform: &str,
) -> Option<&'a FileChecksum> {
    for category in crate::utils::platform::platform_categories(platform) {
        if let Some(found) = checksums.get(&format!("{category}/{key}")) {
            return Some(found);
        }
    }
    checksums.get(key)
}

/// 按当前平台查找 checksum：优先匹配平台分类前缀，回退旧清单的 `<key>`。
///
/// 下载端在清单条目缺少 `sha256` 时也用它回退到 `checksums`（见 #48）。
pub fn find_checksum<'a>(
    key: &str,
    checksums: &'a std::collections::HashMap<String, FileChecksum>,
) -> Option<&'a FileChecksum> {
    let platform = crate::utils::platform::current_platform();
    find_checksum_for_platform(key, checksums, &platform)
}

/// 若远端清单包含该文件的 checksum，则校验；旧包没有 checksums 时保持兼容。
/// 下载后的校验入口：不匹配时删除损坏文件，避免后续继续使用。
pub fn verify_download(
    path: &Path,
    key: &str,
    checksums: &std::collections::HashMap<String, FileChecksum>,
) -> Result<()> {
    if let Some(expected) = find_checksum(key, checksums) {
        if let Err(error) = verify_file(path, expected) {
            let _ = fs::remove_file(path);
            return Err(error.context(format!("校验失败，已删除文件: {}", path.display())));
        }
        println!("  校验通过: {} ({})", key, expected.sha256);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn find_checksum_prefers_platform_and_falls_back() {
        use std::collections::HashMap;

        let platform = crate::utils::platform::current_platform();
        let checksum = |sha: &str| FileChecksum {
            sha256: sha.to_string(),
            size: 1,
            sampled: false,
            sample_bytes: 0,
        };
        let mut checksums = HashMap::new();
        checksums.insert(format!("{platform}/a.dll"), checksum("platform-a"));
        checksums.insert("a.dll".to_string(), checksum("legacy-a"));
        checksums.insert("b.dll".to_string(), checksum("legacy-b"));

        assert_eq!(
            find_checksum("a.dll", &checksums).unwrap().sha256,
            "platform-a"
        );
        assert_eq!(
            find_checksum("b.dll", &checksums).unwrap().sha256,
            "legacy-b"
        );
        assert!(find_checksum("missing.dll", &checksums).is_none());
    }

    #[test]
    fn find_checksum_matches_platform_categories_in_order() {
        use std::collections::HashMap;

        let checksum = |sha: &str| FileChecksum {
            sha256: sha.to_string(),
            size: 1,
            sampled: false,
            sample_bytes: 0,
        };
        let mut checksums = HashMap::new();
        checksums.insert("macos/piksel.app".to_string(), checksum("generic"));
        checksums.insert("mac_x64/piksel.app".to_string(), checksum("x64"));
        checksums.insert("mac_arm64/piksel.app".to_string(), checksum("arm64"));
        checksums.insert("fallback.bin".to_string(), checksum("bare"));

        assert_eq!(
            find_checksum_for_platform("piksel.app", &checksums, "mac_x64")
                .unwrap()
                .sha256,
            "x64"
        );
        assert_eq!(
            find_checksum_for_platform("piksel.app", &checksums, "mac_arm64")
                .unwrap()
                .sha256,
            "arm64"
        );
        // 架构文件缺失时回退通用 macos 分类
        checksums.remove("mac_x64/piksel.app");
        assert_eq!(
            find_checksum_for_platform("piksel.app", &checksums, "mac_x64")
                .unwrap()
                .sha256,
            "generic"
        );
        // 平台前缀都没有时回退无前缀旧格式
        assert_eq!(
            find_checksum_for_platform("fallback.bin", &checksums, "mac_x64")
                .unwrap()
                .sha256,
            "bare"
        );
        // 历史通用平台名只查找自身
        assert!(find_checksum_for_platform("piksel.app", &checksums, "windows").is_none());
    }

    #[test]
    fn verifies_small_file_and_detects_change() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        fs::write(&path, b"hello checksum").unwrap();
        let checksum = digest_file(&path).unwrap();
        assert!(!checksum.sampled);
        verify_file(&path, &checksum).unwrap();

        fs::write(&path, b"hello checksum!").unwrap();
        assert!(verify_file(&path, &checksum).is_err());
    }

    #[test]
    fn hashes_whole_large_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.bin");
        let size = FULL_HASH_LIMIT + SAMPLE_CHUNK_BYTES;
        let mut file = File::create(&path).unwrap();
        file.set_len(size).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&vec![b'A'; SAMPLE_CHUNK_BYTES as usize])
            .unwrap();
        file.seek(SeekFrom::Start(size - SAMPLE_CHUNK_BYTES))
            .unwrap();
        file.write_all(&vec![b'Z'; SAMPLE_CHUNK_BYTES as usize])
            .unwrap();
        drop(file);

        let checksum = digest_file(&path).unwrap();
        assert!(!checksum.sampled);
        assert_eq!(checksum.sample_bytes, 0);
        assert_eq!(checksum.size, size);
        verify_file(&path, &checksum).unwrap();

        // 只改中间一个字节：全量摘要必须变化（旧的首尾抽样不会发现）。
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.seek(SeekFrom::Start(size / 2)).unwrap();
        file.write_all(b"X").unwrap();
        drop(file);
        assert!(verify_file(&path, &checksum).is_err());
    }

    #[test]
    fn legacy_sampled_checksum_still_verifies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.bin");
        let size = FULL_HASH_LIMIT + SAMPLE_CHUNK_BYTES;
        let mut file = File::create(&path).unwrap();
        file.set_len(size).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&vec![b'A'; SAMPLE_CHUNK_BYTES as usize])
            .unwrap();
        file.seek(SeekFrom::Start(size - SAMPLE_CHUNK_BYTES))
            .unwrap();
        file.write_all(&vec![b'Z'; SAMPLE_CHUNK_BYTES as usize])
            .unwrap();
        drop(file);

        let legacy = FileChecksum {
            sha256: digest_sampled_legacy(&path, size).unwrap(),
            size,
            sampled: true,
            sample_bytes: SAMPLE_CHUNK_BYTES,
        };
        verify_file(&path, &legacy).unwrap();

        // 旧抽样不覆盖中间：中间变化仍通过。
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.seek(SeekFrom::Start(size / 2)).unwrap();
        file.write_all(b"X").unwrap();
        drop(file);
        verify_file(&path, &legacy).unwrap();

        // 尾部变化会让旧抽样摘要不匹配。
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.seek(SeekFrom::Start(size - 1)).unwrap();
        file.write_all(b"Y").unwrap();
        drop(file);
        assert!(verify_file(&path, &legacy).is_err());
    }
}
