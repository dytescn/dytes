# Feature：大文件分片上传与内容寻址去重（详细分析）

**状态**：方案已确认，待实现（2026-12-03）
**需求基线**：[../requirements/large-file-chunks.md](../requirements/large-file-chunks.md)
**关联**：[../dytes.md](../dytes.md)（包模型）、[../commands/publish.md](../commands/publish.md)（发布）、[../commands/update.md](../commands/update.md)（更新）、[../issues.md](../issues.md)（S3 读写与索引问题）

> 本文是详细技术分析，不包含实现代码。所有函数名、类型名、伪代码均为设计建议，
> 不代表仓库中已经存在。

## 1. 结论摘要

| 项目 | 结论 |
| --- | --- |
| 核心方案 | 大文件按完整 SHA-256 内容寻址，拆成固定 1 MiB 分片；分片路径只由内容决定 |
| 触发条件 | `size > 30 MiB` 且不是可执行 / 库文件；无扩展名视为可执行 |
| 远程布局 | `large/<sha256>/<分片序号>` + `large/<sha256>/manifest.json` |
| 清单字段 | `dytes.json` 新增 `large-files`，键为 `<platform>/<导出文件名>` |
| 去重 | 远端 `manifest.json` 与本地记录一致时跳过分片上传；清单继续保留条目 |
| 下载 | 命中 `large-files` 时下载分片、断点续传、拼接，校验总大小与完整 SHA-256 |
| 影响范围 | 发布端、下载端、清单模型、`--dry-run` 输出、测试与文档 |
| 主要代价 | 首次发布 / 下载的请求数显著增加；重复发布显著变快 |
| 主要风险 | 旧客户端无法下载分片包；`manifest.json` 是弱完成标记 |

## 2. 现状走读

### 2.1 发布链路

当前 `dytes publish` 的主路径：

```text
main.rs
  -> publish::cli::run
     -> DytesConfig::read_with
     -> platform::select_exports
     -> 生成计划（digest_file）
     -> publish::dytes::publish_with_options
        -> 普通文件 upload_file
        -> dytes.json（checksums）
        -> 版本化 / 平台清单
        -> <type>/packages.json
```

关键事实：

| 位置 | 现状 | 对大文件的影响 |
| --- | --- | --- |
| `publish/cli.rs::run` | 计划阶段对每个导出文件调用 `digest_file` | 大文件只算抽样摘要，不能作为唯一性依据 |
| `publish/dytes.rs::publish_with_options` | 每个导出文件整文件上传到 `<prefix>/<name>/<version>/[<platform>/]<file>` | 同一文件在新版本 / 新包中重复上传 |
| `publish/loader.rs::upload_file` | 大于 100 MiB 时走 S3 multipart，part 16 MiB | multipart 是单对象内部机制，无法跨包复用 |
| `publish/dytes.rs` 大文件跳过逻辑 | 仅当对象已存在于**当前版本路径**时跳过 | 换版本 / 换包仍然重传 |
| `utils/checksum.rs::digest_file` | ≤8 MiB 全量；>8 MiB 首尾各 4 MiB 抽样 | 抽样摘要不能证明整文件一致 |
| `publish/dytes.rs` 清单 | 写 `checksums`，按 `{platform}/{file}` 合并 | 没有分片描述字段 |

### 2.2 下载链路

当前 `dytes update` / `install` 的下载入口分散在各 `update_*.rs`：

```text
update_app / update_os / update_sys / update_webs / update_design / update_model
  -> update::loader::download_file
     -> is_s3_path ? download_from_s3 : download_from_http
        -> S3: HEAD + 32 MiB Range GET + .part 断点续传
  -> utils::checksum::verify_download
```

关键事实：

| 位置 | 现状 | 对分片的影响 |
| --- | --- | --- |
| `update/loader.rs::is_s3_path` | 识别 `core/`、`app/`、`system/`、`webs/`、`design_plugins/`、`design_soft/`、`models/` | 不识别 `large/`，需要新增 |
| `update/loader.rs::download_from_s3` | 单对象 Range GET，`.part` 续传 | 分片是多个独立对象，需要新的下载路径 |
| `utils/checksum.rs::verify_download` | 按平台前缀查找 `checksums` | 分片文件不应再走抽样校验 |
| `update_sys.rs` | 下载后可能重命名（`match_lib_filename`） | 重组完成后继续原有重命名逻辑 |
| `update_app.rs` | HTML 文件下载到 `web/` | 分片重组的目标目录需要沿用该规则 |
| `update_webs.rs` | init 脚本单独下载 | init 脚本不在 `large-files` 中，仍普通下载 |
| `update_os.rs` | 下载后设置执行位 | 分片排除可执行文件，但仍需保持原逻辑 |

### 2.3 现状差距

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 大文件去重 | 仅当前版本路径的对象存在时跳过 | 按内容 sha 跨包 / 跨版本去重 |
| 上传断点续传 | 没有发布级续传 | 分片天然可续；未完成集合不写 manifest |
| 下载断点续传 | 单对象 32 MiB Range + `.part` | 按 1 MiB 分片边界续传 |
| 完整性校验 | 大文件抽样首尾 4 MiB | 完整 SHA-256 + 分片长度 |
| 跨包复用 | 不支持 | 同一 sha 只存一份 |
| 旧客户端兼容 | — | 需要先升级客户端 |

## 3. 设计原则与约束

1. **内容寻址**：路径由内容（sha）决定，而不是包名、版本、文件名或上传时间。
2. **对象不可变**：同一路径的分片内容不应改变；变更内容会产生新的 sha 目录。
3. **清单是唯一事实来源**：客户端只根据 `dytes.json` 的 `large-files` 决定是否分片下载。
4. **描述最后写**：全部分片成功后才写 `manifest.json`，用它表示集合完整。
5. **下载端完整校验**：不依赖抽样摘要，必须校验总大小与完整 SHA-256。
6. **旧包零影响**：没有 `large-files` 的包保持现有行为。
7. **分片大小固定**：本期 1 MiB，修改属于不兼容变更。
8. **顺序 I/O**：本期按顺序上传 / 下载，优先正确性与可恢复性。

