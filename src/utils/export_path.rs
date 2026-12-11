//! 导出目标的本地路径解析。
//!
//! `exports` / `platform-exports` 的 value 可以是纯文件名，也可以带子目录
//! （例如 `assets/css/base.css`）。安装 / 更新时必须保留该相对路径，否则
//! 下载落盘与校验路径不一致（见 `docs/issues.md` I-23）。

use std::path::{Path, PathBuf};

/// 一个导出文件在本地根目录下的落盘信息。
#[derive(Debug, Clone)]
pub struct ExportTarget {
    /// 完整本地路径：`root` + 导出相对路径。
    pub path: PathBuf,
    /// 父目录；下载时应直接写入该目录。
    pub dir: PathBuf,
    /// 文件名（不含目录）。
    pub name: String,
}

/// 在 `root` 下解析导出相对路径 `dest`。
pub fn resolve(root: &Path, dest: &str) -> ExportTarget {
    let path = root.join(dest);
    let dir = path.parent().unwrap_or(root).to_path_buf();
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or(dest)
        .to_string();
    ExportTarget { path, dir, name }
}
