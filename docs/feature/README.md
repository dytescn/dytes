# Feature 文档

按功能归档的详细技术分析：现状走读、设计取舍、数据模型、算法、兼容性、性能、
安全、测试与实施计划；另含升级与整理 backlog。

| 文档 | 状态 | 说明 |
| --- | --- | --- |
| [large-file-chunks.md](large-file-chunks.md) | 方案已确认，待实现 | 大文件按 SHA-256 内容寻址分片上传与下载：>30 MiB 的非可执行 / 库文件按 1 MiB 切片，避免重复提交 |
| [lite-low-version-compat.md](lite-low-version-compat.md) | 已实现，待 Win7 实机验证 | Lite 版本面向低版本 Windows：无 GUI、8.4 MB、rust-win7 工具链，去除 Win8/10-only 导入符号与 combase |
| [upgrade-backlog.md](upgrade-backlog.md) | 持续维护 | 升级与整理 backlog：发布、下载、Lite、CLI、技术债、安全、测试与文档，按 P0–P2 排优先级 |

## 与 `requirements/` 的分工

| 目录 | 关注点 |
| --- | --- |
| [`../requirements/`](../requirements/README.md) | 需求基线：背景、目标、已确认决策、验收标准 |
| `feature/`（本文档目录） | 详细分析：代码走读、设计取舍、算法与状态机、性能 / 安全 / 兼容性、测试与实施 |

一个功能通常先有需求文档；进入设计或实现阶段后，在 `feature/` 下补充详细分析，
需求文档保留为决策与验收的入口。
