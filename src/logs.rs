//! `dytes logs` 命令入口：收集目录内的文本日志并合并上传到 S3。
//!
//! 目标对象路径：`logs/<年-月-日>/<当前目录 dytes.json 的 uuid>/<随机 uuid>.log`。
//! 多个文本文件按相对路径顺序合并到同一个 `.log` 文件中，每个文件以分隔行开头。

use chrono::Local;
use clap::Args;
use serde_json::json;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::utils::error::{DytesError, Result};
use crate::utils::s3;

/// 视为文本日志的扩展名（小写、不含点）。
const LOG_EXTENSIONS: &[&str] = &[
    "log", "txt", "md", "markdown", "text", "out", "err", "trace", "json", "jsonl", "ndjson",
    "yaml", "yml", "toml", "ini", "conf", "cfg", "env", "csv", "tsv", "xml", "html", "htm",
];

/// 递归收集时跳过的目录名。
const SKIP_DIRS: &[&str] = &[".git", ".dytes", "node_modules", "target"];

/// 预读字节数：用于判断文件是否为二进制。
const SNIFF_BYTES: usize = 8192;

/// 上传失败时的重试次数。
const MAX_RETRIES: u32 = 3;

#[derive(Args)]
pub struct LogsArgs {
    /// 要收集日志的目录（默认当前目录）
    #[arg(value_name = "DIR")]
    dir: Option<PathBuf>,
    /// 读取 uuid 的 dytes.json（默认当前目录的 dytes.json）
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// 只预览收集结果与目标路径，不上传
    #[arg(long)]
    dry_run: bool,
    /// 机器可读 JSON 输出
    #[arg(long)]
    json: bool,
}

/// 执行 `dytes logs`。
pub fn run(args: LogsArgs) -> Result<()> {
    let cwd = std::env::current_dir()?;
    let log_dir = args.dir.unwrap_or_else(|| cwd.clone());
    if !log_dir.is_dir() {
        return Err(DytesError::args(format!(
            "日志目录不存在或不是目录: {}",
            log_dir.display()
        )));
    }
    let config_path = args.config.unwrap_or_else(|| cwd.join("dytes.json"));
    let uuid = read_package_uuid(&config_path)?;

    let files = collect_log_files(&log_dir)?;
    if files.is_empty() {
        return Err(DytesError::failed(format!(
            "目录 {} 内没有可上传的文本日志文件（支持 .log / .txt / .md 等文本扩展名）",
            log_dir.display()
        )));
    }

    let relative_files: Vec<String> = files
        .iter()
        .map(|path| relative_display(&log_dir, path))
        .collect();
    let generated_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let date = Local::now().format("%Y-%m-%d").to_string();

    let mut merged = format!(
        "# dytes logs\n# uuid: {}\n# generated_at: {}\n# files: {}\n\n",
        uuid,
        generated_at,
        relative_files.len()
    )
    .into_bytes();
    merged.extend_from_slice(&merge_log_files(&log_dir, &files)?);

    let random = uuid::Uuid::new_v4().to_string();
    let key = remote_key(&date, &uuid, &random);

    if args.dry_run {
        if args.json {
            println!(
                "{}",
                json!({
                    "uploaded": false,
                    "dry_run": true,
                    "uuid": uuid,
                    "date": date,
                    "key": key,
                    "files": relative_files,
                    "bytes": merged.len(),
                })
            );
        } else {
            println!(
                "[dry-run] 将上传 {} 个文件（{} 字节）：",
                relative_files.len(),
                merged.len()
            );
            for file in &relative_files {
                println!("  {file}");
            }
            println!("目标: {}", key);
        }
        return Ok(());
    }

    s3::ensure_credentials().map_err(DytesError::config)?;
    let bucket = s3::bucket();
    upload_log(&bucket, &key, &merged)?;

    if args.json {
        println!(
            "{}",
            json!({
                "uploaded": true,
                "dry_run": false,
                "bucket": bucket,
                "uuid": uuid,
                "date": date,
                "key": key,
                "files": relative_files,
                "bytes": merged.len(),
            })
        );
    } else {
        println!(
            "已上传日志: {}（{} 个文件，{} 字节）",
            key,
            relative_files.len(),
            merged.len()
        );
    }
    Ok(())
}

/// 拼接日志在 S3 中的对象名：`logs/<日期>/<包 uuid>/<随机 uuid>.log`。
pub fn remote_key(date: &str, uuid: &str, random: &str) -> String {
    format!("logs/{date}/{uuid}/{random}.log")
}

/// 读取 dytes.json 的 uuid；只解析字段，不做完整清单校验。
pub fn read_package_uuid(config_path: &Path) -> Result<String> {
    let text = fs::read_to_string(config_path)
        .map_err(|e| DytesError::config(format!("读取 {} 失败: {e}", config_path.display())))?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| DytesError::config(format!("解析 {} 失败: {e}", config_path.display())))?;
    let uuid = value
        .get("uuid")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .unwrap_or("");
    if uuid.is_empty() {
        return Err(DytesError::config(format!(
            "{} 缺少 uuid",
            config_path.display()
        )));
    }
    if !uuid
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(DytesError::config(format!("uuid 含有不支持的字符: {uuid}")));
    }
    Ok(uuid.to_string())
}

/// 递归收集目录内的文本日志文件；隐藏文件 / 隐藏目录与常见构建目录会被跳过。
pub fn collect_log_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    visit(root, &mut found)?;
    found.sort_by_key(|path| relative_display(root, path));
    Ok(found)
}

