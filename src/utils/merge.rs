//! 大文件切片合并：把 `large` 模块产生的切片按序号还原为原文件。
//!
//! 切片命名约定与 [`crate::utils::large`] 一致：`<原文件名>.part-<序号>`，
//! 序号从 0 开始。查找时会校验序号连续，避免缺片时静默合并出错误文件。

use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use crate::utils::large::PART_INFIX;

/// 按给定顺序合并切片到 `output`，返回写入的总字节数。
///
/// 会覆盖已存在的输出文件；输出父目录不存在时自动创建。
pub fn merge_parts(parts: &[PathBuf], output: &Path) -> Result<u64> {
    if parts.is_empty() {
        bail!("没有可合并的切片");
    }
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建输出目录失败: {}", parent.display()))?;
        }
    }

    let mut writer = BufWriter::new(
        File::create(output).with_context(|| format!("创建输出文件失败: {}", output.display()))?,
    );
    let mut total: u64 = 0;
    for part in parts {
        if !part.is_file() {
            bail!("切片不存在: {}", part.display());
        }
        let mut file =
            File::open(part).with_context(|| format!("打开切片失败: {}", part.display()))?;
        let copied = std::io::copy(&mut file, &mut writer)
            .with_context(|| format!("写入输出文件失败: {}", output.display()))?;
        total += copied;
    }
    writer
        .flush()
        .with_context(|| format!("写入输出文件失败: {}", output.display()))?;
    Ok(total)
}

/// 在 `dir` 中查找 `<base>.part-<序号>` 切片，按序号升序返回。
///
/// 要求序号从 0 开始且连续；缺失、重复或没有切片时报错。
pub fn find_parts(dir: &Path, base: &str) -> Result<Vec<PathBuf>> {
    let prefix = format!("{base}{PART_INFIX}");
    let entries =
        fs::read_dir(dir).with_context(|| format!("读取切片目录失败: {}", dir.display()))?;

    let mut indexed: Vec<(usize, PathBuf)> = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("读取切片目录失败: {}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() || !rest.chars().all(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            continue;
        }
        let index: usize = rest
            .parse()
            .with_context(|| format!("切片序号无效: {}", entry.path().display()))?;
        indexed.push((index, entry.path()));
    }

    if indexed.is_empty() {
        bail!("在 {} 中未找到 {} 的切片", dir.display(), base);
    }
    indexed.sort_by_key(|(index, _)| *index);
    for (expected, (index, path)) in indexed.iter().enumerate() {
        if *index != expected {
            bail!(
                "切片序号不连续：期望 {}，实际 {}（{}）",
                expected,
                index,
                path.display()
            );
        }
    }

    Ok(indexed.into_iter().map(|(_, path)| path).collect())
}

/// 查找并合并 `<base>` 的切片；`expected_size` 给定时校验总大小。
pub fn merge_file(
    dir: &Path,
    base: &str,
    output: &Path,
    expected_size: Option<u64>,
) -> Result<u64> {
    let parts = find_parts(dir, base)?;
    let written = merge_parts(&parts, output)?;
    if let Some(expected) = expected_size {
        if written != expected {
            bail!(
                "合并后大小不匹配: 期望 {} 字节，实际 {} 字节（{}）",
                expected,
                written,
                output.display()
            );
        }
    }
    Ok(written)
}
