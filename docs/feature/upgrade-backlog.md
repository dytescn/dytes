# Feature：升级与整理 backlog

**状态**：持续维护（2026-12-03 建立）
**用途**：把散落在 `requirements/`、`commands/`、`issues.md`、代码注释与发布流程中的
待整理、待升级事项集中记录，后续按优先级逐步处理。
**关联**：[README.md](README.md)、[../requirements/](../requirements/README.md)、[../issues.md](../issues.md)、[../commands/](../commands/README.md)

> 本文件只记录事项，不代表已排期或已实现。完成一项后把状态改为“已完成”，
> 不要删除历史；新增事项使用新的 `UB-xx` 编号。

## 1. 使用说明

### 1.1 优先级

| 优先级 | 含义 | 典型事项 |
| --- | --- | --- |
| P0 | 影响当前可用性、旧系统启动或发布正确性，应优先验证/修复 | Win7 实机验证、发布失败导致索引不可用 |
| P1 | 明显功能缺口、维护成本或安全风险，建议近期安排 | 大文件分片、下载逻辑重复、供应链 pin |
| P2 | 体验优化、文档同步、测试补强，可逐步处理 | `--json` 覆盖、文档示例更新、代码风格 |

### 1.2 状态

| 状态 | 含义 |
| --- | --- |
| 待评估 | 只记录，尚未确认方案 |
| 待设计 | 方向已确认，需要设计文档 |
| 待实现 | 方案已确认，等待排期 |
| 进行中 | 正在处理 |
| 已完成 | 已实现并验证 |

### 1.3 编号

- 使用 `UB-01`、`UB-02`……递增；
- 一个事项只对应一个编号，拆分子项时另开编号；
- 关联已有 issue / feature 时在“证据”列写清楚。

## 2. 优先级总览

| 优先级 | 建议先做 | 原因 |
| --- | --- | --- |
| P0 | UB-24 Win7 SP1 实机验证 | Lite 已构建但未实机确认，无法对外承诺兼容 |
| P1 | UB-01 大文件分片、UB-02 发布清单合并、UB-08 bucket 配置、UB-13 下载逻辑统一 | 直接影响发布正确性与维护成本 |
| P1 | UB-25 / UB-26 / UB-27 Lite CRT、TLS、工具链供应链 | 决定 Lite 能否长期可用 |
| P1 | UB-29 主版本与 Lite 分叉同步、UB-54 版本号同步 | 分叉与手工发布容易漏改 |
| P1 | UB-66 网络路径测试、UB-68 统一依赖门禁 | 目前 CI 主要覆盖离线路径 |
| P2 | 其余 CLI、文档、体验与测试项 | 可在功能迭代中顺带处理 |

