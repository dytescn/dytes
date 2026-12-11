use crate::utils::dytes::DytesConfig;
use crate::publish::loader::{
    download_from_s3, list_keys, object_exists, read_object_text, upload_bytes, upload_file,
};
use crate::utils::checksum::{digest_file, FileChecksum};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use uuid::Uuid;

/// 发布时超过该大小的文件改为内容寻址切片（30 MiB）。
const LARGE_FILE_THRESHOLD: u64 = 30 * 1024 * 1024;

/// 根据 type 获取对应的远程路径前缀
fn get_remote_prefix(pkg_type: &str, name: &str) -> String {
    match pkg_type {
        "app" => format!("app/{}", name),
        "core" => format!("core/{}", name),
        "sys" => format!("system/{}", name),
        "web" => format!("webs/{}", name),
        "design_plugins" => format!("design_plugins/{}", name),
        "plugins" | "plugin" => format!("design_plugins/{}", name),
        "design_soft" => format!("design_soft/{}", name),
        "model" => format!("models/{}", name),
        _ => format!("core/{}", name),
    }
}

/// 根据 type 获取 packages.json 的远程路径
fn get_packages_remote_path(pkg_type: &str) -> String {
    match pkg_type {
        "app" => "app/packages.json".to_string(),
        "core" => "core/packages.json".to_string(),
        "sys" => "system/packages.json".to_string(),
        "web" => "webs/packages.json".to_string(),
        "design_plugins" => "design_plugins/packages.json".to_string(),
        "plugins" | "plugin" => "design_plugins/packages.json".to_string(),
        "design_soft" => "design_soft/packages.json".to_string(),
        "model" => "models/packages.json".to_string(),
        _ => "core/packages.json".to_string(),
    }
}

/// 判断 S3 错误是否为对象不存在（首次发布时允许创建新的 packages.json）
fn is_not_found_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("nosuchkey")
        || lower.contains("not found")
        || lower.contains("notfound")
        || lower.contains("404")
        || lower.contains("no such key")
}

/// 读取索引失败后的处理计划。
#[derive(Debug, PartialEq, Eq)]
enum IndexPlan {
    /// 创建新的 packages.json。
    CreateNew,
    /// 中止发布，附带原因。
    Abort(String),
}

/// 读取 `packages.json` 失败时，决定是创建新索引还是中止。
///
/// - 对象确实不存在（NoSuchKey 等）→ 创建；
/// - 列举成功且索引存在 → 中止，避免覆盖；
/// - 列举失败：`force` 时创建（显式承担风险），否则中止并提示配置读取权限。
fn plan_after_read_error(
    force: bool,
    read_error: &str,
    listed: Result<Vec<String>, String>,
    packages_remote_path: &str,
    prefix: &str,
) -> IndexPlan {
    if is_not_found_error(read_error) {
        return IndexPlan::CreateNew;
    }

    match listed {
        Ok(keys) if keys.iter().any(|key| key == packages_remote_path) => {
            IndexPlan::Abort(format!(
                "读取远程 {} 失败（对象存在）: {}。为避免覆盖现有包索引，发布已中止。",
                packages_remote_path, read_error
            ))
        }
        Ok(_) => IndexPlan::CreateNew,
        Err(_list_err) if force => IndexPlan::CreateNew,
        Err(list_err) => IndexPlan::Abort(format!(
            "读取远程 {} 失败，且无法列出 {}: {}（原读取错误: {}）。\
             若凭证缺少读取/列举权限，请配置 s3.access_key / s3.secret_key；\
             或使用 --force 创建新索引（可能覆盖其它包条目）。发布已中止。",
            packages_remote_path, prefix, list_err, read_error
        )),
    }
}

