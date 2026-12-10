# Feature：Lite 版本与低版本 Windows 兼容

**状态**：Lite 已实现，CI 导入表门禁通过；待 Windows 7 SP1 实机验证（2026-12-03）
**需求基线**：[../requirements/windows7-lite.md](../requirements/windows7-lite.md)
**问题记录**：[../issues.md](../issues.md) I-22（GitHub #37）
**关联**：[../packaging.md](../packaging.md)、[../commands/install.md](../commands/install.md)、[../commands/update.md](../commands/update.md)、[`../../lite/README.md`](../../lite/README.md)

> 本文聚焦 **Lite 为什么要做、低版本电脑到底卡在哪里、当前实现如何规避、还剩下
> 哪些风险**。构建细节以 `lite/` 与 `.github/workflows/` 为准。

## 1. 结论摘要

| 项目 | 结论 |
| --- | --- |
| Lite 定位 | 面向低版本 / 低端 Windows 电脑的无 GUI 版本，优先保证能启动、能安装、能更新 |
| 目标系统 | Windows 7 SP1 x64（当前主目标）；Win8 / 8.1 / Win10 早期版本理论上受益 |
| 产物 | `dytes-windows-lite.exe`，约 8.4 MB（完整版约 32 MB） |
| 工具链 | `Fenex/setup-rust-win7@v1`，`1.99.0-win7.1`（std 打过 Win7 兼容补丁） |
| 关键成果 | 导入表无 `SystemParametersInfoForDpi` / `ProcessPrng` / `WaitOnAddress` / `WakeByAddressSingle` / `GetSystemTimePreciseAsFileTime` / `RoOriginateErrorW`，且无 `combase.dll` |
| 关键结论 | 低版本兼容不是“缺 VC++ / UCRT / .NET”，而是 **PE 导入表引用了旧系统不存在的 API**；装运行库无法解决 |
| 当前状态 | 构建与发布链路已通；仍需 Win7 SP1 实机验证运行时行为 |
| 主要风险 | 自定义工具链供应链、`vendor/windows-core` 补丁维护、`lite/` 与主版本分叉、Win7 已 EOL |

## 2. 问题背景

### 2.1 现象

GitHub #37 的实测环境：

| 项 | 值 |
| --- | --- |
| 系统 | Windows 7 Ultimate SP1 x64（6.1.7601.65536） |
| 产物 | `dytes-windows.exe`（0.2.28 / 0.2.29，约 31.9 MB） |
| 运行库 | VC++ 2015–2022 x64、UCRT、.NET 4.8 均已安装 |
| 启动方式 | 双击 / 命令行 |
| 结果 | 进程在进入 `main` 前退出，退出码 `0xC0000139`（`STATUS_ENTRYPOINT_NOT_FOUND`） |

错误框：

```text
dytes-windows.exe - 无法找到入口
无法定位程序输入点 SystemParametersInfoForDpi 于动态链接库 user32.dll 上。
```

系统日志 `Application Popup`（事件 ID 26）记录同一条信息；进程约 0.5 秒退出，
窗口不出现。

### 2.2 用户常见误判

因为错误发生在加载器阶段，dytes 自己的错误处理没有机会运行：

- 用户看不到“缺少依赖”“网络失败”等可读提示；
- 容易判断为“文件损坏 / 下载不完整 / 缺运行库”；
- 反复安装 VC++、UCRT、.NET 都无法解决；
- 换一台 Windows 10 电脑又能运行，进一步加深“这台电脑环境有问题”的误判。

### 2.3 影响范围

| 系统 | 影响 |
| --- | --- |
| Windows 7 SP1 | 完全无法启动，含 `--version` |
| Windows 8 / 8.1 | 部分 Win8+ API 可用，但 std 的 Win10 API 仍可能导致失败 |
| Windows Server 2008 R2 / 2012 (R2) | 同对应客户端系统 |
| Windows 10 RTM / 1511 | 可能缺少后续 API |
| Windows 10 1809+ / 11 | 正常 |