## 3. 发布与包管理

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-01 | 内容寻址切片上传与下载 | 已实现（0.2.34；2026-12-12 起所有文件切片、4 MiB/片）：见 [req](../requirements/large-file-chunks.md)；发布端切片上传 + `info`，下载端按条目 `sha256` 重组 | 后续可补逐片摘要与失败重试 | P1 | 已完成 |
| UB-02 | 发布清单合并的幽灵条目与互斥清理 | `checksums` 合并只补缺；已删除文件可能被补回；大文件分片见 [需求](../requirements/large-file-chunks.md) | 合并时当前平台结果优先，只补其它平台键，互斥清理 | P1 | 待设计 |
| UB-03 | `--platform` 未贯穿正式发布 | `docs/commands/publish.md` 注明仅影响计划/校验；正式发布用当前系统平台 | 让 `--platform` 贯穿上传路径与清单；或明确只支持单平台发布并移除误导 | P1 | 待评估 |
| UB-04 | `--dry-run` 与正式发布两套计划逻辑 | `publish/cli.rs` 生成计划，`publish/dytes.rs` 重新遍历上传 | 抽同一计划对象，dry-run 与正式发布共用 | P2 | 待设计 |
| UB-05 | 正式发布 `--json` 无结果输出 | 当前 `--json` 只输出计划阶段 | 输出上传结果、索引更新结果、失败项 | P2 | 待实现 |
| UB-06 | 发布失败清理与可重试摘要 | 上传失败会中止，但已上传分片/对象保留；无回滚摘要 | 输出已上传对象、失败对象、重跑建议 | P2 | 待设计 |
| UB-07 | `packages.json` 并发写与原子性 | 多发布者同时更新时“最后写入者胜”；无版本/条件写 | 评估 S3 条件写或发布锁；至少文档说明 | P2 | 待评估 |
| UB-08 | 发布 bucket 硬编码 | `src/publish/dytes.rs` 使用 `let bucket = "packages"`，未使用 `s3.bucket` 配置 | 改为 `s3::bucket()` 或显式说明发布固定 bucket | P1 | 待实现 |
| UB-09 | 远程前缀映射重复 | `src/publish/dytes.rs::get_remote_prefix` 与 `src/utils/package.rs` 各有一份 | 统一到 `utils/package.rs`，发布与下载共用 | P2 | 待实现 |
| UB-10 | `--force` 语义分散 | `publish` / `install` / `self-update` / `init` 各自解释 | 统一“覆盖/重装/重传”的语义与文档 | P2 | 待评估 |
| UB-11 | 发布后回滚摘要 | 发布完成只输出成功，没有版本级回滚信息 | 输出版本、清单路径、可回滚的旧版本 | P2 | 待实现 |
| UB-12 | 发布说明文档维护方式 | 不再维护 `docs/release-*.md`（已移除）；历史版本发布说明以 GitHub Releases 为准，变更与问题记录在 `docs/issues.md` | 无需再补 0.2.5–0.2.34 的本地发布说明 | P1 | 已完成 |

## 4. 下载与更新

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-13 | 六个 `update_*` 下载循环重复 | `src/update/update_*.rs` 共约 1658 行，下载/校验/重命名逻辑相似 | 抽统一 `download_export` / 校验入口，减少分叉 | P1 | 待设计 |
| UB-14 | 分片下载统一入口 | 已实现（0.2.34）：各 `update_*` 通过 `large_download::download_export` 接入 | 可继续抽出统一 `download_export` 以减少循环重复（见 UB-13） | P1 | 已完成 |
| UB-15 | `.part` 命名冲突 | 使用 `with_extension("part")`，`scene.dat` → `scene.part`；极端情况下与另一导出同名 | 评估改为追加 `.part` 后缀；或在清单层禁止冲突名 | P2 | 待评估 |
| UB-16 | S3 路径识别硬编码 | `src/update/loader.rs::is_s3_path` 固定前缀列表 | 与 `utils/package.rs` 的前缀映射统一；新增布局时自动覆盖 | P2 | 待实现 |
| UB-17 | `update --type` 只影响 `--check` | `docs/commands/update.md` 参数表注明 | 让 `--type` 在完整更新链路生效 | P1 | 待实现 |
| UB-18 | 兼容参数未接线 | `--all` / `--auto` / `--install` / `--force` 保留但未接线 | 接线或从帮助中移除，避免误导 | P1 | 待评估 |
| UB-19 | `update --json` 只覆盖 `--check` | `docs/commands/update.md` 注明 | 输出完整更新事件流或最终结果 | P2 | 待实现 |
| UB-20 | 依赖下载串行 | 更新按依赖顺序逐个下载 | 评估并行下载、串行写锁 | P2 | 待设计 |
| UB-21 | `update --discover` 在 Lite 降级 | Lite 无 `ListObjectsV2`，见 [lite-low-version-compat.md](lite-low-version-compat.md) | 文档提示；或让 Lite 使用索引兜底 | P2 | 待评估 |
| UB-22 | 自更新下载重试/断点续传 | `docs/commands/self-update.md` 后续规划第 1 条 | 复用下载重试与 `.part` 机制 | P2 | 待实现 |
| UB-23 | 自更新备份/回滚 | 替换前只改名为 `.old`，成功后删除 | 明确失败回滚与旧版本保留策略 | P2 | 待评估 |

