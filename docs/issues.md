# dytes 已知问题

> 详细记录已迁移到本地 `issues/` 目录（不随仓库提交）：
> - `issues/github/`：线上 GitHub issue 同步（47 个，含评论）
> - `issues/local/`：原 `docs/issues.md` 的 I-01..I-34 拆分记录
>
> 线上问题入口：https://github.com/dytescn/dytes/issues
>
> 本文件仅保留索引，供仓库内文档与代码注释引用。

## 本地记录索引

| 编号 | 标题 | GitHub |
| --- | --- | --- |
| I-01 | `dytes publish` 无法更新 packages.json（S3 只可写、不可读/列举） |  |
| I-02 | 内存内容上传返回 403 `ErrInvalidAccessKeyID` |  |
| I-03 | GitHub #2：Windows 安装脚本缺少重试与校验 | #2 |
| I-04 | GitHub #3：增加 CLI 自更新 | #3 |
| I-05 | Linux 产物 glibc 版本过高（旧发行版无法启动） |  |
| I-06 | `dytes test` 依赖只复制本地，未实现在线更新下载 |  |
| I-07 | `dytes test` 在 Windows 上因 verbatim 路径失败（os error 123） |  |
| I-08 | GitHub #23：`install --dir` 相对路径二次拼接；`dytes test` 依赖语义 | #23 |
| I-09 | GitHub #24：S3 匿名读取 403 / 缺少凭据导致 update / install / self-update 失效 | #24 |
| I-10 | GitHub #27：`dytes init` 生成的清单出现空 `exports` | #27 |
| I-11 | GitHub #28：`dytes test` 环境需要有可用的 S3 访问 | #28 |
| I-12 | GitHub #29 / #30：`dytes install` 不能执行 / 不能安装应用 | #29 |
| I-13 | `dytes install` 未把新增依赖写入应用根 `dytes.json` |  |
| I-14 | 发布后 `latest` 别名与未版本化清单仍返回旧版本（CDN 缓存） |  |
| I-15 | GitHub #25 / #26：更新窗口被全屏应用遮挡、初始位置越界 | #25 |
| I-16 | GitHub #32：`dytes update` 后应用 `dytes.json` 中的版本未更新 | #32 |
| I-17 | GitHub #33：`dytes publish` 对无导出的 `app` 包直接报缺少 exports | #33 |
| I-18 | 0.2.21–0.2.23 发布构建丢失内置 S3 凭据，self-update / update 失效 |  |
| I-19 | GitHub #34：安装器 / 更新器硬编码 `app/<name>/dytes.json`，`type: core` 的应用无法升级 | #34 |
| I-20 | GitHub #35：exFAT/FAT32 上 symlink 返回 EPERM，install / update 在创建命令入口时中断 | #35 |
| I-21 | GitHub #36：S3 下载错误被 anyhow 字符串化，重试判定失效，10 次重试实际只执行 1 次 | #36 |
| I-22 | GitHub #37：旧版 Windows 启动即报 `SystemParametersInfoForDpi` 入口点缺失 | #37 |
| I-23 | `dytes update` / `dytes install`：Web 包 exports 目标含子目录时必然失败 |  |
| I-24 | Linux ARM64（`arm` 平台）动态库未统一 `.alib`，安装与加载链路不识别该后缀 |  |
| I-25 | GitHub #44：`dytes test` 把 `init` 当作包内源文件，web 包自检必然失败 | #44 |
| I-26 | GitHub #38：便携盘（exFAT）在 Windows 上执行 `dytes update` 的多重问题 | #38 |
| I-27 | GitHub #39：Linux ARM64 安装后无法执行（install.sh 下载 x86_64 产物） | #39 |
| I-28 | GitHub #40：install.sh 增加 ARM64（aarch64）检测 | #40 |
| I-29 | GitHub #41：docs(action) GitHub Action 使用提醒与常见错误清单 | #41 |
| I-30 | GitHub #42：`dytes publish` 未设置 Content-Type，Web 包 CSS/字体以 `application/octet-stream` 返回 | #42 |
| I-31 | GitHub #43：无 `platform-exports` 的共用对象仍按平台写 checksums | #43 |
| I-32 | GitHub #45：sys 包 sidecar `ffmpeg` / `ffprobe` 安装后缺少执行位 | #45 |
| I-33 | GitHub #46：`videoplay_plugin` 0.1.8 因大小校验失败被静默跳过 | #46 |
| I-34 | GitHub #47：`docs/dytes.md` 的 `platform-exports` 示例与实际安装规则不一致 | #47 |