## 4. 关键决策分析

### 4.1 为什么用完整 SHA-256，而不是现有抽样摘要

现有 `digest_file` 对大于 8 MiB 的文件只取首尾各 4 MiB：

```text
sha256(size + head_4MiB + tail_4MiB)
```

它适合“下载后快速发现明显损坏”，但不能作为内容唯一性依据：

- 两个不同文件可能首尾相同、中间不同；
- 不能证明分片重组后的完整文件一致；
- 不能用抽样值作为远程路径，否则不同内容可能落到同一路径。

因此分片文件必须使用完整 SHA-256。成本：

- 发布时读一遍文件计算 sha（顺序读，1 GiB 约数秒）；
- 下载后再读一遍重组文件计算 sha（同样顺序读）；
- 相对网络传输，这个 CPU / 磁盘成本可接受。

实现上应流式读取，缓冲区 1 MiB 左右，避免把大文件读入内存。

### 4.2 为什么是 1 MiB 分片

1 MiB 是已确认的决策，分析其影响：

| 维度 | 1 MiB 分片的影响 |
| --- | --- |
| 断点续传粒度 | 最多重传 1 MiB，恢复成本低 |
| 对象数量 | 1 GiB 文件产生 1024 个分片对象 |
| 请求数 | 首次上传 / 下载各约 1024 次请求，RTT 成本高 |
| 去重粒度 | 按整文件 sha，不按分片去重；1 MiB 不带来额外跨文件去重 |
| 运维 | 对象数增加，生命周期 / 列举成本上升 |

结论：1 MiB 更偏向“可恢复性”而非“首次传输速度”。如果后续发现首次发布 / 下载
过慢，优先做并发，而不是直接改分片大小（改大小不兼容）。

### 4.3 为什么路径不含文件名、版本、平台

```text
large/<sha256>/<chunk-index>
```

优点：

- 同一内容跨包、跨版本、跨平台只存一份；
- 路径可由 sha 与序号推导，清单不需要存每片 URL；
- 分片对象不可变，缓存友好。

代价：

- 无法从路径看出原文件名，排查需要结合清单；
- 删除 / GC 需要引用分析；
- 内容相同但分片大小不同的历史数据不能共存于同一路径（见 §9.3）。

### 4.4 为什么增加 `manifest.json`

用户提出的布局是 `large/<sha>/<chunk-id>/文件`，确认后的布局是
`large/<sha>/<chunk-id>`。为了让发布端能判断“分片集合是否完整”，需要一个小对象
作为完成标记：

```text
large/<sha256>/manifest.json
```

它同时承担：

1. **完成标记**：只有全部分片上传成功后才写；
2. **描述**：记录 `size`、`chunk-size`、`chunks`，客户端可校验清单；
3. **跨包去重依据**：读取一次即可判断是否需要重传。

不把完成标记做成空文件，是因为描述本身也需要一个权威副本；但要注意它是
**弱标记**：对象被外部删除时，发布端仍会认为完整，下载端才会发现。

### 4.5 为什么排除可执行文件和库文件

| 原因 | 说明 |
| --- | --- |
| 现有发布链路依赖普通路径 | 平台后缀校验、执行位、命令别名、self-update 都按普通产物处理 |
| 可执行产物频繁变化 | 每次构建内容都可能变，内容去重收益低 |
| 库文件需要平台替换 | `sys` 包会按平台匹配 `.dll` / `.so` / `.alib` / `.dylib` 并重命名 |
| 安全与可预期 | 可执行文件保持单一对象，便于校验与回滚 |
| 无扩展名无法可靠区分 | 按可执行文件处理更安全 |

默认黑名单见[需求文档](../requirements/large-file-chunks.md) §5.2。已知取舍：`.bin` 模型权重也不会分片，因为 `bin`
被明确排除。

### 4.6 为什么发布端与下载端必须一起实现

如果只改发布端：

- 新包的大文件不再存在于普通路径；
- 旧客户端按 `<prefix>/<name>/<version>/...` 下载会 404；
- 包在线上不可安装。

因此本需求把“发布端 + 下载端”视为一个不可拆分的交付单元。发布顺序上仍然建议
**先发客户端，再发分片包**，避免旧客户端遇到新包。

### 4.7 为什么不用 S3 multipart 替代

S3 multipart 是“单个对象”的内部上传机制：

- 它会把多个 part 合并成一个对象，part 不是独立可寻址对象；
- 无法跨包 / 跨版本复用 part；
- 无法按内容寻址；
- 上传完成后仍是一个整文件对象。

本需求需要的是“独立、可复用、可单独下载”的分片对象，因此使用多个 `PutObject`，
而不是 multipart。

### 4.8 为什么不在清单里存每片 URL

- 路径可由 `sha256 + index` 推导，存 URL 会让清单膨胀；
- URL 中的 endpoint / bucket 变化会导致旧清单失效；
- 只存描述可以让客户端按当前配置拼接路径。

## 5. 数据模型

### 5.1 Rust 类型（设计建议）

```rust
// src/utils/large_file.rs（规划）

pub const LARGE_FILE_THRESHOLD: u64 = 30 * 1024 * 1024;
pub const CHUNK_SIZE: u64 = 1024 * 1024;
pub const LARGE_ROOT: &str = "large";
pub const DESCRIPTOR_NAME: &str = "manifest.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LargeFile {
    pub sha256: String,
    pub size: u64,
    #[serde(rename = "chunk-size")]
    pub chunk_size: u64,
    pub chunks: u64,
}
```

`DytesConfig` 新增：

```rust
#[serde(default, rename = "large-files")]
pub large_files: HashMap<String, LargeFile>,
```

### 5.2 JSON 示例

```json
{
  "large-files": {
    "windows/scene.dat": {
      "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
      "size": 32505857,
      "chunk-size": 1048576,
      "chunks": 31
    }
  }
}
```

`manifest.json` 使用同一结构，避免两套解析逻辑。

### 5.3 路径函数