## 5. Lite 与低版本兼容

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-24 | Win7 SP1 实机验证 | CI 只验证导入表；[lite-low-version-compat.md](lite-low-version-compat.md) §9 列了用例 | 在 Win7 SP1 x64 跑 `--version` / `setup` / `install` / `update` / `self-update` | P0 | 待验证 |
| UB-25 | Lite CRT 依赖未门禁 | 发布 workflow 只检查 6 类 Win8/10-only 符号与 combase，不检查 `VCRUNTIME` / `api-ms-win-crt` | 在 Win7 实测 `dumpbin /imports`；必要时启用静态 CRT 并加门禁 | P1 | 待评估 |
| UB-26 | Lite TLS / 根证书 / 时钟 | `reqwest` 未显式启用 `rustls-tls`；Win7 证书库与 TLS 1.2 需验证 | Win7 实测 S3 握手；文档提示更新根证书与校时 | P1 | 待验证 |
| UB-27 | 自定义工具链供应链 | `Fenex/setup-rust-win7@v1` 非 GitHub 认证，浮动 tag | pin 到 release / commit SHA，记录升级流程 | P1 | 待实现 |
| UB-28 | `vendor/windows-core` 补丁维护 | 升级 `windows-core` 需重新把 3 个导出指向 `ole32.dll` | 写入维护清单；升级依赖时执行 | P2 | 待整理 |
| UB-29 | `lite/` 与主版本分叉同步 | 主 `src/` 46 文件 / 11365 行，Lite 41 文件 / 9342 行；手动同步 | 建立同步检查脚本或 CI diff 报告 | P1 | 待设计 |
| UB-30 | Lite 与完整版默认目录覆盖 | 两者安装后都落为 `dytes.exe`，默认目录相同 | 文档提示；安装器检测并提示使用不同 `--dir` | P1 | 待实现 |
| UB-31 | 32 位 / ARM64 未覆盖 | Linux ARM64 已于 0.2.33 覆盖（`.arm` 产物、动态库 `.alib`，见 I-24）；macOS 为 universal2；Windows ARM64 未单独构建；32 位仍未提供 | 评估 32 位需求；至少在文档说明 32 位不受支持 | P2 | 部分完成 |
| UB-32 | I-22 L-02 状态未同步 | 0.2.32 已修复 Lite 自更新覆盖完整版，`docs/issues.md` 的 L-02 与 W7-08 已同步 | — | P2 | 已完成 |
| UB-33 | Lite 下载页/文档提示 | README 已写系统要求；下载页与安装脚本不在本仓库 | 统一最低系统、Lite 与完整版区别、旧系统失败原因 | P2 | 待整理 |
| UB-34 | Lite 功能范围提示 | Lite 无 publish / check / test / GUI | 帮助、错误提示、文档统一说明 | P2 | 待实现 |