结论：这不是单个用户的机器问题，而是**发布产物层面的系统基线问题**。

## 3. 根因分析

### 3.1 加载器在 `main` 之前失败

Windows PE 加载器在启动进程时解析导入表。只要导入表中有一个符号在当前系统的
DLL 中不存在，加载器就直接失败，dytes 的 `main` 不会执行。

因此：

- 不能用 dytes 自己的代码检测系统版本后再提示；
- 旧系统提示只能放在下载页、安装脚本或外部启动器中；
- 要兼容旧系统，必须让**最终 PE 的导入表**不含旧系统缺失的符号。

### 3.2 导入符号来源

0.2.29 的导入表分析：

| DLL | 导入符号 | 最低系统 | 来源 | Lite 处理 |
| --- | --- | --- | --- | --- |
| `user32.dll` | `SystemParametersInfoForDpi` | Windows 10 | Slint / winit GUI | 移除 GUI 与 Slint |
| `bcryptprimitives.dll` | `ProcessPrng` | Windows 10 | **Rust std** | rust-win7 工具链 |
| `api-ms-win-core-synch-l1-2-0.dll` | `WaitOnAddress` / `WakeByAddressSingle` | Windows 8 | **Rust std** | rust-win7 工具链 |
| `kernel32.dll` | `GetSystemTimePreciseAsFileTime` | Windows 8 | **Rust std** | rust-win7 工具链 |
| `combase.dll` | `CoTaskMemFree` / `CoCreateFreeThreadedMarshaler` | Windows 8 | `windows-core` / `dirs-sys` | `windows-sys` + `platform_dirs` + vendor patch |
| `api-ms-win-core-winrt-error-l1-1-0.dll` | `RoOriginateErrorW` | Windows 8 | `windows-core` | `windows-sys` 替代 |

关键点：**这些符号来自不同层面**，只处理其中一个不够。

### 3.3 为什么“只去掉 GUI”不够

Rust 1.78 起官方最低支持 Windows 10，标准库内部直接导入 Win10 API。即使完全不
编译 GUI：

- `ProcessPrng`、`WaitOnAddress`、`GetSystemTimePreciseAsFileTime` 仍然存在；
- `windows` crate 仍可能引入 `combase` / WinRT 错误 API；
- `dirs-sys` 在 Windows 上使用 COM 的 `CoTaskMemFree`；
- AWS SDK 的依赖链（hyper-util / windows-registry）也可能引入新 API。

因此 Win7 兼容必须同时满足：

```text
兼容的 Rust std（工具链）
+ 无 GUI / Slint
+ 不依赖 combase / WinRT 的 Windows 绑定
+ 不依赖会引入新 API 的目录 / 网络库
```

### 3.4 为什么装运行库无效

`SystemParametersInfoForDpi`、`ProcessPrng`、`WaitOnAddress` 等是**系统 DLL 的导出
函数**，不是 VC++ / UCRT 运行库的一部分。旧系统的 `user32.dll` /
`bcryptprimitives.dll` 根本没有这些导出，安装任何运行库都无法补上。

实测也确认：Win7 的 `bcryptprimitives.dll` 没有 `ProcessPrng` 导出。

### 3.5 根因分层

| 层面 | 问题 | 解决方向 |
| --- | --- | --- |
| 工具链 / 标准库 | Rust 1.78+ std 基线是 Win10 | 使用 std 打过 Win7 补丁的工具链 |
| GUI | Slint / winit 直接调用 `SystemParametersInfoForDpi` | 不编译 GUI |
| Windows 绑定 | `windows` crate 引入 combase / WinRT | 改用 `windows-sys` |
| 目录 / COM | `dirs-sys` 调用 `CoTaskMemFree` | 环境变量目录 |
| 云 SDK | AWS SDK 依赖链引入新 API | 轻量只读 S3 客户端 |
| 运行库 | 用户误以为缺 VC++ / UCRT / .NET | 文档说明；产物导入表门禁 |

