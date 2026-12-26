# dytes 设计说明

## 1. 定位

`dytes` is a package management tool for design software: a single binary that installs, updates, publishes, and configures applications, plugins, and dependencies.
命令与参数见 [cmd.md](cmd.md)。

## 2. 代码结构

```text
src/
├── main.rs        CLI 定义与分派
├── install/       安装引擎（installer / package / s3 / dirs / cli）
├── update/        更新引擎（dytes / update_* / self_update / loader / script …）
├── publish/       发布（dytes / loader / cli）
├── test.rs        包自检与离线安装演练
├── init.rs        dytes init
└── utils/         共用层：清单、平台、版本、校验、凭据、配置、模板、S3、GUI
ui/                Slint 页面（gui feature）
tests/             集成测试
```

共用逻辑只放在 `src/utils`；`install` / `update` / `publish` 内部不再有子目录。
约定见 [../skills/code.md](../skills/code.md)。

## 3. 包模型

### 3.1 类型与远程布局

| type | 安装位置 | 远程前缀 | 索引 |
| --- | --- | --- | --- |
| `app` | 安装根目录 | `app/` | `app/packages.json` |
| `core` | 安装根目录 / `libary/` | `core/` | `core/packages.json` |
| `sys` | `libary/` | `system/` | `system/packages.json` |
| `web` | `web/<name>/` | `webs/` | `webs/packages.json` |
| `design_plugins` | `plugins/<name>/` | `design_plugins/` | `design_plugins/packages.json` |
| `design_soft` | `apps/<name>/` | `design_soft/` | `design_soft/packages.json` |
| `model` | `models/` | `models/` | `models/packages.json` |

产物路径：`<prefix>/<name>/<version>/[<platform>/]<file>`。

### 3.2 清单 `dytes.json`

```json
{
  "name": "info_lib",
  "uuid": "8b2cd615-eacf-43fb-a2c9-d6f0a8195946",
  "version": "0.1.0",
  "type": "sys",
  "exports": {},
  "platform-exports": {
    "windows": {
      "./target/release/info_lib.dll": {
        "file": "info_lib.dll",
        "sha256": "<完整 SHA-256>"
      }
    }
  },
  "init": [],
  "dependencies-core": {},
  "dependencies-sys": {},
  "dependencies-web": {},
  "dependencies-model": {},
  "test-dependency": {
    "sys": { "info_lib": "0.1.0" },
    "web": { "setting": "0.2.0" }
  }
}
```

