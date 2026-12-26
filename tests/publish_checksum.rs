//! 发布清单 checksum 键规则（Issues I-31）。

use std::collections::HashMap;

use dytes::publish::dytes::{checksum_key, prune_platform_prefixed};
use dytes::utils::checksum::FileChecksum;

fn checksum(sha: &str) -> FileChecksum {
    FileChecksum {
        sha256: sha.to_string(),
        size: 1,
        sampled: false,
        sample_bytes: 0,
    }
}

#[test]
fn platform_specific_exports_keep_platform_prefix() {
    assert_eq!(
        checksum_key("windows", Some("windows"), "info_lib.dll"),
        "windows/info_lib.dll"
    );
}

#[test]
fn platform_specific_exports_use_matched_platform_tag() {
    // 当前主分类为 win_x64 时，旧清单命中的 windows 分类仍使用 windows 前缀，
    // 与远程路径 .../windows/<file> 保持一致。
    assert_eq!(
        checksum_key("win_x64", Some("windows"), "info_lib.dll"),
        "windows/info_lib.dll"
    );
    assert_eq!(
        checksum_key("mac_x64", Some("macos"), "piksel.app"),
        "macos/piksel.app"
    );
}

#[test]
fn shared_exports_use_bare_filename() {
    assert_eq!(
        checksum_key("windows", None, "assets/css/base.css"),
        "assets/css/base.css"
    );
}

#[test]
fn prunes_stale_platform_keys_for_shared_files() {
    let mut merged = HashMap::from([
        ("assets/css/base.css".to_string(), checksum("new")),
        ("windows/assets/css/base.css".to_string(), checksum("old")),
        ("linux/other.css".to_string(), checksum("keep")),
    ]);
    let shared = HashMap::from([("assets/css/base.css".to_string(), checksum("new"))]);

    prune_platform_prefixed(&mut merged, &shared);

    assert!(merged.contains_key("assets/css/base.css"));
    assert!(!merged.contains_key("windows/assets/css/base.css"));
    // 不同文件的历史平台条目不受影响。
    assert!(merged.contains_key("linux/other.css"));
}