## 6. CLI 与命令

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-35 | `install --no-init` 未接线 | `docs/commands/install.md` 参数表 | 接线：安装后跳过 init 脚本 | P2 | 待实现 |
| UB-36 | `install --offline` 只覆盖依赖包 | 设计包仍走在线安装 | 明确范围，或为设计包实现本地缓存离线安装 | P2 | 待评估 |
| UB-37 | 依赖包先写清单后安装失败 | 安装失败时 `dytes.json` 已写入声明 | 先校验目标可安装，失败时回滚清单 | P1 | 待设计 |
| UB-38 | `install --json` 未覆盖设计包进度 | 仅部分链路输出 | 统一事件/结果结构 | P2 | 待实现 |
| UB-39 | 缺少卸载 / 列出已安装包 | 当前只有 install/update | 新增独立命令，避免继续堆在 install | P2 | 待评估 |
| UB-40 | `check` 规则集与路径安全检查 | `docs/commands/check.md` 后续规划 | 可配置规则集、绝对路径/`..` 检查、`--checksum`、错误码 | P2 | 待设计 |
| UB-41 | `check` / `test` 报告结构不统一 | 两套标签与 severity | 统一报告结构，便于 CI | P2 | 待实现 |
| UB-42 | `test --run-init` 与 CI 集成 | `docs/commands/test.md` 后续规划 | 增加可选 init 执行、`--json` 门禁、DLL/MCP 检查、缓存 | P2 | 待设计 |
| UB-43 | `config` 体验与管理能力 | 无 `config edit`、校验、profile、钥匙串、来源字段 | 按 `docs/commands/config.md` 后续规划逐项实现 | P2 | 待设计 |
| UB-44 | `init` 脚手架能力 | 无 `--from`、自动 `platform-exports`、缺失源提示 | 按 `docs/commands/init.md` 后续规划实现 | P2 | 待设计 |
| UB-45 | `--json` 与退出码规范不统一 | 各命令覆盖程度不同 | 定义通用 JSON envelope 与错误码，逐步迁移 | P2 | 待设计 |
| UB-46 | 帮助/兼容参数容易误导 | `docs/cmd.md` 注明“部分尚未接线” | 未接线参数从帮助隐藏或标注 experimental | P2 | 待实现 |

## 7. 代码结构与技术债

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-47 | `src/` 内测试与规范冲突 | `skills/code.md` 3.2 要求新测试放 `tests/`；`src/` 仍有约 22 个 `#[cfg(test)]` 模块 | 逐步迁移到 `tests/`，保留必要的私有函数测试重构为公共 API | P2 | 待整理 |
| UB-48 | `src/test.rs` 命名易混 | 它是 `dytes test` 命令实现，不是测试文件 | 改名（如 `selftest.rs`）或文档标注 | P2 | 待评估 |
| UB-49 | 错误类型两套 | `anyhow::Result` 与 `DytesError` 并存 | 统一边界：CLI 层 `DytesError`，内部 `anyhow`，明确转换 | P2 | 待设计 |
| UB-50 | 生产路径 `unwrap` / `expect` 审计 | 如 `src/publish/dytes.rs` 的 `to_str().unwrap()`；其余多在测试 | 审计非 UTF-8 路径、清单对象假设；改为可读错误 | P1 | 待审计 |
| UB-51 | 主版本 GUI 构建依赖 | `build.rs` 无条件依赖 `slint-build`；无 GUI 构建也会拉入 | 拆 `dytes-gui` crate 或预生成 Slint 代码 | P2 | 待设计 |
| UB-52 | 平台目录抽象分裂 | 主版本 `dirs`，Lite `platform_dirs` | 统一到一个轻量抽象，减少分叉 | P2 | 待设计 |
| UB-53 | 存储层分裂 | 主版本 `aws-sdk-s3`，Lite 轻量只读 S3 | 抽存储接口 `get/head/put/list`，按构建选择实现 | P2 | 待设计 |
| UB-54 | 版本号多处手工同步 | `Cargo.toml`、`Cargo.lock`、`dytes.json`、`lite/Cargo.toml`、`lite/Cargo.lock` 均已为 0.2.34（仍靠手工） | 发布脚本统一读取/写入，CI 校验一致 | P1 | 待实现 |
| UB-55 | 未声明 MSRV | 根 `Cargo.toml` 与 `lite/Cargo.toml` 均无 `rust-version` | 声明主版本 MSRV；Lite 标注工具链要求 | P2 | 待实现 |
| UB-56 | 远程路径/包类型映射重复 | `publish/dytes.rs` 与 `utils/package.rs`、`utils/dytes.rs` 各有一份 | 收敛到 `utils/package.rs` + `PackageType` | P2 | 待实现 |
| UB-57 | 配置键与默认值分散 | `utils/credentials.rs`、`utils/config.rs`、`s3.rs` 各维护一部分 | 集中配置模型与校验 | P2 | 待整理 |
| UB-58 | GitHub Actions 浮动 tag | `actions/checkout@v4`、`Fenex/setup-rust-win7@v1`、`Swatinem/rust-cache@v2` 等 | 逐步 pin 到 commit SHA；至少给第三方 action 加说明 | P2 | 待评估 |