```rust
pub fn chunk_key(sha256: &str, index: u64) -> String {
    format!("{}/{}/{}", LARGE_ROOT, sha256, index)
}

pub fn descriptor_key(sha256: &str) -> String {
    format!("{}/{}/{}", LARGE_ROOT, sha256, DESCRIPTOR_NAME)
}
```

约束：

- `sha256` 必须是 64 位小写十六进制；
- `index` 必须是 `0..chunks-1` 的整数；
- 不把原文件名拼进路径。

### 5.4 记录校验

下载端从远端清单读取 `LargeFile`，必须在使用前校验：

```text
validate_record(record):
  sha256 匹配 ^[0-9a-f]{64}$
  chunk_size == CHUNK_SIZE
  size > LARGE_FILE_THRESHOLD
  chunks == ceil(size / chunk_size)
  chunks > 0
  chunks <= 合理上限（例如 10_000_000）
```

最后一条是防御性限制：即使清单被篡改，也不能让客户端循环几十亿次。
`chunks == ceil(size / chunk_size)` 保证描述自洽，避免“声明 10 片但只有 1 片”的
歧义。

### 5.5 平台查找

与 `checksums` 一致：

```text
lookup(key, map):
  先查 "<current-platform>/<key>"
  再查 "<key>"（旧清单兼容）
```

注意：分片路径本身与平台无关；平台前缀只用于清单键，避免同名产物互相覆盖。

## 6. 发布端详细设计

### 6.1 计划阶段

`publish --dry-run` 的计划对象建议增加：

```json
{
  "source": "./dist/scene.dat",
  "remote": "models/scene_pack/1.2.0/windows/scene.dat",
  "exists": true,
  "checksum": null,
  "large": {
    "sha256": "...",
    "size": 32505857,
    "chunk-size": 1048576,
    "chunks": 31
  }
}
```

普通文件：

```json
{
  "checksum": { "sha256": "...", "size": 1234, "sampled": false },
  "large": null
}
```

规则：

- 命中分片的文件不再计算抽样 `checksum`，避免重复读文件；
- `--dry-run` 仍需计算完整 sha（用于展示分片计划），但不联网；
- 缺失文件时 `--dry-run` 返回 `3`，与现有一致。

### 6.2 分流判定

```text
for each export (source, dest):
  if !exists(source): 标记缺失
  size = metadata(source).len()
  if should_chunk(dest, size):
      record = build_record(source)   // 完整 sha + size + chunks
      走分片上传
  else:
      checksum = digest_file(source) // 现有抽样逻辑
      走普通上传
```

`should_chunk` 只看**导出目标文件名**的扩展名，不看源路径。这样：

- 源文件叫 `scene.tmp`、导出为 `scene.dat` → 按 `scene.dat` 判断；
- 源文件扩展名与目标扩展名不一致时，以最终发布名为准。

### 6.3 去重状态机

```text
              +----------------+
              |   本地文件     |
              +-------+--------+
                      |
                      v
              +----------------+
              | 计算完整 sha   |
              +-------+--------+
                      |
                      v
              +----------------+
              | 读取远端       |
              | manifest.json  |
              +-------+--------+
                 /           \
          存在且一致        不存在 / 不一致 / 读取失败
             /                 \
            v                   v
     +-------------+      +----------------+
     | 跳过分片上传 |      | 上传 0..n-1 片 |
     +------+------+      +-------+--------+
            |                     |
            |                     v
            |             +----------------+
            |             | 写 manifest    |
            |             +-------+--------+
            \                     /
             \                   /
              v                 v
           +------------------------+
           | 写入 large-files 条目   |
           +------------------------+
```

要点：

- 读取远端 `manifest.json` 失败（网络 / 403）按“未完成”处理，继续上传；
- `--force` 跳过“存在且一致”分支，强制重传；
- 即使跳过分片上传，也要在当前清单里写入 `large-files` 条目，保证“继续保持”。

### 6.4 分片上传算法（伪代码）

```text
upload_large_file(local_path, record, bucket, force):
  if !force && remote_descriptor_matches(bucket, record):
      log("分片已存在且内容一致，跳过重复上传")
      return

  file = open(local_path)
  for index in 0..record.chunks:
      expected = chunk_len(record, index)
      bytes = read_exact(file, expected)
      key = chunk_key(record.sha256, index)
      retry_put_object(key, bytes)   // 失败则整体发布失败
      progress(index + 1, record.chunks)

  descriptor = json(record)
  put_object(descriptor_key(record.sha256), descriptor)
```

实现注意：

- 现有又拍云对“内存 body”的签名存在兼容问题（`upload_to_s3` 先写临时文件再上传），
  分片上传应复用同一策略，或验证直接流式 body 的签名行为；
- 逐片写临时文件会产生额外 I/O；本期接受，后续可优化为复用临时文件或并发；
- 每片上传成功后不要立即写 manifest；全部成功后再写；
- 进度日志按 100 片或 5% 打印，避免刷屏。

### 6.5 上传顺序与原子性

```text
1. 普通产物
2. 大文件分片（每文件：分片 0..n-1）
3. 大文件 manifest.json
4. dytes.json（含 checksums + large-files）
5. 版本化 / 平台 dytes.json
6. <type>/packages.json
```

- `packages.json` 必须是最后一步；
- 分片或 manifest 失败时中止，不更新 `packages.json`；
- 线上继续指向旧版本，旧版本的普通对象或分片仍然可用；
- 第 3 步与第 4 步之间中断：分片完整但清单未更新，线上仍指向旧版本；重跑发布会
  命中去重并快速完成。

### 6.6 清单写入

平台清单：

```text
platform_manifest = 当前 dytes.json
platform_manifest.checksums = 当前平台普通文件的抽样摘要
platform_manifest["large-files"] = 当前平台分片记录
```

未版本化 / 版本化清单：

```text
merged_manifest = 当前 dytes.json
merged_manifest.checksums = 当前平台 + 其它平台已有 checksums
merged_manifest["large-files"] = 当前平台 + 其它平台已有分片记录
```

### 6.7 多平台合并与互斥清理（重点）

现有 `checksums` 合并逻辑是“当前结果优先，旧清单补缺”。新增 `large-files` 后，
如果直接照搬，会出现两个问题：

