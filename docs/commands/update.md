# `dytes update`

## 1. 职责

按当前目录的 `dytes.json` 检查并安装应用自身与全部依赖更新。
更新顺序固定为：应用 → `core` → `sys` → `web` → `design_plugins` →
`design_soft` → `model`。单个依赖失败不阻断其它依赖，最终返回非 0。

同时提供只检查、只执行 init 脚本、扫描线上未声明包、启动时更新与图形更新窗口。
图形窗口显示后置顶，并在 Windows 上按主显示器居中。

## 2. 用法

```bash
dytes update [OPTIONS]
```

| 参数 | 说明 | 当前状态 |
| --- | --- | --- |
| `--type <list>` | 只更新指定类型，逗号分隔：`core,sys,web,design_plugins,design_soft,model` | 已实现（`--check`） |
| `--check` | 只检查不下载；有更新返回 `4` | 已实现 |
| `--offline` / `--no-online` | 不访问网络 | 已实现 |
| `--discover` | 扫描线上索引，列出未声明包 | 已实现 |
| `--init` | 只重跑已安装 Web / sys 包的 `setup.json` | 已实现 |
| `--startup` | 启动时更新：遵守 `auto_update` 与 1 天节流 | 已实现 |
| `--dir <path>` | 工作目录 | 已实现 |
| `--gui` | 图形更新窗口 | 需要 `--features gui` |
| `--json` | JSON 输出 | 已实现（`--check`） |
| `--callback <PROGRAM>` | 更新成功后启动的回调程序；可执行文件参数原样传递 | 已实现（CLI / GUI） |
| `--callback-arg <ARG>` | 传给回调程序的参数，可重复 | 已实现（CLI / GUI） |
| `--all` | 兼容参数 | **尚未接线** |
| `--auto` / `--install` | 兼容参数 | **尚未接线** |
| `--force` | 兼容参数 | **尚未接线**；不会跳过 SHA-256 / 大小校验 |

### 回调执行

发起更新的程序（例如 Piksel）可以注册更新完成后的回调，重新启动自身新版本：

```bash
dytes update --callback /path/to/piksel.exe --callback-arg --restarted
```

- 仅在更新命令成功完成后执行（`--check` / `--discover` 不能与 `--callback` 同用）；
- 回调程序以更新目录为工作目录启动，参数通过 `--callback-arg` 逐个传递，不经 shell；
- 程序名带路径分隔符时按相对更新目录解析；裸命令名优先匹配更新目录中的同名文件，
  否则从 `PATH` 查找；
- CLI 模式下 dytes 启动回调后即返回，不等待回调退出；`--gui` 模式下更新成功后
  自动启动回调并关闭更新窗口（未提供回调时保留“重启应用”按钮，默认启动当前
  `dytes.json` 的 `name` 可执行文件）；
- 更新运行中的应用自身（如 `piksel.exe`）时先下载到同目录临时文件并校验，再通过
  rename 替换（Windows 上目标正在运行也可替换），随后回调启动新版本。

`--startup` 使用独立线程（32 MiB 栈）并设置 8 秒总超时，超时后本次跳过并返回成功，
避免阻塞宿主启动。

## 3. 执行流程

1. `--gui`：进入图形更新窗口；未启用 feature 返回 `2`。
2. 处理 `--dir`，切换工作目录。
3. `--startup`：读取更新节流状态；不允许时直接成功返回；启用快速失败模式。
4. 创建异步运行时，按参数分派：
   - `--discover`：扫描线上设计包目录；
   - `--init`：只执行已安装包的 init / setup；
   - `--check`：生成更新报告，有更新返回 `4`；
   - 默认：执行完整更新。
5. 完整更新：
   - 先更新应用自身；
   - 展开依赖计划并排序；
   - 逐项更新，记录失败但继续；
   - 导出文件下载：清单条目带 `sha256` 时先探测 `large/<sha256>/info`，
     存在则下载分片并在本地合并、校验完整 SHA-256；否则按普通文件下载；
   - 执行 init 脚本（sys 的 setup 先于 web init，`init` 包最优先）；
   - 结束后写 `dytes.lock`；
   - 有任何失败则整体返回非 0。

## 4. `--check --json` 输出

```json
{
  "check": true,
  "types": ["design_plugins"],
  "count": 1,
  "updates": [
    {
      "type": "design_plugins",
      "name": "cdr_check_txt",
      "local_version": "1.0.0",
      "remote_version": "1.1.0",
      "needs_update": true
    }
  ]
}
```

## 5. 文件与状态

| 文件 | 作用 |
| --- | --- |
| `dytes.json` | 应用清单与依赖声明 |
| `dytes.lock` | 实际安装版本、uuid、loader 映射 |
| `.dytes/` | 本地测试与演练目录 |
| 用户状态文件 | `--startup` 的最近检查时间与 `auto_update` 开关 |

## 6. 退出码

| 退出码 | 场景 |
| --- | --- |
| `0` | 全部成功 / 全部最新 / 启动更新被节流或超时 |
| `1` | 下载、校验、安装、网络失败 |
| `2` | 参数错误（未知类型等） |
| `3` | 清单或配置错误 |
| `4` | `--check` 发现可用更新 |

## 7. 测试点

- `--check` 无更新返回 `0`，有更新返回 `4`；
- `--check --json` 字段与计数；
- `--offline` 不发起网络请求；
- `--init` 只执行 setup，不下载；
- 单个依赖失败不阻断后续项；
- `--startup` 节流与超时；
- 失败项不写入锁文件，成功的依赖照常记录；整体返回非 0；
- 下载后大小 / SHA-256 校验失败时报出依赖名与期望 / 实际大小，且不写入锁文件。

对应测试文件：`tests/cli_update.rs`、`tests/cli_global.rs`。

## 8. 后续规划

1. 接线 `--all` / `--auto` / `--force`，或在帮助中移除避免误导；
2. `--type` 在完整更新链路生效，而不只影响 `--check`；
3. `--json` 覆盖完整更新过程（事件流而非最终结果）；
4. 依赖计划支持并行下载，写锁保持串行；
5. 失败项输出可重试命令；
6. 明确处理网络超时、重试与断点续传。