fn visit(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|e| DytesError::failed(format!("读取目录 {} 失败: {e}", dir.display())))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| DytesError::failed(format!("读取目录 {} 失败: {e}", dir.display())))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = entry
            .file_type()
            .map_err(|e| DytesError::failed(format!("读取目录项 {} 失败: {e}", path.display())))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            visit(&path, out)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        if name.starts_with('.') {
            continue;
        }
        if is_log_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn is_log_file(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    let Some(extension) = extension else {
        return false;
    };
    if !LOG_EXTENSIONS.contains(&extension.as_str()) {
        return false;
    }
    looks_like_text(path)
}

/// 预读文件头部，含 NUL 字节的视为二进制文件并跳过。
fn looks_like_text(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut buffer = [0u8; SNIFF_BYTES];
    let read = file.read(&mut buffer).unwrap_or(0);
    !buffer[..read].contains(&0)
}

/// 将所有文本日志合并为一段字节序列，每个文件前输出分隔行。
pub fn merge_log_files(root: &Path, files: &[PathBuf]) -> Result<Vec<u8>> {
    let mut merged = Vec::new();
    for (index, path) in files.iter().enumerate() {
        let bytes = fs::read(path)
            .map_err(|e| DytesError::failed(format!("读取 {} 失败: {e}", path.display())))?;
        if index > 0 {
            if !merged.ends_with(b"\n") {
                merged.push(b'\n');
            }
            merged.push(b'\n');
        }
        let header = format!("===== {} =====\n", relative_display(root, path));
        merged.extend_from_slice(header.as_bytes());
        merged.extend_from_slice(&bytes);
        if !merged.ends_with(b"\n") {
            merged.push(b'\n');
        }
    }
    Ok(merged)
}

/// 文件相对日志目录的展示路径（统一使用 `/` 分隔）。
fn relative_display(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn upload_log(bucket: &str, key: &str, content: &[u8]) -> Result<()> {
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|e| DytesError::failed(format!("创建运行时失败: {e}")))?;
    runtime.block_on(async {
        let client = s3::client().await;
        let mut last_error = String::new();
        for attempt in 1..=MAX_RETRIES {
            let body = aws_sdk_s3::primitives::ByteStream::from(content.to_vec());
            let request = client
                .put_object()
                .bucket(bucket)
                .key(key)
                .body(body)
                .content_type("text/plain; charset=utf-8")
                .acl(aws_sdk_s3::types::ObjectCannedAcl::PublicRead);
            match request.send().await {
                Ok(_) => return Ok(()),
                Err(error) => {
                    last_error = format!("{error}");
                    if attempt < MAX_RETRIES {
                        tokio::time::sleep(std::time::Duration::from_secs(attempt as u64)).await;
                    }
                }
            }
        }
        Err(DytesError::failed(format!(
            "上传日志失败 {}: {}",
            key, last_error
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(root: &Path, relative: &str, content: &[u8]) -> PathBuf {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn remote_key_uses_logs_date_uuid_and_random() {
        assert_eq!(
            remote_key("2026-12-25", "pkg-uuid", "random-uuid"),
            "logs/2026-12-25/pkg-uuid/random-uuid.log"
        );
    }

    #[test]
    fn reads_uuid_from_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dytes.json");
        fs::write(
            &path,
            r#"{"name":"demo","version":"1.0.0","type":"sys","uuid":" 11111111-2222-3333-4444-555555555555 "}"#,
        )
        .unwrap();
        assert_eq!(
            read_package_uuid(&path).unwrap(),
            "11111111-2222-3333-4444-555555555555"
        );
    }

    #[test]
    fn rejects_missing_or_unsafe_uuid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dytes.json");
        fs::write(&path, r#"{"name":"demo","version":"1.0.0","type":"sys"}"#).unwrap();
        assert!(read_package_uuid(&path).is_err());

        fs::write(
            &path,
            r#"{"name":"demo","version":"1.0.0","type":"sys","uuid":"../evil"}"#,
        )
        .unwrap();
        assert!(read_package_uuid(&path).is_err());
        assert!(read_package_uuid(&dir.path().join("missing.json")).is_err());
    }

    #[test]
    fn collects_text_logs_and_skips_hidden_and_binary() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_file(root, "a.log", b"alpha\n");
        write_file(root, "note.txt", b"beta");
        write_file(root, "sub/readme.md", b"# gamma");
        write_file(root, "image.png", b"not-text");
        write_file(root, ".hidden.log", b"hidden");
        write_file(root, "node_modules/dep.log", b"skipped");
        write_file(root, "binary.log", b"bin\0data");
        write_file(root, "data.json", b"{}");

        let files = collect_log_files(root).unwrap();
        let names: Vec<String> = files
            .iter()
            .map(|path| relative_display(root, path))
            .collect();
        assert_eq!(
            names,
            vec!["a.log", "data.json", "note.txt", "sub/readme.md"]
        );
    }

    #[test]
    fn merges_files_with_separators() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = write_file(root, "a.log", b"first line");
        let second = write_file(root, "sub/b.txt", b"second\nline\n");

        let merged = merge_log_files(root, &[first, second]).unwrap();
        let text = String::from_utf8(merged).unwrap();
        assert_eq!(
            text,
            "===== a.log =====\nfirst line\n\n===== sub/b.txt =====\nsecond\nline\n"
        );
    }
}