#### 问题 A：同一目标同时存在 `checksums` 与 `large-files`

场景：某文件上一版是普通文件（写入 `checksums`），这一版超过阈值改为分片
（写入 `large-files`）。合并时旧 `checksums` 条目可能被补回来，导致同一键同时
存在于两个表。

处理规则：

1. 当前平台本次发布结果为准；
2. 合并后对同一键执行互斥清理：
   - 若当前平台本次结果中有 `large-files` 条目，删除合并结果中的同键 `checksums`；
   - 若当前平台本次结果中有 `checksums` 条目，删除合并结果中的同键 `large-files`；
3. 无法判断归属的旧键（无平台前缀），优先保留本次结果，删除冲突项。

#### 问题 B：已删除的文件被旧清单“补回”

现有合并只做“补缺”，不删除当前平台已经不存在的键。如果某文件从包中移除，
旧清单中的条目可能被补回，形成幽灵条目。

建议规则：

- 合并时只补充**其它平台**的键：`key.starts_with("{platform}/")` 的旧条目跳过；
- 无平台前缀的旧键只在本次结果没有同名键时保留；
- 当前平台的键完全以本次发布结果为准。

这个规则同时适用于 `checksums` 与 `large-files`。如果不想扩大本期范围，至少要对
`large-files` 执行；但建议统一，避免两个表行为不一致。

#### 合并伪代码

```text
merge(current_platform, current_checksums, current_large_files,
      old_manifests):
  merged_checksums = current_checksums.clone()
  merged_large = current_large_files.clone()

  for old in old_manifests:
      for (key, value) in old.checksums:
          if is_current_platform_key(key): continue
          if merged_checksums.contains(key): continue
          merged_checksums.insert(key, value)

      for (key, value) in old["large-files"]:
          if is_current_platform_key(key): continue
          if merged_large.contains(key): continue
          merged_large.insert(key, value)

  // 互斥清理：当前平台本次结果优先
  for key in current_large_files.keys():
      merged_checksums.remove(key)
  for key in current_checksums.keys():
      merged_large.remove(key)

  return merged_checksums, merged_large
```

### 6.8 失败处理

| 阶段 | 失败 | 行为 |
| --- | --- | --- |
| 计算 sha | 读文件失败 | 发布失败，索引不变 |
| 读取远端 manifest | 网络 / 403 | 按未完成处理，继续上传（打印警告） |
| 分片上传 | PUT 失败 | 重试后仍失败 → 发布失败，不写 manifest，索引不变 |
| manifest 上传 | PUT 失败 | 发布失败，索引不变；分片保留，下次重传 |
| dytes.json 上传 | PUT 失败 | 发布失败，索引不变 |
| packages.json | PUT 失败 | 发布失败；已上传对象保留，重跑会去重 |

### 6.9 发布时序

```text
发布者                S3                        索引
  |                    |                          |
  |-- 读旧清单 ------->|                          |
  |<-- 旧清单 ---------|                          |
  |-- PUT 普通产物 --->|                          |
  |-- GET manifest --->|                          |
  |<-- 404 / 描述 -----|                          |
  |-- PUT 分片 0..n -->|                          |
  |-- PUT manifest --->|                          |
  |-- PUT dytes.json ->|                          |
  |-- PUT 版本化清单 ->|                          |
  |-- PUT packages.json ------------------------->|
  |                    |                          |
```

## 7. 下载端详细设计

### 7.1 统一入口

建议在 `update/loader.rs` 增加：

```rust
pub async fn download_export(
    dest_filename: &str,
    remote_filename: &str,
    s3_path: &str,
    output_dir: &str,
    large_files: &HashMap<String, LargeFile>,
) -> Result<bool>
```

返回值：

- `Ok(true)`：命中分片并完成重组；
- `Ok(false)`：按普通文件下载成功；
- `Err(_)`：下载失败。

调用方只在 `Ok(false)` 时执行 `verify_download`；`Ok(true)` 的校验已在分片重组内部
完成。

### 7.2 分片重组算法

```text
download_large_file(record, output_dir, filename):
  validate_record(record)
  dest = output_dir / filename
  part = dest.with_extension("part")
  ensure_parent_dir(dest)

  offset = resume_offset(part.len(), record)
  if offset == 0: truncate/remove part
  file = offset > 0 ? open_append(part) : create(part)

  start = offset / record.chunk_size
  for index in start..record.chunks:
      key = chunk_key(record.sha256, index)
      expected = chunk_len(record, index)
      bytes = retry_get_object(key)   // 校验长度
      file.write_all(bytes)

  flush + sync + close
  if part.len() != record.size: fail + remove(part)
  if sha256(part) != record.sha256: fail + remove(part)
  rename(part, dest)
```

### 7.3 断点续传状态机

```text
        +-------------------+
        | 检查 .part 是否存在 |
        +---------+---------+
                  |
        +---------v---------+
        | 长度 <= size ?     |--- 否 --> 删除 .part，从头开始
        +---------+---------+
                  | 是
        +---------v---------+
        | 长度 % 1 MiB == 0 ?|--- 否 --> 删除 .part，从头开始
        +---------+---------+
                  | 是
        +---------v---------+
        | 从 offset/1MiB    |
        | 对应的分片继续     |
        +-------------------+
```

为什么要对齐分片边界：

- 如果上次写入到半片，append 会导致这一片重复或缺失；
- 只有整数倍边界才能确定“前 N 片已完整”；
- 校验失败时删除 `.part`，避免反复拼接坏数据。

边界情况：

- `offset == size`：跳过下载，直接校验并重命名；
- `offset > size`：删除，从头开始；
- `offset` 不是 `chunk-size` 整数倍：删除，从头开始；
- `record.chunks == 0`：非法记录，直接失败。

### 7.4 校验

分片重组完成后：

1. 总大小必须等于 `record.size`；
2. 完整 SHA-256 必须等于 `record.sha256`；
3. 任一项失败：删除 `.part`，返回错误，不覆盖目标文件；
4. 成功后原子重命名。

分片级校验：

- 每片实际长度必须等于 `chunk_len(record, index)`；
- 长度不符按内容错误处理，不重试（重试也可能拿到同样错误）；
- 网络错误按可重试错误分类重试。