## 4. 方案演进

### 4.1 早期评估

| 方案 | 内容 | 成本 | 结论 |
| --- | --- | --- | --- |
| A. 降级 AWS SDK | 锁定 2024 年中的 `aws-*` 版本，保留现有代码 | 中 | 需 pin 20+ crate，旧版无安全更新，Win7 兼容性仍需实测 |
| B. Lite 裁剪 + 轻量 S3 | 无 GUI，`reqwest` + 自实现 SigV4 替代 AWS SDK | 高 | **被采纳**，依赖更小、行为更可控 |
| C. patch Slint | fork winit 后端，动态探测 `SystemParametersInfoForDpi` | 高 | 不足：std 的 Win10 API 仍在 |
| D. 只降级 Slint | 回退到不含该调用的版本 | 低—中 | 不足：`ProcessPrng` 等仍在 |
| E. 旧工具链全量重建 | rustc ≤1.77 + 依赖降级 | 高 | 早期方案；最终由 rust-win7 自定义工具链替代 |

### 4.2 最终实现

最终采用“**独立 `lite/` 项目 + rust-win7 工具链 + 轻量只读 S3**”：

```text
主版本 src/ + Cargo.toml（stable + GUI + aws-sdk）
        │
        ├── lite/ 独立 Cargo.toml / Cargo.lock / src/
        │     ├── 无 GUI / Slint / Rfd
        │     ├── windows-sys 0.52
        │     ├── platform_dirs（环境变量）
        │     ├── 轻量只读 S3（SigV4 GET / HEAD / Range GET）
        │     └── vendor/windows-core（combase → ole32）
        │
        └── CI：Fenex/setup-rust-win7 1.99.0-win7.1
```

与早期“rustc 1.77”方案的区别：

| 项 | rustc 1.77 方案 | 最终 rust-win7 方案 |
| --- | --- | --- |
| 标准库 | 官方 1.77，最后支持 Win7 的稳定版 | 1.99.0-win7.1，std 打 Win7 补丁 |
| Cargo.lock | 必须 v3 | 可保持 v4 |
| 依赖 | 需大幅降级（reqwest/tokio/windows 等） | 可保留较新依赖 |
| 维护 | 旧工具链无安全更新 | 依赖第三方工具链补丁 |
| 风险 | 依赖版本旧、生态脱节 | 供应链与补丁可持续性 |

## 5. Lite 的设计

### 5.1 定位

Lite 不是“功能完整版”，而是：

- **能启动**：在低版本 Windows 上不因导入表失败；
- **能安装**：`setup` / 双击安装、写 PATH、校验、回滚；
- **能更新**：`install` / `update` / `self-update` 的核心路径；
- **体积小**：约 8.4 MB，适合低端电脑、慢网络；
- **无 GUI**：去掉 Slint / Rfd / OpenGL / WebView 依赖。

### 5.2 与主版本差异

| 项 | 主版本 | Lite |
| --- | --- | --- |
| 项目结构 | 根 `Cargo.toml` / `src/` | `lite/Cargo.toml` / `lite/src/` 独立分叉 |
| GUI | `gui` feature（Slint / Rfd） | 移除；无 `--gui` |
| `build.rs` | 编译 `ui/*.slint` | 只注入 `DYTES_EDITION` 与 `UPYUN_*` |
| Windows API | `windows` 0.62 | `windows-sys` 0.52 |
| 目录解析 | `dirs` 6 | `platform_dirs`（环境变量） |
| S3 | `aws-sdk-s3` / `aws-config` | 轻量只读客户端（SigV4） |
| 发布 | `dytes-windows.exe` | `dytes-windows-lite.exe` |
| 体积 | 约 32 MB | 约 8.4 MB |
| 命令 | 全部 | install / update / self-update / config / setup / init / help |

> 注意：Lite 的**发布产物名**是 `dytes-windows-lite.exe`，但 `setup` 安装后仍落为
> `dytes.exe`；默认安装目录与完整版相同（`%LOCALAPPDATA%\Programs\dytes`），
> 因此同一目录下 Lite 与完整版会互相覆盖。需要并存时使用不同的 `--dir`。

