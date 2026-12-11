//! 导出条目（file + sha256）与分片命名约定的测试。

use dytes::update::large_download::{info_path, part_path, LargeInfo};
use dytes::utils::dytes::DytesConfig;

fn legacy_manifest() -> &'static str {
    r#"{
        "name": "info_lib",
        "version": "0.1.0",
        "type": "sys",
        "platform-exports": {
            "windows": { "./target/release/info_lib.dll": "info_lib.dll" }
        }
    }"#
}

#[test]
fn parses_legacy_string_export() {
    let config: DytesConfig = serde_json::from_str(legacy_manifest()).unwrap();
    let entry = config
        .platform_exports
        .get("windows")
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(entry.file, "info_lib.dll");
    assert_eq!(entry.sha256, None);
}

#[test]
fn parses_object_export_with_sha256() {
    let config: DytesConfig = serde_json::from_str(
        r#"{
            "name": "info_lib",
            "version": "0.1.0",
            "type": "sys",
            "exports": {
                "./target/release/info_lib.dll": {
                    "file": "info_lib.dll",
                    "sha256": "abc123"
                }
            }
        }"#,
    )
    .unwrap();
    let entry = config
        .exports
        .get("./target/release/info_lib.dll")
        .unwrap();
    assert_eq!(entry.file, "info_lib.dll");
    assert_eq!(entry.sha256.as_deref(), Some("abc123"));
}

#[test]
fn serializes_export_entry_as_object() {
    let config: DytesConfig = serde_json::from_str(legacy_manifest()).unwrap();
    let value = serde_json::to_value(&config.platform_exports).unwrap();
    let entry = &value["windows"]["./target/release/info_lib.dll"];
    assert_eq!(entry["file"], "info_lib.dll");
    assert!(entry.get("sha256").is_none());
}

#[test]
fn large_paths_use_five_digit_indexes() {
    assert_eq!(info_path("abc123"), "large/abc123/info");
    assert_eq!(part_path("abc123", 0), "large/abc123/00000");
    assert_eq!(part_path("abc123", 42), "large/abc123/00042");
}

#[test]
fn parses_large_info_json() {
    let info: LargeInfo = serde_json::from_str(r#"{"chunks": 3, "size": 3145730}"#).unwrap();
    assert_eq!(info.chunks, 3);
    assert_eq!(info.size, 3145730);
}
