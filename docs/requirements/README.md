# 需求文档

待实现功能的需求与设计约定。已完成并发布的变更记录在 [../issues.md](../issues.md)。

| 文档 | 状态 | 说明 |
| --- | --- | --- |
| [windows-installer.md](windows-installer.md) | 关键决策已确认，细节待评审 | `dytes-windows.exe` 免 irm / PowerShell 双击自安装：安装到用户目录、写用户 `PATH`、校验与回滚、卸载 |
| [windows7-lite.md](windows7-lite.md) | 已实现，待 Win7 实机验证 | Windows 7 兼容 Lite：`lite/` 独立项目 + rust-win7 工具链 + 无 GUI + 轻量只读 S3；详细分析见 [feature/lite-low-version-compat.md](../feature/lite-low-version-compat.md) |
| [large-file-chunks.md](large-file-chunks.md) | 已实现（0.2.34；2026-12-12 调整） | 所有导出文件按 SHA-256 内容寻址分片：4 MiB/片，小文件 1 片、空文件 0 片，避免重复提交 |