### 5.3 依赖替换

| 依赖 | 主版本 | Lite | 替换原因 |
| --- | --- | --- | --- |
| `slint` / `slint-build` / `rfd` | 1.16+ | 移除 | GUI 依赖 `SystemParametersInfoForDpi`，且体积大 |
| `aws-sdk-s3` / `aws-config` / `aws-credential-types` | 1.15x / 1.13 | 移除 | 依赖链引入 hyper-util / windows-registry 等新 API |
| `windows` | 0.62 | `windows-sys 0.52` | 避免 combase / WinRT 导出 |
| `dirs` | 6 | `platform_dirs` | `dirs-sys` 调用 `CoTaskMemFree`，引入 combase |
| `windows-core` | 0.62 | `vendor/windows-core` 补丁 | 将 3 个 COM 导出指向 `ole32.dll` |
| `reqwest` | 0.13.4 | 0.13.4 | 保留；需验证 Win7 下的 TLS 行为 |
| `tokio` | 1.52.3 | 1.52.3 | 保留；由 rust-win7 工具链保证 std 兼容 |

### 5.4 轻量只读 S3 客户端

`lite/src/utils/s3.rs` 只实现读取：

| 方法 | 用途 |
| --- | --- |
| `get_text` | 读取 `dytes.json` / `packages.json` |
| `head_size` | HEAD 获取对象大小 |
| `get_range` | Range GET 分块下载 |
| `download_to` | 下载到本地文件（含 `.part` 续传） |

不实现：

- `PutObject`（`publish` 需要）；
- `ListObjectsV2`（`update --discover` 需要）；
- multipart 上传。

技术要点：

- 使用 **path-style** URL：`{endpoint}/{bucket}/{key}`，与又拍云 S3 兼容层一致；
- 自实现 AWS Signature V4（`host` / `x-amz-content-sha256` / `x-amz-date`）；
- 只读能力足以覆盖普通用户的 `install` / `update` / `self-update`。

### 5.5 目录解析

`lite/src/utils/platform_dirs.rs` 用环境变量替代 `dirs`：

| 目录 | Windows | Linux / macOS |
| --- | --- | --- |
| home | `USERPROFILE` | `HOME` |
| config | `APPDATA` | `XDG_CONFIG_HOME` / `~/.config` |
| local data | `LOCALAPPDATA` | `XDG_DATA_HOME` / `~/.local/share` |
| desktop | `~/Desktop` | `~/Desktop` / `XDG_DESKTOP_DIR` |

这样避免 `dirs-sys` 在 Windows 上调用 COM，从导入表中移除 `combase.dll`。

### 5.6 `windows-core` 补丁

`lite/vendor/windows-core` 把：

```text
CoTaskMemAlloc
CoTaskMemFree
CoCreateFreeThreadedMarshaler
```

从 `combase.dll` 指向 `ole32.dll`。`ole32.dll` 在 Win7 上存在，且提供同名导出。

维护成本：升级 `windows-core` 时需要重新应用补丁；文档要求升级依赖时按
`lite/README.md` 重新打补丁。

### 5.7 构建标识与自更新

`lite/build.rs` 写入：

```text
DYTES_EDITION=lite
```

`lite/src/lib.rs`：

```rust
pub const IS_LITE: bool = option_env!("DYTES_EDITION").is_some();
```

用途：

1. `self-update` 固定选择 `dytes-lite.exe`，避免把 Lite 覆盖成完整版；
2. `update` 更新 `dytes` 自身时使用 `dytes-lite.exe`；
3. 测试与行为分支可据此区分。

0.2.31 的 Lite 存在“自更新把 Lite 替换成完整版”的问题；0.2.32 已修复
（commit `e8f06a9`）。仍在用 0.2.31 及更早 Lite 的用户需要手动升级到 0.2.32+
才能获得安全的自更新行为。

