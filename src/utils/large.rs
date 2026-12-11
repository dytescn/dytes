//! 大文件切片工具：按 1 MiB 拆分为有序切片。
//!
//! [`split_file`] 提供 10 MiB 阈值的便捷入口；发布端使用不判断阈值的
//! [`split_file_chunks`]（是否切片由 `publish/dytes.rs` 的 30 MiB 阈值决定）。
//!
//! 切片文件名固定为 `<原文件名>.part-<序号>`，序号从 0 开始、零填充，
//! 字典序与读取顺序一致。`merge` 模块按同一约定查找并合并切片。
//!
//! 拆分会先清理输出目录中同一原文件名的旧切片，避免上次拆分的多余序号
//! 混入本次结果；源文件保持不变。

use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

/// 单个切片大小：1 MiB。
pub const CHUNK_SIZE: u64 = 1024 * 1024;

/// 拆分阈值：文件大小严格大于该值才拆分（10 MiB）。
pub const SPLIT_THRESHOLD: u64 = 10 * 1024 * 1024;

/// 切片文件名中序号前的分隔符。
pub const PART_INFIX: &str = ".part-";

/// 序号的最小零填充宽度；片数更多时自动加宽。
pub const MIN_INDEX_WIDTH: usize = 5;

/// `split_file` 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitOutcome {
    /// 文件不大于阈值，未拆分，返回源文件大小。
    Unchanged { size: u64 },
    /// 已拆分，`parts` 按顺序排列，`size` 为源文件大小。
    Split { parts: Vec<PathBuf>, size: u64 },
}

impl SplitOutcome {
    /// 是否实际发生了拆分。
    pub fn is_split(&self) -> bool {
        matches!(self, Self::Split { .. })
    }

    /// 切片路径；未拆分时为空。
    pub fn parts(&self) -> &[PathBuf] {
        match self {
            Self::Split { parts, .. } => parts,
            Self::Unchanged { .. } => &[],
        }
    }
}

/// 文件大小是否达到拆分条件（严格大于 10 MiB）。
pub fn should_split(size: u64) -> bool {
    size > SPLIT_THRESHOLD
}

/// 读取文件元数据，判断是否需要拆分。
pub fn should_split_file(path: &Path) -> Result<bool> {
    let metadata =
        fs::metadata(path).with_context(|| format!("读取文件信息失败: {}", path.display()))?;
    if !metadata.is_file() {
        bail!("不是普通文件: {}", path.display());
    }
    Ok(should_split(metadata.len()))
}

/// 生成第 `index` 个切片文件名（`total` 为总片数，用于确定序号宽度）。
pub fn part_name(file_name: &str, index: usize, total: usize) -> String {
    let width = MIN_INDEX_WIDTH.max(total.saturating_sub(1).to_string().len());
    format!("{file_name}{PART_INFIX}{index:0width$}")
}

/// 按 1 MiB 拆分文件到 `output_dir`。
///
/// - 不大于 10 MiB 时返回 [`SplitOutcome::Unchanged`]，不产生切片；
/// - 拆分前清理同名的旧切片；
/// - 源文件保留，不做删除或修改。
pub fn split_file(path: &Path, output_dir: &Path) -> Result<SplitOutcome> {
    let metadata =
        fs::metadata(path).with_context(|| format!("读取文件信息失败: {}", path.display()))?;
    if !metadata.is_file() {
        bail!("不是普通文件: {}", path.display());
    }
    let size = metadata.len();
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("文件名不是合法 UTF-8: {}", path.display()))?;

    fs::create_dir_all(output_dir)
        .with_context(|| format!("创建切片目录失败: {}", output_dir.display()))?;
    cleanup_parts(output_dir, file_name)?;

    if !should_split(size) {
        return Ok(SplitOutcome::Unchanged { size });
    }

    let parts = write_parts(path, output_dir, file_name, size)?;
    Ok(SplitOutcome::Split { parts, size })
}

/// 不判断阈值，直接按 1 MiB 拆分，返回按顺序排列的切片路径。
///
/// 空文件返回空列表；适用于调用方已经明确需要切片的场景。
pub fn split_file_chunks(path: &Path, output_dir: &Path) -> Result<Vec<PathBuf>> {
    let metadata =
        fs::metadata(path).with_context(|| format!("读取文件信息失败: {}", path.display()))?;
    if !metadata.is_file() {
        bail!("不是普通文件: {}", path.display());
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| format!("文件名不是合法 UTF-8: {}", path.display()))?;

    fs::create_dir_all(output_dir)
        .with_context(|| format!("创建切片目录失败: {}", output_dir.display()))?;
    cleanup_parts(output_dir, file_name)?;
    write_parts(path, output_dir, file_name, metadata.len())
}

fn write_parts(path: &Path, output_dir: &Path, file_name: &str, size: u64) -> Result<Vec<PathBuf>> {
    let total = size.div_ceil(CHUNK_SIZE) as usize;
    let mut reader = BufReader::new(
        File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?,
    );
    let mut parts = Vec::with_capacity(total);

    for index in 0..total {
        let name = part_name(file_name, index, total);
        let part_path = output_dir.join(&name);
        let mut writer = BufWriter::new(
            File::create(&part_path)
                .with_context(|| format!("创建切片失败: {}", part_path.display()))?,
        );
        let copied = std::io::copy(&mut reader.by_ref().take(CHUNK_SIZE), &mut writer)
            .with_context(|| format!("写入切片失败: {}", part_path.display()))?;
        writer
            .flush()
            .with_context(|| format!("写入切片失败: {}", part_path.display()))?;
        if copied == 0 {
            bail!(
                "源文件提前结束: {}（已写入 {} 个切片，期望 {} 个）",
                path.display(),
                index,
                total
            );
        }
        parts.push(part_path);
    }

    Ok(parts)
}

/// 删除输出目录中 `<file_name>.part-<数字>` 形式的旧切片。
fn cleanup_parts(output_dir: &Path, file_name: &str) -> Result<()> {
    let prefix = format!("{file_name}{PART_INFIX}");
    for entry in fs::read_dir(output_dir)
        .with_context(|| format!("读取切片目录失败: {}", output_dir.display()))?
    {
        let entry = entry.with_context(|| format!("读取切片目录失败: {}", output_dir.display()))?;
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
        if entry.file_type()?.is_file() {
            let path = entry.path();
            fs::remove_file(&path)
                .with_context(|| format!("删除旧切片失败: {}", path.display()))?;
        }
    }
    Ok(())
}