- `name`、`uuid`、`version`、`type` 必填；
- `exports` 与 `platform-exports` 至少一个非空（`--manifest-only` 包除外）；
- 依赖版本使用 semver，支持 `^` / `~` 与 `?` / `optional:` 可选标记；
- `design_plugins` / `design_soft` 不写入应用根清单，只记录在 `dytes.lock`；
- `test-dependency` 按包类型分组，仅用于 `dytes test`；它不会参与普通
  `update`，测试时与清单 `dependencies-*` 合并后在线更新下载到 `.dytes/env/`
  （当前包自身不下载，见 [commands/test.md §4.1](commands/test.md#41-依赖下载规则)）；
- 设计插件的 `mcp` 字段固定为 `mcp.json`，MCP 工具的文件布局、字段与校验规则
  见 [mcp.md](mcp.md)；
- `exports` / `platform-exports` 的 value 有两种写法：
  - 旧格式：`"info_lib.dll"`（安装文件名，目录由包类型决定）；
  - 新格式：`{ "file": "info_lib.dll", "sha256": "<完整 SHA-256>" }`。
  发布时会对当前平台的每个导出计算 SHA-256 并写回本地 `dytes.json`，远端清单使用新格式；
- value 是**安装文件名（可含子目录）**，不是相对包根的目标路径：目录由包类型决定
  （`sys` → `libary/`，`core` → 应用根，`web` → `web/<name>/`）。
  例如 `sys` 包写 `"info_lib.dll"` 会装到 `libary/info_lib.dll`；写成
  `"libary/info_lib.dll"` 会得到 `libary/libary/info_lib.dll`；
- 所有导出文件在发布时都按 4 MiB 切片，上传到
  `large/<sha256>/<五位序号>`，全部分片成功后上传 `large/<sha256>/info`
  （JSON：`{"chunks": N, "size": S}`），不再上传原文件；小于 4 MiB 的文件
  只有 1 片，空文件为 0 片；`info` 已存在时视为内容已发布，跳过上传；
- 下载时若清单条目带 `sha256`，先探测 `large/<sha256>/info`：存在则下载分片、
  本地合并并校验完整 SHA-256；不存在则按普通文件下载；
- `checksums` 继续记录所有导出文件的完整 SHA-256，兼容既有校验逻辑。

### 3.3 锁文件 `dytes.lock`

记录已安装包的 `uuid`、`name`、`type`、`version`、`loader` 与声明版本；
新记录以 `uuid` 为主键，旧锁文件按 `name` 兼容读取。安装成功后才更新。

## 4. 配置与凭证

优先级：环境变量 > 用户配置 > 内置默认值。环境变量与配置键见
[cmd.md §3](cmd.md#3-dytes-config)。

- 日志、错误与 `--json` 默认不输出密钥；
- `install` / `update` 只需要读权限，`publish` 需要写权限；
- 配置文件 Unix 权限 `0600`，Windows 使用用户配置目录默认 ACL。

## 5. 关键行为

- **install**：应用安装走更新引擎；插件下载完成后通过 FFI 调用 `plugin_lib` 的
  `install_plugin` / `update_plugin` 登记插件数据库，设计软件只写包目录；
  依赖包先写入应用清单，再只安装目标包。
- **update**：支持全量、按类型、离线、检查、启动更新；单项失败不阻断其它项。
- **publish**：先上传全部产物，再更新 `packages.json`；`--dry-run` 不联网。
- **check**：离线校验清单与导出文件，设计插件执行完整规则。
- **test**：复用 check 规则；自动创建 `.dytes/` 并写入 `.gitignore`，当前包
  使用本地构建产物，依赖（清单 `dependencies-*` 加 `test-dependency` 补充）
  在线更新下载到 `.dytes/env/`，再在 `.dytes/` 内演练安装并生成锁文件。
- **self-update**：读取 `core/dytes` 清单，下载并用 `.sha256` 校验后替换自身。

## 6. 平台与平台分类

dytes 明确统一两套名称：

- **系统名称**：`windows`、`linux`、`macos`；
- **平台芯片（架构）**：`x64`、`arm64`。

平台分类统一使用 `<系统名称>_<平台芯片>`：

| 平台分类 | 系统名称 | 平台芯片 | 兼容回退分类（按顺序） |
| --- | --- | --- | --- |
| `windows_x64` | `windows` | `x64` | `win_x64`、`windows` |
| `windows_arm64` | `windows` | `arm64` | `win_arm64`、`windows` |
| `linux_x64` | `linux` | `x64` | `linux` |
| `linux_arm64` | `linux` | `arm64` | `arm`、`linux` |
| `macos_x64` | `macos` | `x64` | `mac_x64`、`macos` |
| `macos_arm64` | `macos` | `arm64` | `mac_arm64`、`macos` |

当前平台由 `DYTES_PLATFORM` / `PIKSEL_PLATFORM` 或系统（OS + CPU 架构）决定；
未显式指定时按上表输出规范平台分类，例如 Intel Mac 输出 `macos_x64`。

历史通用平台名 `windows` / `linux` / `macos` 仍有效，显式指定时只匹配自身
（例如 `--platform macos` 只匹配 `macos` 通用分类，适合 universal2 产物）；
`win_x64` / `mac_x64` 等简写作为输入别名归一化为规范分类名
`windows_x64` / `macos_x64`。其它别名：`Win32` / `win` → `windows`，
`darwin` / `osx` / `mac` → `macos`，`x86_64-apple-darwin` / `macos_x86_64` →
`macos_x64`，`aarch64-apple-darwin` / `macos_aarch64` → `macos_arm64`，
`x86_64-unknown-linux-gnu` / `linux_x86_64` → `linux_x64`，
`aarch64-unknown-linux-gnu` / `linux_aarch64` → `linux_arm64`；
未带系统的 `arm` / `arm64` / `aarch64` 统一按 Linux ARM64（`linux_arm64`）处理，
并回退旧 `arm` / `linux` 清单分类。`x86_64` / `amd64` 统一视为芯片 `x64`，
`aarch64` / `arm64` 统一视为芯片 `arm64`。

**更新下载支持该平台的所有文件分类**：当 `platform-exports` 非空时，dytes 按
平台分类顺序（架构专用在前、通用回退在后）收集所有命中的分类并一起下载，同一
目标文件由高优先级分类覆盖低优先级分类。例如 `macos_x64` 主机同时匹配
`macos_x64`、`mac_x64`（旧简写分类）与 `macos`（通用分类），命中的分类中的文件
都会下载：

```json
"platform-exports": {
  "macos":       { "./res/common.json": "common.json" },
  "macos_x64":   { "./bin/piksel-x64": "piksel.app" },
  "macos_arm64": { "./bin/piksel-arm64": "piksel.app" }
}
```

Intel Mac（`macos_x64`）会下载 `macos_x64` 与 `macos` 两个分类的文件；Apple
Silicon（`macos_arm64`）会下载 `macos_arm64` 与 `macos` 的文件。
`platform-exports` 为空时回退顶层 `exports`。`check` / `test` 同样校验所有命中的
分类；`publish` 按最高优先级命中分类发布，并以实际命中的平台分类作为远程路径与
checksums 前缀。`platform-exports` 没有任何命中分类时报 `未发布平台 <平台>`。

产物后缀按平台分类与用途固定：

| 平台分类 | 可执行产物 | 动态库 | 说明 |
| --- | --- | --- | --- |
| `windows` / `windows_x64` / `windows_arm64` | `.exe` | `.dll` | Windows |
| `linux` / `linux_x64` | `.bin` | `.so` | x86_64 桌面 Linux |
| `linux_arm64` / `arm` | `.arm` | `.alib` | 桌面 Linux ARM64 |
| `macos` / `macos_x64` / `macos_arm64` | `.app` | `.dylib` | macOS（`macos` 可用于 universal2） |

**ARM 动态库规范**：所有由 dytes 管理的 `linux_arm64` / `arm` 平台动态库统一以
`.alib` 结尾（例如 `info_lib.alib`），用于 `sys` 包发布、安装到 `libary/` 以及
FFI 加载。为兼容早期按 `.so` 发布的包，`libary/` 查找顺序为 `.alib` → `.so`；
`update_sys` 在无平台目录的旧布局下会把 `.so` / `.alib` 归一化为 `.alib`。
Windows ARM 与 macOS Apple Silicon 不是 Linux `arm` 平台，仍分别使用 `.dll` / `.dylib`。

## 7. 约束

| 类别 | 要求 |
| --- | --- |
| 幂等 | 重复 install / update / init 不产生重复记录或文件 |
| 原子性 | 校验或下载失败不更新锁文件与索引 |
| 网络 | 超时、重试、失败清理；`--offline` 行为明确 |
| 安全 | 凭证只从配置 / 环境读取；日志脱敏；路径拒绝 `..` |
| 跨平台 | Windows / Linux / macOS，路径、扩展名、平台导出一致 |
| 可测试性 | 业务逻辑与 CLI / GUI 解耦；集成测试见 `tests/` |
| 测试隔离 | 测试产物只写 `.dytes/`；依赖在线更新下载到 `.dytes/env/`，不修改真实安装目录 |

## 8. 测试

集成测试位于 `tests/`，按命令分文件，通过真实二进制验证退出码与输出。
测试工作目录统一使用 `.dytes/`，规范见 [../skills/testenv.md](../skills/testenv.md)。