/// 更新 packages.json
///
/// 读取失败时不再静默重建，避免一次网络故障把整个包索引覆盖成空表。
fn update_packages_json(
    uuid: &str,
    name: &str,
    version: &str,
    pkg_type: &str,
    bucket: &str,
    packages_remote_path: &str,
    force: bool,
) -> Result<()> {
    use chrono::Utc;

    println!(
        "  从 S3 获取 packages.json: {}/{}",
        bucket, packages_remote_path
    );

    let mut packages_data: Value = match download_from_s3(bucket, packages_remote_path) {
        Ok(text) => serde_json::from_str(&text)
            .with_context(|| format!("解析远程 {} 失败，发布已中止", packages_remote_path))?,
        Err(e) => {
            // 又拍云对不存在的 key 可能返回 403（HEAD/GET 均不可靠），
            // 用 ListObjectsV2 判断索引是否真的不存在，避免覆盖已有 packages.json。
            let prefix = packages_remote_path
                .rsplit_once('/')
                .map(|(parent, _)| format!("{parent}/"))
                .unwrap_or_default();
            let listed = list_keys(bucket, &prefix);
            match plan_after_read_error(force, &e, listed, packages_remote_path, &prefix) {
                IndexPlan::CreateNew => {
                    if force {
                        println!("  无法读取远程索引，已按 --force 创建新的 packages.json");
                    } else {
                        println!("  远程 packages.json 不存在，创建新的");
                    }
                    serde_json::json!({
                        "packages": {},
                        "updated_at": Utc::now().to_rfc3339()
                    })
                }
                IndexPlan::Abort(reason) => bail!("{}", reason),
            }
        }
    };

    // 更新包版本：新索引以 uuid 为主键，同时兼容旧 name -> version 形式。
    if let Some(obj) = packages_data.as_object_mut() {
        let packages = obj.entry("packages").or_insert(serde_json::json!({}));

        let old_version = packages
            .get(uuid)
            .and_then(entry_version)
            .or_else(|| packages.get(name).and_then(entry_version))
            .or_else(|| {
                packages
                    .as_object()
                    .and_then(|map| map.values().find(|value| value_name(value) == Some(name)))
                    .and_then(entry_version)
            })
            .unwrap_or("未找到")
            .to_string();

        if let Some(pkg_obj) = packages.as_object_mut() {
            // 迁移：移除同名旧键（name -> version）或旧 uuid 条目，避免重复。
            pkg_obj
                .retain(|key, value| key != name && key != uuid && value_name(value) != Some(name));
            pkg_obj.insert(
                uuid.to_string(),
                serde_json::json!({
                    "name": name,
                    "version": version,
                    "type": pkg_type,
                    "updated_at": Utc::now().to_rfc3339(),
                }),
            );
            println!(
                "  包 {} ({}) 版本已更新: {} -> {}",
                name, uuid, old_version, version
            );
        }

        // 更新更新时间
        obj.insert(
            "updated_at".to_string(),
            serde_json::Value::String(Utc::now().to_rfc3339()),
        );
    }

    let content = serde_json::to_vec_pretty(&packages_data)?;

    if !upload_bytes(&content, bucket, packages_remote_path) {
        bail!("{} 上传失败", packages_remote_path);
    }

    println!("  packages.json 更新成功");
    Ok(())
}

/// packages.json 条目版本：兼容旧 `name -> "1.0.0"` 与新 `{version,...}`。
fn entry_version(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("version").and_then(Value::as_str))
}

fn value_name(value: &Value) -> Option<&str> {
    value.get("name").and_then(Value::as_str)
}

/// 确保 dytes.json 有 uuid：缺失时生成并写回源文件。
fn ensure_manifest_uuid(json_path: &Path, raw: &str) -> Result<String> {
    let mut value: Value = serde_json::from_str(raw).with_context(|| "解析 dytes.json 失败")?;
    if let Some(existing) = value.get("uuid").and_then(Value::as_str) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            let uuid = Uuid::parse_str(trimmed)
                .with_context(|| format!("dytes.json 的 uuid 非法: {trimmed}"))?;
            return Ok(uuid.to_string());
        }
    }

    let uuid = Uuid::new_v4().to_string();
    let object = value
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("dytes.json 不是 JSON 对象"))?;
    object.insert("uuid".to_string(), Value::String(uuid.clone()));
    fs::write(json_path, serde_json::to_string_pretty(&value)?)
        .with_context(|| format!("写回 uuid 到 {} 失败", json_path.display()))?;
    println!("  dytes.json 缺少 uuid，已生成并写回: {}", uuid);
    Ok(uuid)
}

