# GitHub Action

本仓库在根目录提供 composite Action（`action.yml`），可在任意 workflow 中
通过 `uses: dytescn/dytes@vX.Y.Z` 调用 `dytes` 子命令。Action 会按自身 tag
下载对应 release 资产：

| runner | 资产 |
| --- | --- |
| Linux（x64） | `dytes-action.bin`（无 GUI） |
| Linux（ARM64） | `dytes-action-arm64.bin`（无 GUI，支持 Linux ARM64 runner） |
| Windows | `dytes-windows.exe` |
| macOS | `dytes-macos.bin` |

> 根目录 `action.yml` 是 GitHub 对 composite Action 的硬性要求，属于
> [skills/code.md](../skills/code.md) 3.3 的例外；其余发布与 CI 文件仍必须
> 放在 `.github/workflows/`。

## 1. 用法

```yaml
name: Publish package

on:
  push:
    tags: ["v*"]

jobs:
  publish:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - name: Check package
        uses: dytescn/dytes@v0.3.14
        with:
          command: check
          dir: .

      - name: Publish
        uses: dytescn/dytes@v0.3.14
        with:
          command: publish
          dir: .
```

输入：

| 输入 | 默认值 | 说明 |
| --- | --- | --- |
| `command` | `publish` | `check` / `publish` / `test` / `install` / `update` / `init` / `config` |
| `args` | 空 | 附加参数，如 `--dry-run`、`--force` |
| `dir` | `.` | 包目录（相对 `GITHUB_WORKSPACE`） |
| `version` | Action 的 ref | 显式指定 dytes 版本（`vX.Y.Z`）；使用 `@main` 等非版本 ref 时必须显式传入 |

## 2. 示例

只预览、不上传：

```yaml
      - name: Preview
        uses: dytescn/dytes@v0.3.14
        with:
          command: publish
          args: --dry-run
          dir: workspace_ui
```

**多平台发布**：一个 job 只跑一个平台。需要发布 Windows / macOS 产物时，
应在对应平台的打包流程中分别发布，不要用同一个 job 跨平台发布。

```yaml
      - name: Publish Linux
        uses: dytescn/dytes@v0.3.14
        with:
          command: publish
          args: --platform linux
```

包的 `dytes.json` 需为每个平台声明 `platform-exports`，产物会上传到
`<type>/<name>/<version>/<platform>/`。

## 2.1 常见错误对照

| 现象 / 报错 | 常见原因 | 处理 |
| --- | --- | --- |
| `无法推断版本` / `version is required` | 使用 `@main` 等非版本 ref，且未传 `version` | 固定 `@vX.Y.Z`，或显式传 `version: vX.Y.Z` |
| `exports 文件存在: ... false` | 发布前没有构建产物，`dir` 下缺少 `exports` 源文件 | 在 Action 前增加构建步骤；确认 `dir` 指向包根 |
| `当前平台导出` / `platform-exports 缺少 ...` | 清单未为当前 runner 平台声明 `platform-exports` | 按平台补清单，或每个平台单独 job |
| `导出文件没有 .bin/.exe 产物` | 导出的产物后缀与 runner 平台不匹配 | 检查 `platform-exports` 后缀：Linux `.bin`、ARM64 `.arm`、Windows `.exe`、macOS `.app` |
| `packages.json 更新失败` / `索引更新失败` | 凭证无写权限，或同版本重复发布 | 用 `--force` 重发，或先提升 `dytes.json.version` |
| `SHA-256 不匹配` / `checksum` 不一致 | 产物在打包后被修改（含 CRLF 转换） | 重新构建并确认 `.gitattributes` 未改写文本产物 |
| `dir` 下找不到 `dytes.json` | `dir` 相对 `GITHUB_WORKSPACE` 解析错误 | 使用相对仓库根的子目录，不要传绝对路径 |

通用建议：

- 发布前端到端跑一次 `command: check`，避免产物缺失到 publish 阶段才失败；
- `dytes.json.version` 决定远端目录，应与 git tag 保持一致；
- 一个 job 只发布一个平台，避免跨平台覆盖 `checksums` / 清单。

## 3. 凭证

发布产物在构建时已内置官方 S3 凭据（端点 `https://s3.api.upyun.com`、桶
`packages`），下载后可直接 `dytes publish`，发布官方仓库的其它库无需额外配置。

优先级：环境变量 > `dytes config` 用户配置 > 构建内置值。需要独立凭证时，
在 `uses` 步骤上设置环境变量：

```yaml
      - name: Publish
        uses: dytescn/dytes@v0.3.14
        with:
          command: publish
        env:
          DYTES_S3_ENDPOINT: ${{ secrets.UPYUN_ENDPOINT }}
          DYTES_S3_BUCKET: ${{ secrets.UPYUN_BUCKET }}
          DYTES_S3_ACCESS_KEY: ${{ secrets.UPYUN_API_KEY }}
          DYTES_S3_SECRET_KEY: ${{ secrets.UPYUN_API_SECRET }}
```

## 4. 直接下载（不使用 Action）

不能使用 composite Action 的环境（例如需要固定二进制的脚本）可以直接下载
发布资产：

```bash
mkdir -p "${RUNNER_TEMP}/dytes-bin"
curl -fsSL --retry 5 --retry-all-errors --retry-delay 2 \
  "https://github.com/dytescn/dytes/releases/download/vX.Y.Z/dytes-action.bin" \
  -o "${RUNNER_TEMP}/dytes-bin/dytes"
chmod +x "${RUNNER_TEMP}/dytes-bin/dytes"
export PATH="${RUNNER_TEMP}/dytes-bin:${PATH}"
dytes publish
```

`dytes-action.bin` 是无 GUI 的 Linux x64 构建，只支持 `ubuntu-latest`（或兼容的
x64 Linux runner）；ARM64 runner 使用 `dytes-action-arm64.bin`（无 GUI 构建）。`dytes-action.bin` 只上传到 GitHub
Release，不写入 S3 自更新清单。