### 7.5 各包类型适配

| 包类型 | 下载函数 | 目标目录 | 文件名处理 | 接入点 |
| --- | --- | --- | --- | --- |
| `app` | `update_app.rs` | 安装根目录 / `web/`（HTML） | `get_filename_from_path` | 替换 `download_file` |
| `core` | `update_os.rs` | 安装根目录 | `dest_filename` | 替换 `download_file` |
| `sys` | `update_sys.rs` | `libary/` | `match_lib_filename` 后重命名 | 替换 `download_file`，重组后再重命名 |
| `web` | `update_webs.rs` | `web/<name>/` | `dest_filename` | 替换导出文件下载；init 脚本保持普通下载 |
| `design_plugins` / `design_soft` | `update_design.rs` | `plugins/` / `apps/` | `dest_filename` | 替换 `download_file` |
| `model` | `update_model.rs` | `models/<name>/` | `dest_filename` | 替换 `download_file` |

补充：

- `install` 复用 update 引擎，自动获得分片下载能力；
- `dytes test` 的依赖下载也走 update 引擎，自动支持；
- `self-update` 下载的是可执行文件，按排除规则不会分片，保持现状。

### 7.6 失败处理

| 阶段 | 失败 | 行为 |
| --- | --- | --- |
| 清单解析 | `large-files` 非法 | 当前包更新失败；不会回退普通路径（避免误判） |
| 记录校验 | sha / size / chunks 不自洽 | 当前包更新失败，不发起下载 |
| 分片 GET | 404 / 403 | 重试后失败；保留 `.part`（网络类）或删除（内容类） |
| 分片长度 | 与期望不符 | 失败；删除 `.part` |
| 总大小 / SHA | 不匹配 | 失败；删除 `.part` |
| 重命名 | 失败 | 失败；`.part` 保留，目标文件不被覆盖 |

锁文件：

- 当前包失败 → 不写 `dytes.lock`；
- 单个依赖失败不阻断其它依赖（沿用现有 `update` 行为）。

## 8. 完整性与一致性分析

### 8.1 `manifest.json` 是弱完成标记

发布端只检查 `manifest.json` 是否存在且内容一致，不逐片 HEAD。若对象被外部删除：

- 发布端认为完整，跳过上传；
- 下载端在 GET 时发现 404，更新失败。

缓解：

- 下载端逐片长度 + 总 SHA 校验，能发现缺失 / 损坏；
- 发布端可抽样 HEAD 首尾分片（成本低，但不能覆盖中间）；
- 后续可在 manifest 中记录每片 sha，或增加 `complete` 标记并定期校验。

本期接受该风险，因为分片对象应被视为不可变，外部删除属于运维事故。

### 8.2 发布期间文件被修改（TOCTOU）

发布端先计算 sha，再读取分片。如果文件在两者之间被修改：

- 分片内容可能与 manifest 的 sha 不一致；
- 客户端重组后会校验失败；
- 发布端仍可能把不一致的条目写入清单。

缓解建议：

- 读取分片时校验实际读取长度；短读直接失败；
- 记录文件大小与 mtime，上传前再对比一次；
- 上传完成后可选重新计算 sha（成本高，本期不做）；
- 文档要求发布期间不要修改产物。

### 8.3 并发发布

两个发布者同时发布同一内容：

- 分片路径相同，内容相同，重复 PUT 是幂等的；
- `manifest.json` 内容相同，覆盖无害；
- `dytes.json` / `packages.json` 仍存在现有竞态（最后写入者胜），本需求不改变。

### 8.4 内容不可变

同一 sha 目录下的分片不应被覆盖。`--force` 允许重传，但前提是内容相同
（sha 相同）。如果分片大小或算法改变，不能复用同一路径，见 §9.3。

## 9. 兼容性分析

### 9.1 兼容性矩阵

| 客户端 | 包清单 | 产物布局 | 结果 |
| --- | --- | --- | --- |
| 新客户端 | 旧包（无 `large-files`） | 普通对象 | 正常，走现有下载 |
| 新客户端 | 新包（有 `large-files`） | 分片 | 正常，分片重组 |
| 旧客户端 | 旧包 | 普通对象 | 正常 |
| 旧客户端 | 新包 | 分片 | **失败**：普通路径不存在 |
| 新客户端 | 混合平台清单 | 普通 + 分片 | 按平台键查找，正常 |

结论：必须先发布支持分片下载的客户端，再发布分片包。

### 9.2 旧清单

- 没有 `large-files`：完全按现有逻辑；
- 有 `large-files` 但键无平台前缀：客户端回退查找；
- 同一目标同时出现在 `checksums` 与 `large-files`：以 `large-files` 为准，并按
  §6.7 在发布端清理。

### 9.3 分片大小变更

路径 `large/<sha>/<index>` 不含 `chunk-size`。修改 `CHUNK_SIZE` 会导致：

- 同一 sha 的分片边界变化；
- 旧清单的 `chunk-size` 与新分片不一致；
- 覆盖写会破坏旧客户端 / 旧清单的可读性。

可选方案（本期不做）：

1. 路径加入版本：`large/v2/<sha>/<index>`；
2. 路径加入分片大小：`large/<sha>/<chunk-size>/<index>`；
3. 永久固定 1 MiB，通过兼容层支持新旧大小。

### 9.4 多平台

- `large-files` 键带平台前缀，避免同名产物互相覆盖；
- 分片按内容寻址，多平台相同内容只存一份；
- 合并规则与 `checksums` 一致，并按 §6.7 做当前平台优先清理。

### 9.5 回滚

- `packages.json` 只指向版本，回滚把索引指回旧版本；
- 旧版本清单中的 `large-files` 仍指向同一 sha 分片；
- 本期不清理 `large/`，回滚不需要额外操作；
- 如果客户端尚未支持分片，回滚发布端不能修复已经发布的分片包；必须升级客户端
  或重新以普通方式发布。

## 10. 性能分析

### 10.1 请求数模型

设文件大小为 `S`，分片大小 `C = 1 MiB`：