/// 用当前平台导出的完整 SHA-256 更新清单条目，返回是否有改动。
///
/// 旧格式（value 为字符串）会升级为 `{ "file": ..., "sha256": ... }`；
/// `platform_tag` 为 `None` 时更新 `exports`，否则更新对应平台的 `platform-exports`。
fn update_manifest_exports(
    manifest: &mut Value,
    platform_tag: Option<&str>,
    sha256s: &HashMap<String, String>,
) -> Result<bool> {
    let object = manifest
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("dytes.json 不是 JSON 对象"))?;

    let exports_value = match platform_tag {
        Some(platform) => object
            .entry("platform-exports".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("dytes.json 的 platform-exports 不是对象"))?
            .entry(platform.to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new())),
        None => object
            .entry("exports".to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new())),
    };
    let exports = exports_value
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("dytes.json 的 exports 不是对象"))?;

    let mut changed = false;
    for (source, sha256) in sha256s {
        let Some(entry) = exports.get_mut(source) else {
            anyhow::bail!("清单中缺少导出条目: {source}");
        };
        match entry {
            Value::String(file) => {
                let file = file.clone();
                *entry = serde_json::json!({ "file": file, "sha256": sha256 });
                changed = true;
            }
            Value::Object(map) => {
                if map.get("sha256").and_then(Value::as_str) != Some(sha256.as_str()) {
                    map.insert("sha256".to_string(), Value::String(sha256.clone()));
                    changed = true;
                }
            }
            _ => anyhow::bail!("不支持的导出条目格式: {source}"),
        }
    }
    Ok(changed)
}

/// 上传大文件切片到 `large/<sha256>/<序号>`，全部成功后写 `info`。
///
/// 切片与 `info` 都上传完成后，才认为该内容已发布；`info` 是下载端的索引。
fn upload_large_file(path: &Path, sha256: &str, size: u64, bucket: &str) -> Result<()> {
    let temp_dir =
        std::env::temp_dir().join(format!("dytes-large-{}-{}", std::process::id(), sha256));
    if temp_dir.exists() {
        let _ = fs::remove_dir_all(&temp_dir);
    }

    let result = (|| -> Result<()> {
        let parts = crate::utils::large::split_file_chunks(path, &temp_dir)?;
        for (index, part) in parts.iter().enumerate() {
            let object_name = format!("large/{}/{:05}", sha256, index);
            let part_path = part
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("切片路径不是合法 UTF-8: {}", part.display()))?;
            if !upload_file(part_path, bucket, &object_name) {
                anyhow::bail!("上传切片失败: {object_name}");
            }
        }

        let info = serde_json::json!({ "chunks": parts.len(), "size": size });
        let info_key = format!("large/{}/info", sha256);
        let bytes = serde_json::to_vec_pretty(&info)?;
        if !upload_bytes(&bytes, bucket, &info_key) {
            anyhow::bail!("上传分片信息失败: {info_key}");
        }
        println!("   分片上传完成: {} 片 -> {}", parts.len(), info_key);
        Ok(())
    })();

    let _ = fs::remove_dir_all(&temp_dir);
    result
}

/// checksum 键：平台专属导出使用 `<platform>/<file>`；共用 `exports` 的
/// 对象不区分平台，直接使用 `<file>`，避免跨平台读到陈旧校验值（I-31）。
pub fn checksum_key(platform: &str, platform_tag: Option<&str>, file: &str) -> String {
    if platform_tag.is_some() {
        format!("{}/{}", platform, file)
    } else {
        file.to_string()
    }
}

/// 共用 `exports` 的对象不区分平台：删除与本次共用文件同名的历史
/// `<platform>/<file>` 键，避免更新端命中陈旧校验值（I-31）。
pub fn prune_platform_prefixed(
    merged: &mut HashMap<String, FileChecksum>,
    shared: &HashMap<String, FileChecksum>,
) {
    merged.retain(|key, _| {
        !key.split_once('/')
            .map(|(_, file)| shared.contains_key(file))
            .unwrap_or(false)
    });
}

/// 发布包
///
/// 发布顺序：导出文件 -> dytes.json -> packages.json。
/// 只有所有文件都上传成功后，才把新版本写进 packages.json，
/// 避免客户端在文件尚未上传完成时看到新版本。
pub fn publish(json_path: &Path, force: bool) -> Result<()> {
    publish_with_options(json_path, force, false, false)
}

