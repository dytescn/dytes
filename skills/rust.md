# Rust 开发规范

本文件记录 dytes 仓库的 Rust 代码组织规范，适用于主项目 `src/` 与 Lite
分叉 `lite/src/`。后续按需增加条目；与 [code.md](code.md) 第 3 节保持一致。

## 1. 测试只写在 `tests/` 目录

`src/` 下的源码文件**不得**包含 `#[cfg(test)] mod tests`、`#[test]` 等测试代码；
所有测试统一放在仓库根目录的 `tests/` 目录中，按模块或功能拆分为独立文件。

```text
tests/
├── export_entry.rs
├── large_files.rs
├── cli_install.rs
└── ...
```

要求：

- 测试通过公共 API（`dytes::...`）验证行为，不直接依赖私有函数；
- 需要测试内部实现时，优先把可测试的行为提炼为公共接口，而不是把测试塞回
  `src/`；
- 新增测试必须遵守本条；存量 `src/` 内测试按模块逐步迁移，迁移时同步删除
  源码中的测试模块；
- Lite 分叉同理：`lite/src/` 不新增内联测试，测试放 `lite/tests/`。

## 2. `mod.rs` 只做模块声明

`mod.rs` 只允许：

- `pub mod` / `mod` 子模块声明；
- 必要的 `pub use` 重导出。

**不得**在 `mod.rs` 中编写函数、类型、常量或任何逻辑代码。

正确：

```rust
pub mod cli;
pub mod dytes;
pub mod loader;
```

错误：

```rust
pub mod cli;

pub fn run() { /* 逻辑代码 */ }
```

命令实现放在独立文件中，例如 `src/install/cli.rs`、`src/utils/config.rs`；
模块入口 `mod.rs` 只负责组装。

## 3. 自查方式

提交前检查：

```bash
# 列出仍在源码内声明测试的文件（存量应逐步减少，新增应为 0）
grep -rn "#\[cfg(test)\]" src lite/src

# 检查 mod.rs 是否只包含模块声明与重导出
```

新增代码违反上述任一条时，应先拆分文件或迁移测试，再提交。