| 操作 | 请求数 |
| --- | --- |
| 发布去重检查 | 1 次 GET `manifest.json` |
| 首次上传 | `ceil(S/C)` 次 PUT + 1 次 PUT manifest |
| 重复发布（命中） | 1 次 GET manifest |
| 下载 | `ceil(S/C)` 次 GET |

现有实现对比：

| 操作 | 现有请求数 |
| --- | --- |
| 上传 ≤100 MiB | 1 次 PUT |
| 上传 >100 MiB | 1 次 create multipart + `ceil(S/16MiB)` 次 upload part + 1 次 complete |
| 下载 | `ceil(S/32MiB)` 次 Range GET |

### 10.2 1 GiB 示例

`S = 1 GiB`，`C = 1 MiB`：

| 指标 | 分片方案 | 现有方案 |
| --- | --- | --- |
| 上传对象数 | 1024 + 1 manifest | 1 个对象（multipart 内部 64 part） |
| 上传请求数 | 约 1026 | 约 66 |
| 下载请求数 | 1024 | 32 |
| 第二次发布上传请求 | 1（GET manifest） | 1（PUT 整文件） |
| 第二次发布流量 | 0 字节分片 | 1 GiB |

假设 RTT 50 ms、吞吐 50 MiB/s、顺序执行：

| 场景 | 估算 |
| --- | --- |
| 分片首次上传 | 1024 × 50 ms ≈ 51 s + 20 s 传输 ≈ 71 s |
| multipart 首次上传 | 64 × 50 ms ≈ 3.2 s + 20 s ≈ 23 s |
| 分片下载 | 1024 × 50 ms ≈ 51 s + 20 s ≈ 71 s |
| Range 下载 | 32 × 50 ms ≈ 1.6 s + 20 s ≈ 22 s |
| 重复发布（命中） | 1 次 GET，约几十毫秒 |

结论：

- **首次发布 / 下载变慢**，主要成本是请求 RTT；
- **重复发布显著变快**，这是本需求的主要收益；
- 1 MiB 分片对“首次传输”不友好，对“可恢复性”和“去重”友好。

### 10.3 对象数量

| 文件大小 | 分片对象数（约） |
| --- | --- |
| 31 MiB | 31 |
| 100 MiB | 100 |
| 1 GiB | 1024 |
| 10 GiB | 10240 |

对象数增加会影响：

- S3 列举 / 生命周期规则；
- 运维排查；
- 存储计费的最小对象粒度（若供应商按对象计费）。

### 10.4 优化方向

1. **并发上传 / 下载**：8 并发可把 RTT 成本摊薄约 8 倍；
2. **分片大小调整**：需兼容方案，不建议直接改；
3. **临时文件复用**：减少每片创建 / 删除临时文件的开销；
4. **本地缓存**：按 sha 缓存已下载分片，跨包复用；
5. **范围合并**：对连续分片使用 Range GET 合并请求（会削弱断点粒度）。

本期不实现以上优化，保持顺序、简单、可恢复。

## 11. 安全分析

### 11.1 威胁模型

| 威胁 | 影响 | 缓解 |
| --- | --- | --- |
| 恶意清单中的 `sha256` 含路径穿越 | 写到 `large/../...` | 严格校验 64 位十六进制 |
| 恶意 `chunks` 巨大 | 客户端长时间循环 / DoS | 校验 `chunks == ceil(size/chunk_size)` 并设上限 |
| 分片内容被替换 | 重组文件被污染 | 完整 SHA-256 校验 |
| 分片缺失 | 安装失败 | 明确错误，不覆盖目标文件 |
| 临时文件残留 | 磁盘占用 | 校验失败删除；网络失败保留供续传 |
| 日志泄露凭据 | 凭证泄露 | 沿用现有脱敏；分片日志只打印 key / 序号 |

### 11.2 路径与 sha 校验

发布端自己生成的 sha 是可信的；下载端读取的是远端清单，必须视为不可信输入：

```text
sha256: ^[0-9a-f]{64}$
index:  0 <= index < chunks
chunks: 1 <= chunks <= 上限
size:   > 0
chunk_size: == CHUNK_SIZE
```

分片路径只由校验后的 sha 与整数序号拼接，不拼接文件名。

### 11.3 记录一致性

`chunks` 必须等于 `ceil(size / chunk_size)`：

- 防止“声明 1 片但实际需要 100 片”导致下载不完整；
- 防止“声明 100 片但大小为 1 字节”导致无意义请求；
- 与 `chunk_len` 计算一致，最后一片可能小于 `chunk_size`。

### 11.4 凭据与日志

- S3 凭据只从配置 / 环境读取，沿用现有逻辑；
- 分片上传 / 下载日志不打印 access key / secret key；
- 错误信息可以包含对象 key（sha + 序号），不包含本地敏感路径以外的信息。

### 11.5 临时文件

- `.part` 与目标文件同目录，权限沿用系统默认；
- 校验失败删除，避免被后续进程误用；
- 网络中断保留，供续传；
- 目标文件只在最终校验通过后原子替换。

## 12. 错误矩阵

| 阶段 | 错误 | 行为 | 重试 | 索引 / 锁 |
| --- | --- | --- | --- | --- |
| 计划 | 本地文件不存在 | 发布失败 / `--dry-run` 返回 `3` | 否 | 不变 |
| 计划 | SHA 计算失败 | 发布失败 | 否 | 不变 |
| 发布 | 远端 manifest 读取失败 | 按未完成处理，继续上传 | 否 | — |
| 发布 | 分片 PUT 失败 | 重试后失败 → 发布失败 | 是 | 不更新索引 |
| 发布 | manifest PUT 失败 | 发布失败 | 是 | 不更新索引 |
| 发布 | `dytes.json` PUT 失败 | 发布失败 | 是 | 不更新索引 |
| 发布 | `packages.json` PUT 失败 | 发布失败 | 是 | 索引可能未更新 |
| 下载 | 清单 `large-files` 非法 | 当前包失败 | 否 | 不写锁文件 |
| 下载 | 分片 GET 404 | 当前包失败 | 是（有限） | 不写锁文件 |
| 下载 | 分片长度不符 | 当前包失败，删除 `.part` | 否 | 不写锁文件 |
| 下载 | 总大小不符 | 当前包失败，删除 `.part` | 否 | 不写锁文件 |
| 下载 | 总 SHA 不符 | 当前包失败，删除 `.part` | 否 | 不写锁文件 |
| 下载 | `.part` 写入失败 | 当前包失败 | 否 | 不写锁文件 |
| 下载 | 重命名失败 | 当前包失败，`.part` 保留 | 否 | 不写锁文件 |

