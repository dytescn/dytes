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

## 6. 平台

当前平台由 `DYTES_PLATFORM` / `PIKSEL_PLATFORM` 或系统决定；
`Win32`、`darwin`、`osx` 等别名归一化为 `windows` / `macos`，
`arm64` / `aarch64` 归一化为 `arm`。桌面 Linux ARM64 自动识别为 `arm`，
其他平台仍为 `windows` / `linux` / `macos`。
发布与安装按 `platform-exports` 选择文件，未配置时回退 `exports`。

产物后缀按平台与用途固定：

| 平台 | 可执行产物 | 动态库 | 说明 |
| --- | --- | --- | --- |
| `windows` | `.exe` | `.dll` | Windows（含 Windows on ARM） |
| `linux` | `.bin` | `.so` | x86_64 桌面 Linux |
| `arm` | `.arm` | `.alib` | 桌面 Linux ARM64（aarch64） |
| `macos` | `.app` | `.dylib` | universal2（Apple Silicon 与 Intel） |

**ARM 动态库规范**：所有由 dytes 管理的 `arm` 平台动态库统一以 `.alib` 结尾
（例如 `info_lib.alib`），用于 `sys` 包发布、安装到 `libary/` 以及 FFI 加载。
为兼容早期按 `.so` 发布的包，`libary/` 查找顺序为 `.alib` → `.so`；
`update_sys` 在无平台目录的旧布局下会把 `.so` / `.alib` 归一化为 `.alib`。
Windows ARM 与 macOS Apple Silicon 不是 `arm` 平台，仍分别使用 `.dll` / `.dylib`。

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
