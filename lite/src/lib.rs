//! dytes 统一入口库：CLI、共享工具、更新、安装与发布模块。

/// 是否为 Lite 构建（无 GUI / Windows 7 兼容）。
///
/// 由 `lite/build.rs` 在编译期写入；Lite 更新 `dytes` 自身时据此选择
/// `dytes-lite.exe`，避免 `dytes update` 把 Lite 覆盖成完整版。
pub const IS_LITE: bool = option_env!("DYTES_EDITION").is_some();

pub mod init;
pub mod install;
pub mod setup;
pub mod update;
pub mod utils;