## 13. 代码改动清单（规划）

> 只列设计建议，不代表已实现。代码规范见 [../../skills/code.md](../../skills/code.md)：
> `mod.rs` 只声明模块；新增测试放 `tests/`。

### 13.1 新增 `src/utils/large_file.rs`

| 项 | 说明 |
| --- | --- |
| 常量 | `LARGE_FILE_THRESHOLD`、`CHUNK_SIZE`、`LARGE_ROOT`、`DESCRIPTOR_NAME` |
| `LargeFile` | 序列化结构，`chunk-size` 字段名 |
| `is_excluded_export` | 扩展名黑名单 + 无扩展名 |
| `should_chunk` | 阈值 + 排除规则 |
| `sha256_file` | 流式完整摘要 |
| `build_record` | 生成 `LargeFile` |
| `chunk_key` / `descriptor_key` | 路径函数 |
| `chunk_len` | 第 N 片长度 |
| `lookup` | 平台前缀查找 |
| `validate_record` | 下载端记录校验 |
| `resume_offset` | 断点续传偏移（纯函数，便于测试） |

### 13.2 `src/utils/mod.rs`

注册 `pub mod large_file;`（只声明，不写逻辑）。

### 13.3 `src/utils/dytes.rs`

`DytesConfig` 增加 `large_files: HashMap<String, LargeFile>`，serde rename
`large-files`，默认空表。

### 13.4 `src/publish/cli.rs`

- 计划对象增加 `large` 字段；
- 打印分片信息；
- 命中分片时不再计算抽样 checksum。

### 13.5 `src/publish/dytes.rs`

| 函数 / 逻辑 | 改动 |
| --- | --- |
| `remote_large_complete` | 读取并比较远端 `manifest.json` |
| `upload_large_file` | 分片上传 + manifest 最后写 |
| 导出文件循环 | 按 `should_chunk` 分流 |
| 清单写入 | 写 `large-files` |
| 合并逻辑 | 合并 `large-files`，按 §6.7 清理互斥与幽灵条目 |
| 失败处理 | 分片失败计数、中止发布 |

### 13.6 `src/publish/loader.rs`

- 增加静默分片上传入口（重试但不逐片刷日志）；
- 复用现有临时文件 + `PutObject` 策略，处理又拍云内存 body 签名兼容问题。

### 13.7 `src/update/loader.rs`

| 函数 / 逻辑 | 改动 |
| --- | --- |
| `is_s3_path` | 增加 `large/` |
| `download_export` | 统一入口：分片或普通 |
| `download_large_file` | 分片下载 + 重组 + 校验 |
| `fetch_s3_chunk` | 单片 GET + 长度校验 + 重试 |
| `resume_offset` | 可放在 `utils/large_file.rs`，纯函数 |

### 13.8 各 `update_*.rs`

| 文件 | 改动 |
| --- | --- |
| `update_app.rs` | 导出文件下载替换为 `download_export`；命中分片时跳过 `verify_download` |
| `update_os.rs` | 同上；保留执行位逻辑 |
| `update_sys.rs` | 同上；重组完成后继续 `match_lib_filename` 重命名 |
| `update_webs.rs` | 导出文件替换；init 脚本保持普通下载 |
| `update_design.rs` | 导出文件替换 |
| `update_model.rs` | 导出文件替换 |

### 13.9 测试

| 文件 | 内容 |
| --- | --- |
| `tests/large_file.rs`（新增） | 判定、路径、记录、`chunk_len`、`resume_offset`、`lookup`、序列化 |
| `tests/cli_publish.rs` | dry-run 分片计划、排除规则 |
| `tests/cli_update.rs` | 分片下载 / 重组（需要可控 S3 或本地模拟） |

## 14. 测试矩阵

### 14.1 单元测试

| 用例 | 期望 |
| --- | --- |
| `should_chunk("a.dat", 30 MiB)` | false |
| `should_chunk("a.dat", 30 MiB + 1)` | true |
| `should_chunk("a.exe", 100 MiB)` | false |
| `should_chunk("a.dll", 100 MiB)` | false |
| `should_chunk("a.alib", 100 MiB)` | false |
| `should_chunk("dytes", 100 MiB)` | false |
| `should_chunk("a.mp4", 100 MiB)` | true |
| `chunk_key("abc", 0)` | `large/abc/0` |
| `descriptor_key("abc")` | `large/abc/manifest.json` |
| `chunk_len` 最后一片 | 正确计算 |
| `resume_offset` 对齐 / 未对齐 / 超界 | 正确返回 |
| `validate_record` 非法 sha / chunks | 拒绝 |
| `lookup` 平台前缀 / 旧键 | 优先级正确 |
| JSON 序列化 | 字段名 `chunk-size` |

### 14.2 离线集成测试

| 用例 | 期望 |
| --- | --- |
| `publish --dry-run --json` 大文件 | `large` 非空，`checksum` 为 null |
| 小文件 / exe / 无扩展名 | `large` 为 null |
| `check` 读取含 `large-files` 的清单 | 通过 |
| 路径穿越导出目标 | 仍被拒绝 |

### 14.3 模拟 S3 / live 测试

建议使用 MinIO 或真实 S3 的 `#[ignore]` 测试，覆盖：

1. 发布 31 MiB 普通文件 → 只生成分片与 manifest，不生成普通对象；
2. 重复发布 → 不再上传分片（可通过请求计数或日志断言）；
3. 修改 1 字节 → 生成新 sha 目录；
4. 下载 → 重组文件逐字节一致；
5. 断点续传 → 构造 `.part` 从分片边界继续；
6. 分片篡改 / 缺失 → 下载失败且不覆盖目标文件；
7. `--force` → 强制重传；
8. 多平台清单合并 → 互不覆盖。