## 8. 安全与可靠性

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-59 | S3 403 / 404 区分与错误分类 | I-01：又拍云不存在的对象可能返回 403；publish 读取失败处理复杂 | 统一错误分类；补充 ListObjects v1 降级或本地索引兜底 | P1 | 待设计 |
| UB-60 | 路径穿越与导出名校验 | publish 已拒绝绝对路径与 `..`；check 仍有后续规划 | 统一 publish/check/test 路径校验函数 | P1 | 待实现 |
| UB-61 | 日志脱敏审计 | 凭证默认 `****`；错误信息可能包含 URL / key | 统一日志入口，审计 S3 endpoint / key 输出 | P1 | 待审计 |
| UB-62 | 配置权限 | Unix `0600`；Windows 依赖用户配置目录 ACL | 复核 Windows ACL 与备份/迁移场景 | P2 | 待审计 |
| UB-63 | 供应链安全 | 自定义 Lite 工具链、第三方 action、依赖版本 | pin action、记录依赖来源、定期审计 | P1 | 待整理 |
| UB-64 | 产物签名 / 公证 | Windows 未签名，macOS 未签名/未公证，见 `docs/packaging.md` | 评估证书；至少提供下载页说明 | P2 | 待评估 |
| UB-65 | 发布文件完整性 | 目前 `.sha256` 用于 self-update；发布清单 checksums 为抽样 | 大文件 feature 引入完整 SHA；普通文件维持抽样 | P1 | 待实现 |

## 9. 测试与 CI

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-66 | 网络路径测试缺口 | `tests/` 主要覆盖离线 CLI；publish 上传、update 下载、分片无集成测试 | 引入 MinIO / 可控 S3 测试；或 `#[ignore]` live 测试 | P1 | 待设计 |
| UB-67 | Lite 跨平台矩阵 | CI 只检查导入表，未跑 Win7 / Win8 / Win10 实机 | 建立 Win7 SP1 虚拟机/实机回归清单 | P1 | 待验证 |
| UB-68 | 统一产物依赖门禁 | `docs/packaging.md` P1：Linux `ldd`、Windows `dumpbin`、macOS `otool` | 增加 `verify-runtime-deps` job | P1 | 待实现 |
| UB-69 | 固定 runner 版本 | 发布使用 `windows-latest` / `macos-latest` | 改为受支持的固定标签，升级时显式验证 | P2 | 待实现 |
| UB-70 | Linux 更低 glibc 基线 | 当前 glibc ≥ 2.35；I-05 记录过基线漂移 | 评估 `manylinux_2_28` 容器构建 | P2 | 待评估 |
| UB-71 | 测试目录清理 | 测试写 `.dytes/`；失败时可能残留 | CI 清理策略；避免污染工作区 | P2 | 待整理 |
| UB-72 | `cargo clippy -D warnings` 与 CI 一致性 | README 写了 clippy 命令；需确认 CI 是否强制执行 | 在 CI 中固定执行，避免本地/CI 不一致 | P2 | 待确认 |
| UB-73 | 发布前 `dytes test --json` 门禁 | `docs/commands/test.md` 后续规划 | 将包自检作为发布前置步骤 | P2 | 待设计 |

## 10. 文档体系

