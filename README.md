# dytes

Design software package management tool: a single Rust binary that installs, updates, publishes, and configures applications, plugins, and dependencies.

## 命令

| 命令 | 说明 |
| --- | --- |
| `dytes install` | 安装应用、插件或依赖包；`--gui` 启动图形安装器 |
| `dytes update` | 检查并安装更新（`--check` / `--offline` / `--discover` / `--init`） |
| `dytes self-update` | 检查并升级 dytes 自身 |
| `dytes publish` | 发布当前包；`--dry-run` 只预览 |
| `dytes check` | 校验包清单 |
| `dytes test` | 本地包自检、在线更新依赖并演练安装 |
| `dytes init` | 初始化 `dytes.json` |
| `dytes config` | 管理 S3 凭证与平台配置 |
| `dytes logs` | 收集目录内文本日志并上传到 S3（`logs/年-月-日/<uuid>/<随机uuid>.log`） |
| `dytes setup` | 安装 dytes 自身（Windows：用户目录 + 用户 PATH；双击 exe 等同） |

完整参数与退出码见 [docs/cmd.md](docs/cmd.md)，每个命令的详细规划见 [docs/commands/](docs/commands/README.md)。

## 系统要求

| 平台 | 最低要求 |
| --- | --- |
| Windows | 完整版要求 Windows 10 及以上（产物含 Win10-only API，Windows 7 / 8.1 会在加载器阶段报 `0xC0000139`，详见 [docs/issues.md](docs/issues.md) I-22）。低配机器与 Win7 方向请用 **Windows Lite**（无 GUI，构建于 `lite/`，待实机验证） |
| Linux | glibc ≥ 2.35（Ubuntu 22.04 / Debian 12 及更新）；GUI 需要 X11 或 Wayland、OpenGL、fontconfig |
| Linux ARM64 | glibc ≥ 2.35（aarch64 桌面发行版）；运行时依赖同 Linux，产物后缀 `.arm`，动态库后缀 `.alib` |
| macOS | macOS 11 及以上，universal2（Apple Silicon 与 Intel 均可运行） |

## 快速开始

```bash
dytes config set s3.access_key
dytes config set s3.secret_key

dytes init --type sys --name info_lib
dytes check
dytes publish --dry-run
dytes publish
```

安装 Piksel 应用（图形界面可选择安装位置）：

```bash
dytes install --gui --dir D:\Piksel
```

## 构建与测试

```bash
cargo build --release --locked
cargo test --locked
cargo clippy --all-targets -- -D warnings
```

默认构建不包含 GUI，用于 GitHub Action：

```bash
cargo build --release --locked
```

对外发布需要启用 `gui` feature：

```bash
cargo build --release --features gui
```

发布流程共 6 个构建：

- Windows / Linux / Linux ARM64 / macOS 四个带 GUI 的发布构建；
- 1 个 Windows Lite（无 GUI）构建：`dytes-windows-lite.exe`，构建 `lite/` 独立项目，
  使用 rust-win7 工具链，目标 Windows 7 兼容；不链接 Slint / OpenGL / aws-sdk；
- 2 个 Linux 无 GUI 的 Action 构建（x64 与 ARM64）。

发布产物后缀按平台分类固定：`windows_x64` `.exe`、`linux_x64` `.bin`、
`linux_arm64` `.arm`、`macos` `.app`，并在 `dytes.json` 的 `platform-exports` 中按
规范平台分类（`windows_x64` / `linux_x64` / `linux_arm64` / `macos_x64` /
`macos_arm64`）声明，同时保留旧目录/别名兼容旧客户端。

Lite 版本只发布到版本化目录与 GitHub Release（`core/dytes/<version>/windows_x64/dytes-lite.exe`，
同时保留旧目录 `core/dytes/<version>/windows/dytes-lite.exe`），不进入 `latest` 清单。
0.2.32 起 Lite 的 `self-update` 与 `update` 更新自身时固定下载 `dytes-lite.exe`，
不会再被完整版覆盖；0.2.31 及更早的 Lite 仍会被替换为完整版，需先手动升级。
`dytes setup` 与双击安装在 Lite 版本中同样可用；Lite 不提供 `publish` / `check` / `test` 与 `--gui`。

各平台产物的系统依赖（glibc / VC++ 运行库 / 最低 Windows 版本 / macOS 架构）与
降低依赖的改造方案见 [docs/packaging.md](docs/packaging.md)。

## 文档

- [设计与包模型](docs/dytes.md)
- [命令清单](docs/cmd.md)
- [设计插件 MCP 规范](docs/mcp.md)
- [官方 MCP 规范对照](docs/mcp-official.md)
- [GitHub Action](docs/action.md)
- [已知问题](docs/issues.md)
- [代码规范](skills/code.md)
- [测试环境规范](skills/testenv.md)

## 发布

同步 `dytes.json`、`Cargo.toml`、`Cargo.lock` 三处版本号，提交后打 tag 并推送：

```bash
git tag vX.Y.Z
git push origin main --tags
```

GitHub Actions 会构建各平台产物并更新 `latest` 清单；之后可用 `dytes self-update` 升级自身。

## License

MIT