## 6. 命令范围与功能降级

| 命令 | 主版本 | Lite | 说明 |
| --- | --- | --- | --- |
| `install` | ✅ | ✅ | 核心安装路径 |
| `update` | ✅ | ✅ | 核心更新路径；`--discover` 降级 |
| `self-update` | ✅ | ✅ | 使用 `dytes-lite.exe` |
| `config` | ✅ | ✅ | S3 凭证与工具配置 |
| `setup` | ✅ | ✅ | 安装自身、写 PATH、双击安装 |
| `init` | ✅ | ✅ | 生成 `dytes.json` |
| `help` / `--version` | ✅ | ✅ | 基础可用性 |
| `publish` | ✅ | ❌ | 需要 S3 写 / 列举 |
| `check` | ✅ | ❌ | 设计插件完整校验依赖主版本模块 |
| `test` | ✅ | ❌ | 在线依赖下载与测试环境依赖主版本模块 |
| `--gui` | ✅ | ❌ | 无 GUI |

降级细节：

- `update --discover` 需要 `ListObjectsV2`；Lite 的 `list_keys` 返回“不支持列举”，
  因此依赖 `packages.json` 索引；
- 设计插件的完整清单校验（`check` / `publish` 前置）在 Lite 中不可用；
- 文档与命令帮助必须明确说明，避免用户误以为 Lite 是完整替代品。

## 7. 兼容性分析

### 7.1 系统矩阵

| 系统 | 架构 | 状态 | 说明 |
| --- | --- | --- | --- |
| Windows 7 SP1 | x64 | **目标，待实机验证** | 导入表已通过 CI 门禁 |
| Windows 8 / 8.1 | x64 | 理论可用，未验证 | 导入表不再引用 Win8+ 缺失符号 |
| Windows 10 RTM / 1511 | x64 | 理论可用，未验证 | 同上 |
| Windows 10 1809+ / 11 | x64 | 可用 | 主目标之外，Lite 也可运行 |
| Windows 7 / 10 | x86 | 未提供 | 当前只构建 x86_64 |
| Windows on ARM64 | arm64 | 未提供 | 未评估 |

### 7.2 运行库与 CRT

需要区分两类依赖：

1. **系统 DLL 导出**：CI 已检查 6 类 Win8/10-only 符号与 `combase.dll`；
2. **CRT / 运行库**：`VCRUNTIME140.dll`、`api-ms-win-crt-*` 是否仍被导入，取决于
   构建时的 CRT 链接方式。

当前 CI 只对第 1 类做门禁，不检查第 2 类。Win7 实机验证时必须确认：

```powershell
dumpbin /imports dytes-windows-lite.exe | findstr /i "VCRUNTIME api-ms-win-crt"
```

如果仍依赖动态 CRT，需要在构建中启用静态 CRT，或在下载页明确运行库要求。
在未验证前，不应对外承诺“无需任何运行库”。

### 7.3 网络 / TLS

Lite 使用 `reqwest`，当前 `Cargo.toml` 未显式启用 `rustls-tls`；Windows 下 TLS
后端跟随 `reqwest` 默认配置。Win7 需要重点验证：

| 项 | 风险 | 验证 |
| --- | --- | --- |
| TLS 1.2 | Win7 默认可能未启用 TLS 1.2 | 确认 S3 endpoint 握手成功 |
| 根证书 | Win7 根证书库可能过期 | 更新根证书后重试 |
| SNI | 旧系统 / 代理可能不支持 | 直连与代理分别测试 |
| 时钟偏差 | SigV4 对时间敏感 | 检查系统时间与 `x-amz-date` |
| 证书链 | 中间证书缺失 | 用 `curl -v` / 浏览器对照 |

如果 Win7 上 TLS 失败，优先检查系统补丁与根证书，而不是改 dytes 代码。

### 7.4 功能兼容