| 编号 | 事项 | 现状 / 证据 | 建议动作 | 优先级 | 状态 |
| --- | --- | --- | --- | --- | --- |
| UB-74 | 发布说明模板与 tag 流程 | 无 CHANGELOG；release 文档只到 0.2.4；tag 发布后没有固定检查清单 | 建立发布说明模板（版本、变更、最低客户端、系统要求、Lite 产物），并在 tag 流程中校验 | P1 | 待实现 |
| UB-75 | issues.md 顶部摘要未同步 | 已同步到 2026-12-10（I-24、0.2.33 ARM64、I-22 L-02） | 后续发布仍按“发布后同步顶部摘要与相关 issue 状态”执行 | P2 | 已完成 |
| UB-76 | `docs/action.md` 示例版本旧 | 示例已更新到 `v0.2.34`；后续发布需同步 | 发布时刷新示例版本，或改为占位符 | P2 | 已完成 |
| UB-77 | README 文档索引不全 | README 未列 `requirements/`、`feature/`、`commands/` | 与 `docs/README.md` 对齐 | P2 | 待整理 |
| UB-78 | 系统要求与 Lite 说明同步 | 仓库内已一致（README、packaging、lite/README 的 Win10 / Win7 / Lite 自更新说明已同步）；下载页与安装脚本不在本仓库 | 下载页发布时按仓库内措辞同步 | P1 | 部分完成 |
| UB-79 | MCP 规范未实现项 | `docs/mcp.md` §8.4 列了 5 条；`docs/mcp-official.md` 有改造建议与待决定事项 | 排期或明确不做的理由 | P2 | 待评估 |
| UB-80 | requirements / feature 分工维护 | 已建立 [feature/README.md](README.md) 说明分工 | 新功能先需求、再 feature 详细分析；索引同步 | P2 | 进行中 |
| UB-81 | 文档链接 / 表格自动检查 | 当前靠人工检查 | 加轻量脚本进 CI：Markdown 链接、代码围栏、表格列数 | P2 | 待实现 |

## 11. 建议迭代顺序

### 11.1 近期（先做）

1. **UB-24 Win7 SP1 实机验证**：这是 Lite 对外承诺的前提。
2. **UB-54 版本号同步**、**UB-74 发布说明缺口**、**UB-75 issues 状态同步**：
   成本低，直接影响发布可信度。
3. **UB-01 大文件分片**：方案已确认，按 feature 文档实现发布端 + 下载端。
4. **UB-02 发布清单合并**：与大文件分片一起处理，避免同键双表与幽灵条目。
5. **UB-08 bucket 配置**、**UB-13 下载逻辑统一**：发布/下载核心链路的正确性与维护性。

### 11.2 中期

1. UB-17 / UB-18 `update --type` 与兼容参数；
2. UB-25 / UB-26 / UB-27 Lite CRT、TLS、工具链供应链；
3. UB-29 Lite 分叉同步机制；
4. UB-59 / UB-60 / UB-61 错误分类、路径校验、日志脱敏；
5. UB-66 / UB-68 网络路径测试与统一依赖门禁；
6. UB-50 生产路径 `unwrap` 审计。

### 11.3 长期

1. UB-47 / UB-49 / UB-51 / UB-52 / UB-53 代码结构整理；
2. UB-40–UB-45 CLI 体验与 JSON/错误码规范；
3. UB-64 代码签名 / 公证；
4. UB-70 Linux 更低基线；
5. UB-79 MCP 规范补齐。

## 12. 维护规则

1. 新增事项使用下一个 `UB-xx` 编号，不重用已删除编号；
2. 完成事项只改状态，不删除行，保留决策历史；
3. 每个事项尽量写“证据”（文件、章节、issue 编号），避免只能靠记忆；
4. 与已有需求/feature 文档重复时，以需求/feature 为主，本文件只做索引与排期；
5. 每次发布后检查：版本号、release 说明、issues 状态、README 系统要求是否同步。