/// 发布包；`manifest_only = true` 时只上传 `dytes.json` 与索引，
/// 用于需求 / 训练类“无产物包”；`skip_check = true` 跳过设计插件清单校验。
pub fn publish_with_options(
    json_path: &Path,
    force: bool,
    manifest_only: bool,
    skip_check: bool,
) -> Result<()> {
    println!("读取配置文件...");

    // 1. 读取 dytes.json
    let content = fs::read_to_string(json_path)
        .with_context(|| format!("读取文件失败: {}", json_path.display()))?;

    let config: DytesConfig =
        serde_json::from_str(&content).with_context(|| "解析 dytes.json 失败")?;

    // 2. 校验必要字段
    let name = config.name.trim().to_string();
    if name.is_empty() {
        bail!("dytes.json 的 name 不能为空");
    }

    let version = config.version.trim().to_string();
    semver::Version::parse(&version)
        .with_context(|| format!("version 不是合法的 semver 版本号: {}", version))?;

    let pkg_type = config.pkg_type.as_deref().unwrap_or("");
    if !matches!(
        pkg_type,
        "app"
            | "core"
            | "sys"
            | "web"
            | "design_plugins"
            | "design_soft"
            | "model"
            | "plugins"
            | "plugin"
    ) {
        bail!(
            "不支持的包类型 '{}'，应为 app / core / sys / web / design_plugins / design_soft / model",
            pkg_type
        );
    }

    let uuid = ensure_manifest_uuid(json_path, &content)?;
    let manifest_text = fs::read_to_string(json_path)
        .with_context(|| format!("读取文件失败: {}", json_path.display()))?;
    let mut manifest: Value =
        serde_json::from_str(&manifest_text).with_context(|| "解析 dytes.json 失败")?;

    // app 类型可以只是应用与依赖的集合；没有导出文件时按仅清单发布。
    let manifest_only = manifest_only
        || (pkg_type == "app" && config.exports.is_empty() && config.platform_exports.is_empty());

    let platform = crate::utils::platform::current_platform();
    if pkg_type == "design_plugins" && !skip_check {
        let package_dir = json_path.parent().unwrap_or(Path::new("."));
        crate::utils::plugin_manifest::ensure_design_plugin(package_dir, &manifest, &platform)?;
    }
    let (exports, platform_tag) = if manifest_only {
        (HashMap::new(), None)
    } else {
        let Some((exports, platform_tag)) =
            crate::utils::platform::select_exports(&config, &platform)
        else {
            bail!("当前平台 '{}' 未在 platform-exports 中配置", platform);
        };
        (exports.clone(), platform_tag)
    };

    println!("  名称: {}", name);
    println!("  UUID: {}", uuid);
    println!("  版本: {}", version);
    println!("  类型: {}", pkg_type);
    println!("  平台: {}", platform);
    println!("  导出文件数: {}", exports.len());
    if manifest_only {
        println!("  模式: 仅清单（不上传产物）");
    }
    println!();

    // 3. 确定远程路径
    let remote_prefix = get_remote_prefix(pkg_type, &name);
    let packages_remote_path = get_packages_remote_path(pkg_type);

    println!("远程路径前缀: {}", remote_prefix);
    println!("packages.json: {}", packages_remote_path);
    println!();

    let bucket = "packages";

    // 4. 先上传导出文件，全部成功后才发布版本
    let base_path =
        crate::utils::platform::remote_base(&remote_prefix, &version, platform_tag);
    let json_dir = json_path.parent().unwrap_or(Path::new("."));

    let mut success_count = 0;
    let mut fail_count = 0;
    let mut checksums: HashMap<String, FileChecksum> = HashMap::new();
    let mut export_sha256: HashMap<String, String> = HashMap::new();

    if exports.is_empty() {
        println!("没有导出文件，跳过文件上传");
    } else {
        println!("上传导出文件...");

        for (local_path, entry) in exports {
            let remote_name = &entry.file;
            // 处理本地路径
            let local_path_clean = local_path.trim_start_matches("./");
            let full_local_path = json_dir.join(local_path_clean);

            // 检查本地文件是否存在
            if !full_local_path.exists() {
                eprintln!("  本地文件不存在: {}", full_local_path.display());
                fail_count += 1;
                continue;
            }

            // 处理远程文件名
            let remote_name_clean = remote_name.trim_start_matches("./");
            let object_name = format!("{}{}", base_path, remote_name_clean);

            let checksum = digest_file(&full_local_path)
                .with_context(|| format!("计算校验失败: {}", full_local_path.display()))?;
            println!("   校验: SHA-256 {}", checksum.sha256);

            if checksum.size > LARGE_FILE_THRESHOLD {
                // 大文件走内容寻址切片，不再上传原始文件。
                let info_key = format!("large/{}/info", checksum.sha256);
                let exists = match object_exists(bucket, &info_key) {
                    Ok(value) => value,
                    Err(error) => {
                        println!("   检查分片信息失败，继续上传: {}", error);
                        false
                    }
                };
                if exists {
                    println!("   分片已存在，跳过上传: {}", info_key);
                } else {
                    upload_large_file(&full_local_path, &checksum.sha256, checksum.size, bucket)
                        .with_context(|| {
                            format!("分片上传失败: {}", full_local_path.display())
                        })?;
                }
            } else {
                println!("  上传: {} -> {}", full_local_path.display(), object_name);
                if !upload_file(full_local_path.to_str().unwrap(), bucket, &object_name) {
                    fail_count += 1;
                    continue;
                }
            }

            success_count += 1;
            export_sha256.insert(local_path.clone(), checksum.sha256.clone());
            checksums.insert(
                checksum_key(&platform, platform_tag, remote_name_clean),
                checksum,
            );
        }

        println!();
        println!(
            "上传完成: 成功 {} 个，失败 {} 个",
            success_count, fail_count
        );

        if fail_count > 0 {
            bail!("有 {} 个导出文件上传失败，已中止发布", fail_count);
        }
    }

    // 4.1 用当前平台产物的完整 SHA-256 更新清单，并写回本地 dytes.json。
    if !export_sha256.is_empty()
        && update_manifest_exports(&mut manifest, platform_tag, &export_sha256)?
    {
        let updated = serde_json::to_string_pretty(&manifest)?;
        fs::write(json_path, &updated)
            .with_context(|| format!("写回 SHA-256 到 {} 失败", json_path.display()))?;
        println!("  dytes.json 已更新导出文件 SHA-256");
    }

    // 5. 上传带 checksums 的 dytes.json
    println!("上传 dytes.json...");
    let dytes_remote_path = format!("{}/dytes.json", remote_prefix);
    let versioned_manifest_path = format!("{}/{}/dytes.json", remote_prefix, version);

    // 平台清单只包含当前平台的 checksums。
    let mut platform_manifest = manifest.clone();
    platform_manifest["checksums"] = serde_json::to_value(&checksums)?;
    let platform_bytes = serde_json::to_vec_pretty(&platform_manifest)?;

    // 未版本化 / 版本化清单合并其他平台已发布的 checksums。
    // Linux 与 macOS 可能使用相同的远程文件名（例如 cyctron），
    // 若各平台直接覆盖清单，后发布的平台会覆盖前一个平台的校验值。
    let mut merged_checksums = checksums.clone();
    for key in [&dytes_remote_path, &versioned_manifest_path] {
        match read_object_text(bucket, key) {
            Ok(Some(text)) => {
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    if let Some(existing) = value.get("checksums").and_then(Value::as_object) {
                        for (name, checksum) in existing {
                            if merged_checksums.contains_key(name) {
                                continue;
                            }
                            if let Ok(checksum) =
                                serde_json::from_value::<FileChecksum>(checksum.clone())
                            {
                                merged_checksums.insert(name.clone(), checksum);
                            }
                        }
                    }
                }
            }
            Ok(None) => {}
            Err(error) => println!("  读取已有清单失败，跳过 checksum 合并: {}", error),
        }
    }
    // 共用 `exports` 的对象不区分平台：清理历史清单里同文件的
    // `<platform>/<file>` 旧键，避免更新端命中陈旧校验值（I-31）。
    if platform_tag.is_none() {
        prune_platform_prefixed(&mut merged_checksums, &checksums);
    }
    let mut merged_manifest = manifest.clone();
    merged_manifest["checksums"] = serde_json::to_value(&merged_checksums)?;
    let merged_bytes = serde_json::to_vec_pretty(&merged_manifest)?;

    if !upload_bytes(&merged_bytes, bucket, &dytes_remote_path) {
        bail!("dytes.json 上传失败，已中止发布");
    }
    println!(
        "  dytes.json 上传成功（{} 个文件校验）",
        merged_checksums.len()
    );

    // 5.1 同时发布版本化清单，供 `dytes update --pinned` / 发布自检读取。
    if !upload_bytes(&merged_bytes, bucket, &versioned_manifest_path) {
        bail!("版本化 dytes.json 上传失败，已中止发布");
    }
    println!("  版本化清单: {}", versioned_manifest_path);
    if platform_tag.is_some() {
        let platform_manifest_path = format!("{}dytes.json", base_path);
        if !upload_bytes(&platform_bytes, bucket, &platform_manifest_path) {
            bail!("平台版本化 dytes.json 上传失败，已中止发布");
        }
        println!("  平台清单: {}", platform_manifest_path);
    }
    println!();

    // 6. 最后更新 packages.json，把版本指向已经上传完成的文件
    println!("更新 packages.json...");
    update_packages_json(
        &uuid,
        &name,
        &version,
        pkg_type,
        bucket,
        &packages_remote_path,
        force,
    )?;
    println!();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{get_packages_remote_path, get_remote_prefix, plan_after_read_error, IndexPlan};

    const INDEX: &str = "system/packages.json";

    #[test]
    fn read_error_with_missing_object_creates_index() {
        // NoSuchKey 明确表示对象不存在。
        let plan = plan_after_read_error(
            false,
            "NoSuchKey: 对象不存在",
            Err("list failed".into()),
            INDEX,
            "system/",
        );
        assert_eq!(plan, IndexPlan::CreateNew);
    }

    #[test]
    fn read_error_with_existing_index_aborts() {
        let plan = plan_after_read_error(
            false,
            "service error",
            Ok(vec![INDEX.to_string()]),
            INDEX,
            "system/",
        );
        assert!(matches!(plan, IndexPlan::Abort(_)));
    }

    #[test]
    fn read_error_with_list_success_but_no_index_creates() {
        let plan = plan_after_read_error(
            false,
            "service error",
            Ok(vec!["system/other/dytes.json".to_string()]),
            INDEX,
            "system/",
        );
        assert_eq!(plan, IndexPlan::CreateNew);
    }

    #[test]
    fn list_failure_without_force_aborts_with_hint() {
        let plan = plan_after_read_error(
            false,
            "service error",
            Err("ListObjectsV2 system/ 失败: service error".into()),
            INDEX,
            "system/",
        );
        match plan {
            IndexPlan::Abort(reason) => {
                assert!(reason.contains("s3.access_key"));
                assert!(reason.contains("--force"));
            }
            other => panic!("应中止，实际: {:?}", other),
        }
    }

    #[test]
    fn list_failure_with_force_creates_index() {
        let plan = plan_after_read_error(
            true,
            "service error",
            Err("ListObjectsV2 system/ 失败: service error".into()),
            INDEX,
            "system/",
        );
        assert_eq!(plan, IndexPlan::CreateNew);
    }

    #[test]
    fn existing_index_still_aborts_under_force() {
        // 即使 --force，只要确认索引存在，也不覆盖。
        let plan = plan_after_read_error(
            true,
            "service error",
            Ok(vec![INDEX.to_string()]),
            INDEX,
            "system/",
        );
        assert!(matches!(plan, IndexPlan::Abort(_)));
    }

    #[test]
    fn design_plugins_paths() {
        assert_eq!(
            get_remote_prefix("design_plugins", "cdrimex"),
            "design_plugins/cdrimex"
        );
        assert_eq!(
            get_packages_remote_path("design_plugins"),
            "design_plugins/packages.json"
        );
    }

    #[test]
    fn design_soft_paths() {
        assert_eq!(
            get_remote_prefix("design_soft", "vectorcraft"),
            "design_soft/vectorcraft"
        );
        assert_eq!(
            get_packages_remote_path("design_soft"),
            "design_soft/packages.json"
        );
    }
}