| 功能 | 依赖 | Lite 行为 |
| --- | --- | --- |
| 安装 / 更新 | GET / HEAD / Range GET | 支持 |
| 自更新 | GET + `.sha256` | 支持，固定 `dytes-lite.exe` |
| 发布 | PUT / 列举 | 不支持 |
| 发现未声明包 | ListObjectsV2 | 不支持，提示降级 |
| GUI 安装 | Slint / Rfd | 不支持 |

### 7.5 与完整版共存

| 项 | 行为 |
| --- | --- |
| 产物名 | 发布资产 `dytes-windows-lite.exe` vs `dytes-windows.exe` |
| 安装目标 | 两者安装后都落为 `dytes.exe` |
| 安装目录 | 默认同一个 `%LOCALAPPDATA%\Programs\dytes`；**同一目录会互相覆盖** |
| 并存方式 | 使用不同 `--dir`（例如 `--dir D:\dytes-lite`） |
| 配置 | 共用 `%APPDATA%\dytes\config.toml` |
| 自更新 | Lite 固定 `dytes-lite.exe`；完整版按清单导出 |
| 发布清单 | Lite 只进版本化目录，不更新 `latest` 清单 |

结论：Lite 是“替代完整版”的低版本产物，不是可以默认并存的第二份安装；
需要并存时必须显式指定不同的安装目录。文档与安装提示应说明这一点。

## 8. 构建与发布

### 8.1 工具链

| 项 | 值 |
| --- | --- |
| Action | `Fenex/setup-rust-win7@v1` |
| 版本 | `1.99.0-win7.1` |
| 架构 | `x86_64` |
| 作用 | 安装 std 打过 Win7 兼容补丁的工具链 |
| 风险 | 非 GitHub 认证 action，建议 pin 到 release / commit SHA |

### 8.2 构建

```bash
cd lite
cargo build --release --locked
```

`lite/` 是独立 Cargo 项目（`[workspace]` 空表），不参与根项目 feature 解析；
没有 GUI feature，也不依赖 `aws-sdk` / `dirs` / `windows` crate。

### 8.3 CI

| Workflow | 触发 | 作用 |
| --- | --- | --- |
| `.github/workflows/lite-build.yml` | push `lite/**` / 手动 | 构建 Lite，报告导入表；迁移阶段**仅报告不阻断** |
| `.github/workflows/release.yml` 的 `build-windows-lite` | 发布 | 构建 Lite，执行**阻断式**导入表门禁，上传 GitHub Release 与 S3 |

### 8.4 导入表门禁

`release.yml` 使用 `dumpbin /imports` 检查：

```text
SystemParametersInfoForDpi
ProcessPrng
WaitOnAddress
WakeByAddressSingle
GetSystemTimePreciseAsFileTime
RoOriginateErrorW
combase.dll
```

任一存在即失败。这是防止后续依赖升级把 Win8/10-only API 重新引入的关键门禁。

### 8.5 产物与路径

| 项 | 值 |
| --- | --- |
| GitHub Release 资产 | `dytes-windows-lite.exe` |
| S3 上传名 | `dytes-lite.exe` |
| S3 路径 | `core/dytes/<version>/windows/dytes-lite.exe` |
| 校验文件 | 同名 `.sha256` |
| `latest` 清单 | **不更新**；Lite 只进版本化目录 |
| 内置凭据 | 构建时写入 `UPYUN_*`，CI 校验二进制中确实包含 |

### 8.6 自更新

| 版本 | 行为 |
| --- | --- |
| ≤ 0.2.31 | `self-update` 可能下载完整版 `dytes.exe`，在 Win7 上重新失败 |
| ≥ 0.2.32 | 固定下载 `dytes-lite.exe`（`IS_LITE` 分支） |

因为 Lite 不更新 `latest` 清单，Lite 自更新读取的是 `core/dytes/dytes.json` 的
版本信息，但下载目标固定为 `dytes-lite.exe`；该版本的 Lite 产物必须已上传到
`core/dytes/<version>/windows/dytes-lite.exe`。

## 9. 验证计划

### 9.1 CI 门禁