### 14.4 手工验证

1. 准备 31 MiB `scene.dat` 与清单；
2. `dytes publish`，检查 `large/<sha>/0..30` 与 `manifest.json`；
3. 再次发布，确认跳过；
4. 干净目录 `dytes update`，比较重组文件 SHA-256；
5. 下载中断后重跑，确认续传；
6. 发布 `.exe` / `.dll`，确认仍走普通路径与 `checksums`。

### 14.5 回归测试

- 普通小文件发布 / 下载；
- `checksums` 合并与平台前缀；
- `--manifest-only`；
- `--dry-run` 不联网；
- 设计插件校验；
- 旧包（无 `large-files`）更新；
- `dytes test` 的依赖下载。

## 15. 实施计划

| 阶段 | 内容 | 预估 |
| --- | --- | --- |
| M0 | `large_file` 基础类型、纯函数、单元测试；不改变现有行为 | 0.5–1 天 |
| M1 | 发布端：分流、分片上传、去重、清单写入与合并 | 1–1.5 天 |
| M2 | 下载端：`download_export`、分片重组、断点续传、各 `update_*` 接入 | 1.5–2 天 |
| M3 | 集成测试、live 验证、文档、灰度与发布说明 | 1–1.5 天 |
| 合计 | — | 4–6 天（不含 S3 测试环境搭建） |

建议的提交拆分：

1. `feat(utils): 增加大文件分片描述与路径工具`
2. `feat(publish): 大文件按 SHA-256 分片上传并去重`
3. `feat(update): 按 large-files 下载并重组分片`
4. `test: 覆盖分片判定、去重与重组`
5. `docs: 补充大文件分片设计与发布说明`

## 16. 发布与迁移

1. **先发布客户端**：包含分片下载能力的版本；
2. **灰度发布端**：选一个非关键包，以新版本发布分片包；
3. **验证**：干净环境安装 / 更新、回滚旧版本、断点续传；
4. **扩大范围**：确认旧客户端覆盖率后全量；
5. **发布说明**：标注最低客户端版本、分片布局、已知取舍（`.bin` 不分片）；
6. **不清理分片**：本期保留所有 `large/` 对象，GC 单独立项。

如果发现严重问题：

- 回滚发布端代码 → 后续发布恢复普通路径；
- 已发布的分片包仍需新客户端下载；
- 必要时重新以旧布局发布同一版本（会覆盖 `packages.json`，需谨慎）。

## 17. 验收标准

在需求文档 A1–A10 基础上，补充：

| 编号 | 验收项 |
| --- | --- |
| B1 | `manifest.json` 在全部分片成功后写入；分片失败时不写 |
| B2 | 发布端合并清单时，同一目标不同时存在 `checksums` 与 `large-files` |
| B3 | 当前平台已删除的文件不会被旧清单补回（幽灵条目） |
| B4 | 下载端拒绝非法 sha / chunks / size 组合 |
| B5 | `.part` 续传只从分片边界开始；未对齐时从头下载 |
| B6 | 分片下载失败不覆盖已有目标文件 |
| B7 | `--force` 强制重传分片并更新 manifest |
| B8 | 旧包、普通小文件、可执行 / 库文件行为无回归 |
| B9 | 多平台 `large-files` 合并正确 |
| B10 | 首次发布 / 下载的性能基线记录在发布说明中 |

## 18. 风险与回滚

| 风险 | 影响 | 缓解 | 回滚 |
| --- | --- | --- | --- |
| 旧客户端无法下载分片包 | 安装失败 | 先发客户端；发布说明标注 | 升级客户端；或重新普通发布 |
| 首次发布 / 下载变慢 | 体验下降 | 并发优化；灰度观察 | 回滚发布端 |
| 对象数膨胀 | 运维成本 | 生命周期规则；后续 GC | 不删除分片，先观察 |
| `manifest.json` 弱标记 | 分片缺失时发布端跳过 | 下载端完整校验；后续逐片摘要 | 手动清理 manifest 后重发 |
| 分片大小变更 | 旧清单不兼容 | 固定 1 MiB；变更走版本化路径 | 保留旧路径读取 |
| 发布期间文件被修改 | 重组校验失败 | 长度校验；发布规范 | 重新发布 |

## 19. 开放问题

| 编号 | 问题 | 当前建议 |
| --- | --- | --- |
| Q1 | 是否加临时开关（如 `DYTES_LARGE_CHUNKS`） | 推荐灰度期加，默认关闭；稳定后移除或默认开启 |
| Q2 | 是否加 `min-client-version` | 后续扩展；本期用发布说明约束 |
| Q3 | `.part` 命名用 `with_extension("part")` 还是追加 `.part` | 沿用现有实现，避免行为变化；注意同名导出冲突 |
| Q4 | manifest 是否记录每片 sha | 后续扩展；本期只记录总 sha 与长度 |
| Q5 | `.bin` 模型权重是否例外 | 本期遵守已确认排除规则 |
| Q6 | 分片 GC 策略 | 单独立项，按引用计数或清单扫描 |
| Q7 | 并发度 | 本期顺序；后续按环境配置 |
| Q8 | 分片大小变更的兼容方案 | 版本化路径或路径加入 `chunk-size`，本期不做 |

## 20. 附录：相关代码位置

| 功能 | 文件 |
| --- | --- |
| 发布计划 / dry-run | `src/publish/cli.rs` |
| 发布上传 / 清单 | `src/publish/dytes.rs` |
| 上传实现（multipart / 临时文件） | `src/publish/loader.rs` |
| 下载 / 断点续传 / 重试 | `src/update/loader.rs` |
| 抽样校验 | `src/utils/checksum.rs` |
| 清单模型 | `src/utils/dytes.rs` |
| 平台与远程路径 | `src/utils/platform.rs` |
| S3 客户端 | `src/utils/s3.rs` |
| 各包下载入口 | `src/update/update_*.rs` |
| CLI 集成测试 | `tests/cli_*.rs` |