| 编号 | 检查 | 期望 |
| --- | --- | --- |
| CI-01 | `lite-build.yml` 构建 | 成功 |
| CI-02 | 导入表报告 | `win8_10_only=[none]`、`combase=False` |
| CI-03 | `release.yml` `Verify Lite PE imports` | 无 6 类符号、无 combase，否则阻断发布 |
| CI-04 | 内置凭据校验 | 二进制包含 `UPYUN_API_KEY` / `UPYUN_API_SECRET` |
| CI-05 | `.sha256` | 与产物一致 |

### 9.2 Windows 7 SP1 实机

按 I-22 §10.1 执行，核心用例：

| 编号 | 操作 | 预期 |
| --- | --- | --- |
| W7-01 | `--version` / `--help` | 正常输出，不报 `0xC0000139` |
| W7-02 | 双击 Lite | 安装模式：在线检查 → 下载 → 校验 → 写安装目录 → 提示新终端 |
| W7-03 | `setup --offline --dir D:\dytes --no-path` | 成功安装内置版本，不改 PATH |
| W7-04 | 连续执行两次 `setup` | PATH 不重复，原有 `%VAR%` 保留 |
| W7-05 | `install core cyctron` | 下载、SHA-256 校验、命令入口可用 |
| W7-06 | `update --check` | 正常读取清单并输出 |
| W7-07 | `self-update` | 升级到新版 Lite，不覆盖为完整版 |
| W7-08 | 断网 / 5xx | 重试与错误提示正常 |
| W7-09 | 路径含空格 / 中文 | 安装、PATH、入口正常 |
| W7-10 | 重复安装 / 覆盖 | 原子替换、备份、配置不丢 |
| W7-11 | `publish` / `check` / `test` / `--gui` | 子命令不存在或参数错误，不 panic |
| W7-12 | 网络 / TLS | S3 握手、证书、时钟正常 |

### 9.3 Windows 10 / 11 回归

| 编号 | 操作 | 预期 |
| --- | --- | --- |
| W10L-01 | `--version` / `setup` / 双击 | 与 Win7 一致 |
| W10L-02 | `install` / `update` | 正常 |
| W10L-03 | `self-update` | 升级为 Lite |
| W10L-04 | 与完整版使用不同 `--dir` 并存 | 目录 / PATH / 配置不冲突；同一默认目录会互相覆盖 |

### 9.4 产物检查命令

```powershell
# 导入表
dumpbin /imports dytes-windows-lite.exe | findstr /i "SystemParametersInfoForDpi ProcessPrng WaitOnAddress WakeByAddressSingle GetSystemTimePreciseAsFileTime RoOriginateErrorW combase"

# 可选：CRT 依赖
dumpbin /imports dytes-windows-lite.exe | findstr /i "VCRUNTIME api-ms-win-crt"

# 校验
certutil -hashfile dytes-windows-lite.exe SHA256
```

## 10. 已知限制与风险

| 编号 | 风险 | 说明 | 处理建议 |
| --- | --- | --- | --- |
| L-01 | Win7 实机未验证 | CI 只检查已知符号，无法覆盖全部运行时行为 | 按 §9.2 回归 |
| L-02 | 旧版 Lite 自更新覆盖为完整版 | ≤0.2.31 存在；0.2.32 已修复 | 0.2.31 及更早用户需先手动升级到 0.2.32+；I-22 已同步 |
| L-03 | 自定义工具链供应链 | `Fenex/setup-rust-win7@v1` 非 GitHub 认证 | pin 到 release / commit SHA，评估信任 |
| L-04 | `vendor/windows-core` 补丁 | 升级依赖时需重新指向 `ole32.dll` | 升级时按 `lite/README.md` 重打补丁 |
| L-05 | `lite/` 与主版本分叉 | 主 `src/` 变更不会自动进入 Lite | 合并前对照 `git log main -- src` 手动同步 |
| L-06 | 功能裁剪 | 无 publish / check / test / GUI | 文档、帮助、下载页明确说明 |
| L-07 | `update --discover` 降级 | 无 `ListObjectsV2` | 依赖 `packages.json`；索引缺失时提示 |
| L-08 | CRT 依赖未门禁 | CI 只检查 Win8/10-only 符号 | Win7 实测 `VCRUNTIME` / `api-ms-win-crt` |
| L-09 | TLS / 证书 / 时钟 | 旧系统常见问题 | 下载页提示更新根证书、校时 |
| L-10 | Win7 已 EOL | 无官方安全更新 | 明确支持边界，不承诺长期维护 |
| L-11 | 32 位 / Windows ARM64 未覆盖 | Lite 只构建 x86_64 Windows；Linux ARM64 由完整版 `arm` 产物覆盖 | 有需求再评估 |
| L-12 | 与完整版默认目录互相覆盖 | 两者安装后都落为 `dytes.exe`，默认目录相同 | 文档提示使用不同 `--dir`；必要时在安装器检测并提示 |

## 11. 验收标准

| 编号 | 验收项 |
| --- | --- |
| A1 | Lite 在 Windows 7 SP1 x64 上能执行 `--version` / `--help`，不出现 `0xC0000139` |
| A2 | `setup` / 双击安装可完成，PATH 写入正确且幂等 |
| A3 | `install` / `update --check` / `self-update` 在 Win7 上可用 |
| A4 | `self-update` 升级为 Lite，而不是完整版 |
| A5 | 导入表无 6 类 Win8/10-only 符号、无 `combase.dll` |
| A6 | 产物体积保持约 8–10 MB，无明显回退 |
| A7 | Windows 10 / 11 上 Lite 行为与 Win7 一致 |
| A8 | 完整版（GUI）行为无回归 |
| A9 | `publish` / `check` / `test` / `--gui` 在 Lite 中明确不可用 |
| A10 | 文档与下载页明确 Lite 的支持范围、限制与最低系统 |
| A11 | 文档明确 Lite 与完整版默认同目录会互相覆盖，并存需不同 `--dir` |

## 12. 后续工作

1. **Win7 SP1 实机回归**：按 I-22 §10 执行并记录结果；
2. **CRT 依赖确认**：检查 `VCRUNTIME` / `api-ms-win-crt`，决定是否静态 CRT；
3. **TLS / 根证书验证**：确认 Win7 上 S3 握手与 SigV4 时钟；
4. **供应链加固**：pin `Fenex/setup-rust-win7` 到 commit / release；
5. **补丁维护流程**：把 `vendor/windows-core` 升级步骤写入维护清单；
6. **分叉同步机制**：评估脚本 / CI 检查主 `src/` 与 `lite/src/` 的差异；
7. **是否提供 32 位 / Windows ARM64 Lite**：按用户需求评估；
8. **下载页提示**：最低系统、Lite 与完整版区别、旧系统无法运行的原因；
9. **同步 I-22**：L-02 已标记为“0.2.32 已修复”，实机验证结果待补。

## 13. 附录：相关代码与配置

| 内容 | 位置 |
| --- | --- |
| Lite 项目说明 | `lite/README.md` |
| Lite 依赖与补丁 | `lite/Cargo.toml`、`lite/Cargo.lock` |
| 构建标识 | `lite/build.rs`、`lite/src/lib.rs` |
| 轻量 S3 | `lite/src/utils/s3.rs` |
| 目录解析 | `lite/src/utils/platform_dirs.rs` |
| Windows-core 补丁 | `lite/vendor/windows-core` |
| 自更新 Lite 分支 | `lite/src/update/self_update.rs`、`lite/src/update/update_os.rs` |
| 日常 Lite 构建 | `.github/workflows/lite-build.yml` |
| 发布 Lite 构建 | `.github/workflows/release.yml` 的 `build-windows-lite` |
| 问题记录 | `docs/issues.md` I-22 |
| 需求基线 | `docs/requirements/windows7-lite.md` |
| 运行时依赖审计 | `docs/packaging.md` |
