use std::collections::{HashMap, HashSet};

use crate::utils::dytes::{DytesConfig, ExportEntry};

/// 统一后的系统名称。
pub const PLATFORM_SYSTEMS: [&str; 3] = ["windows", "linux", "macos"];

/// 统一后的平台芯片（架构）名称。
pub const PLATFORM_ARCHS: [&str; 2] = ["x64", "arm64"];

/// 平台名归一化：把常见别名统一为 `windows` / `linux` / `macos` 以及
/// `<系统>_<芯片>` 形式的平台分类（芯片统一为 `x64` / `arm64`）。
///
/// 规范名称：
/// - 系统名称：`windows`、`linux`、`macos`
/// - 平台芯片：`x64`、`arm64`
/// - 平台分类：`windows_x64`、`windows_arm64`、`linux_x64`、`linux_arm64`、
///   `macos_x64`、`macos_arm64`
///
/// 历史平台名 `windows` / `linux` / `macos`（通用分类）与 `arm`（Linux ARM64）
/// 仍作为兼容输入；`win_x64` / `mac_x64` 等简写会归一化为完整分类名。
pub fn normalize_platform(value: &str) -> String {
    match value.trim().to_lowercase().as_str() {
        "win" | "win32" | "win64" | "windows" => "windows".to_string(),
        "win_x64" | "windows_x64" | "windows_x86_64" | "x86_64-pc-windows-msvc"
        | "x86_64-windows" | "amd64-pc-windows-msvc" | "windows_amd64" => {
            "windows_x64".to_string()
        }
        "win_arm64" | "windows_arm64" | "windows_aarch64" | "aarch64-pc-windows-msvc"
        | "arm64-windows" => "windows_arm64".to_string(),
        "linux" => "linux".to_string(),
        "linux_x64" | "linux_x86_64" | "x86_64-unknown-linux-gnu" | "x86_64-linux"
        | "linux_amd64" => "linux_x64".to_string(),
        "arm" | "linux_arm64" | "linux_aarch64" | "aarch64-unknown-linux-gnu"
        | "arm64-linux" | "arm64" | "aarch64" => "linux_arm64".to_string(),
        "mac" | "macos" | "darwin" | "osx" => "macos".to_string(),
        "mac_x64" | "macos_x64" | "macos_x86_64" | "mac_x86_64" | "darwin_x64"
        | "osx_x64" | "mac-x64" | "x86_64-apple-darwin" | "macos_amd64" => {
            "macos_x64".to_string()
        }
        "mac_arm64" | "macos_arm64" | "macos_aarch64" | "darwin_arm64" | "osx_arm64"
        | "mac-arm64" | "aarch64-apple-darwin" => "macos_arm64".to_string(),
        other => other.to_string(),
    }
}

/// 按当前系统 / CPU 架构推断主平台分类（统一为 `<系统>_<芯片>`）。
fn detected_platform() -> String {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "windows_x64".to_string(),
        ("windows", "aarch64") => "windows_arm64".to_string(),
        ("linux", "x86_64") => "linux_x64".to_string(),
        ("linux", "aarch64") => "linux_arm64".to_string(),
        ("macos", "x86_64") => "macos_x64".to_string(),
        ("macos", "aarch64") => "macos_arm64".to_string(),
        (os, _) => normalize_platform(os),
    }
}

/// 当前平台分类：优先读取 `DYTES_PLATFORM` / `PIKSEL_PLATFORM`，否则按 OS + 架构检测。
///
/// 规范输出形如 `macos_x64`、`linux_arm64`；历史通用平台名（`windows` / `linux` /
/// `macos`）仍可显式指定，此时只匹配该通用分类。
pub fn current_platform() -> String {
    for key in ["DYTES_PLATFORM", "PIKSEL_PLATFORM"] {
        if let Ok(value) = std::env::var(key) {
            let value = normalize_platform(&value);
            if !value.is_empty() {
                return value;
            }
        }
    }
    detected_platform()
}

/// 返回某个平台要匹配的全部平台分类（按优先级：架构专用在前，通用回退在后）。
///
/// 例如 `macos_x64` 匹配 `["macos_x64", "mac_x64", "macos"]`（兼容简写与通用
/// universal2 分类）；历史通用平台名（`windows` / `linux` / `macos`）只匹配自身。
pub fn platform_categories(platform: &str) -> Vec<String> {
    let normalized = normalize_platform(platform);
    let categories: &[&str] = match normalized.as_str() {
        "windows_x64" => &["windows_x64", "win_x64", "windows"],
        "windows_arm64" => &["windows_arm64", "win_arm64", "windows"],
        "linux_x64" => &["linux_x64", "linux"],
        "linux_arm64" => &["linux_arm64", "arm", "linux"],
        "macos_x64" => &["macos_x64", "mac_x64", "macos"],
        "macos_arm64" => &["macos_arm64", "mac_arm64", "macos"],
        _ => return vec![normalized],
    };
    categories.iter().map(|item| item.to_string()).collect()
}

/// 当前平台匹配的全部分类。
pub fn current_platform_categories() -> Vec<String> {
    platform_categories(&current_platform())
}

/// 平台所属的规范系统名称：`windows` / `linux` / `macos`。
pub fn platform_os(platform: &str) -> Option<&'static str> {
    match normalize_platform(platform).as_str() {
        "windows" | "windows_x64" | "windows_arm64" => Some("windows"),
        "linux" | "linux_x64" | "linux_arm64" => Some("linux"),
        "macos" | "macos_x64" | "macos_arm64" => Some("macos"),
        _ => None,
    }
}

/// 平台所属的规范芯片名称：`x64` / `arm64`；通用平台名不带芯片信息时返回 `None`。
pub fn platform_arch(platform: &str) -> Option<&'static str> {
    match normalize_platform(platform).as_str() {
        "windows_x64" | "linux_x64" | "macos_x64" => Some("x64"),
        "windows_arm64" | "linux_arm64" | "macos_arm64" => Some("arm64"),
        _ => None,
    }
}

/// 平台所属的基础平台族：`windows` / `linux` / `arm` / `macos` / `other`。
///
/// `arm` 表示 Linux ARM64（`linux_arm64`），用于区分 `.alib` 与 x64 Linux 的 `.so`。
pub fn platform_family(platform: &str) -> &'static str {
    match normalize_platform(platform).as_str() {
        "windows" | "windows_x64" | "windows_arm64" => "windows",
        "macos" | "macos_x64" | "macos_arm64" => "macos",
        "linux_arm64" => "arm",
        "linux" | "linux_x64" => "linux",
        _ => "other",
    }
}

/// 某个平台分类对应的导出表。
#[derive(Debug, Clone, Copy)]
pub struct ExportGroup<'a> {
    /// `platform-exports` 中命中的平台键；回退顶层 `exports` 时为 `None`。
    pub platform: Option<&'a str>,
    pub exports: &'a HashMap<String, ExportEntry>,
}

/// 展平后的一个导出条目，保留其所属平台分类（用于拼接各自的远程路径）。
#[derive(Debug, Clone, Copy)]
pub struct ExportEntryRef<'a> {
    pub platform: Option<&'a str>,
    pub source: &'a str,
    pub entry: &'a ExportEntry,
}

/// 选择当前平台匹配的全部平台分类导出表。
///
/// - `platform-exports` 为空时回退顶层 `exports`（`platform = None`）；
/// - 否则按 [`platform_categories`] 的顺序返回所有命中的分类（例如
///   `mac_x64` 同时匹配 `mac_x64` 与 `macos`），用于下载该平台的所有文件分类；
/// - 没有命中任何分类时返回 `None`。
pub fn select_export_groups<'a>(
    config: &'a DytesConfig,
    platform: &str,
) -> Option<Vec<ExportGroup<'a>>> {
    if config.platform_exports.is_empty() {
        return Some(vec![ExportGroup {
            platform: None,
            exports: &config.exports,
        }]);
    }
    let mut groups = Vec::new();
    for category in platform_categories(platform) {
        if let Some((key, exports)) = config.platform_exports.get_key_value(&category) {
            groups.push(ExportGroup {
                platform: Some(key.as_str()),
                exports,
            });
        }
    }
    if groups.is_empty() {
        None
    } else {
        Some(groups)
    }
}

/// 选择优先级最高的单个导出表（用于发布 / 单文件选择等场景）。
pub fn select_exports<'a>(
    config: &'a DytesConfig,
    platform: &str,
) -> Option<(&'a HashMap<String, ExportEntry>, Option<&'a str>)> {
    select_export_groups(config, platform)?
        .into_iter()
        .next()
        .map(|group| (group.exports, group.platform))
}

/// 将多个平台分类的导出表展平为待下载条目。
///
/// 同一目标文件出现在多个分类时，高优先级分类（架构专用）优先，低优先级
/// 分类中的同目标条目跳过，避免通用回退覆盖专用产物。
pub fn export_entries<'a>(groups: &[ExportGroup<'a>]) -> Vec<ExportEntryRef<'a>> {
    let mut seen_files: HashSet<&'a str> = HashSet::new();
    let mut entries = Vec::new();
    for group in groups {
        for (source, entry) in group.exports {
            if !seen_files.insert(entry.file.as_str()) {
                continue;
            }
            entries.push(ExportEntryRef {
                platform: group.platform,
                source: source.as_str(),
                entry,
            });
        }
    }
    entries
}

pub fn remote_base(prefix: &str, version: &str, platform: Option<&str>) -> String {
    match platform {
        Some(platform) => format!("{prefix}/{version}/{platform}/"),
        None => format!("{prefix}/{version}/"),
    }
}

/// 当前平台发布产物的可执行后缀。
pub fn executable_suffix(platform: &str) -> Option<&'static str> {
    match normalize_platform(platform).as_str() {
        "windows" | "windows_x64" | "windows_arm64" => Some(".exe"),
        "linux" | "linux_x64" => Some(".bin"),
        "linux_arm64" => Some(".arm"),
        "macos" | "macos_x64" | "macos_arm64" => Some(".app"),
        _ => None,
    }
}

/// 判断文件名是否像平台可执行产物（无后缀，或 `.exe` / `.bin` / `.arm` / `.app`）。
fn looks_like_executable(filename: &str) -> bool {
    match std::path::Path::new(filename)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
    {
        None => true,
        Some(ext) => matches!(ext.as_str(), "exe" | "bin" | "arm" | "app"),
    }
}

/// 校验平台专用导出文件的后缀。
///
/// 只关注可执行产物：若导出里存在无后缀 / `.exe` / `.bin` / `.arm` / `.app` 的文件，
/// 则至少要求一个文件以当前平台后缀结尾。`.html`、`.dll`、`.so`、`.alib`、`.json`
/// 等资源文件不参与校验；纯资源包直接通过。
pub fn validate_platform_exports(
    exports: &HashMap<String, ExportEntry>,
    platform: &str,
) -> std::result::Result<(), String> {
    let Some(suffix) = executable_suffix(platform) else {
        return Ok(());
    };
    let binaries: Vec<&str> = exports
        .values()
        .map(|entry| entry.file.as_str())
        .filter(|name| looks_like_executable(name))
        .collect();
    if binaries.is_empty() {
        return Ok(());
    }
    if binaries
        .iter()
        .any(|name| name.to_ascii_lowercase().ends_with(suffix))
    {
        return Ok(());
    }
    Err(format!(
        "导出文件没有 {} 产物（当前平台 {}）；实际导出: {}。\
         请检查 dytes.json 的 platform-exports 是否按平台写上了正确后缀。",
        suffix,
        normalize_platform(platform),
        binaries.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_base_uses_platform() {
        assert_eq!(remote_base("system", "0.1.0", None), "system/0.1.0/");
        assert_eq!(
            remote_base("system", "0.1.0", Some("windows")),
            "system/0.1.0/windows/"
        );
        assert_eq!(
            remote_base("system", "0.1.0", Some("mac_x64")),
            "system/0.1.0/mac_x64/"
        );
    }

    #[test]
    fn normalizes_platform_aliases() {
        assert_eq!(normalize_platform("Win32"), "windows");
        assert_eq!(normalize_platform("darwin"), "macos");
        assert_eq!(normalize_platform(" osx "), "macos");
        assert_eq!(normalize_platform("linux"), "linux");
        assert_eq!(normalize_platform("arm"), "linux_arm64");
        assert_eq!(normalize_platform("arm64"), "linux_arm64");
        assert_eq!(normalize_platform("aarch64"), "linux_arm64");
        assert_eq!(normalize_platform("freebsd"), "freebsd");

        // 统一后的平台分类：系统名 windows/linux/macos + 芯片 x64/arm64
        assert_eq!(normalize_platform("windows_x64"), "windows_x64");
        assert_eq!(normalize_platform("win_x64"), "windows_x64");
        assert_eq!(normalize_platform("x86_64-pc-windows-msvc"), "windows_x64");
        assert_eq!(normalize_platform("win_arm64"), "windows_arm64");
        assert_eq!(normalize_platform("windows_aarch64"), "windows_arm64");
        assert_eq!(normalize_platform("linux_x64"), "linux_x64");
        assert_eq!(normalize_platform("linux_arm64"), "linux_arm64");
        assert_eq!(normalize_platform("macos_x64"), "macos_x64");
        assert_eq!(normalize_platform("mac_x64"), "macos_x64");
        assert_eq!(normalize_platform("macOS_x86_64"), "macos_x64");
        assert_eq!(normalize_platform("x86_64-apple-darwin"), "macos_x64");
        assert_eq!(normalize_platform("macos_arm64"), "macos_arm64");
        assert_eq!(normalize_platform("mac_arm64"), "macos_arm64");
        assert_eq!(normalize_platform("aarch64-apple-darwin"), "macos_arm64");
        // 历史单独芯片别名按 Linux ARM64 处理（与旧 arm 平台兼容）
        assert_eq!(normalize_platform("arm64"), "linux_arm64");
        assert_eq!(normalize_platform("aarch64"), "linux_arm64");
        assert_eq!(normalize_platform("arm"), "linux_arm64");
    }

    #[test]
    fn expands_platform_categories_with_legacy_fallbacks() {
        assert_eq!(
            platform_categories("macos_x64"),
            vec![
                "macos_x64".to_string(),
                "mac_x64".to_string(),
                "macos".to_string()
            ]
        );
        // 旧简写输入归一化后得到同样分类
        assert_eq!(platform_categories("mac_x64"), platform_categories("macos_x64"));
        assert_eq!(
            platform_categories("macos_arm64"),
            vec![
                "macos_arm64".to_string(),
                "mac_arm64".to_string(),
                "macos".to_string()
            ]
        );
        assert_eq!(
            platform_categories("windows_x64"),
            vec![
                "windows_x64".to_string(),
                "win_x64".to_string(),
                "windows".to_string()
            ]
        );
        assert_eq!(
            platform_categories("linux_x64"),
            vec!["linux_x64".to_string(), "linux".to_string()]
        );
        assert_eq!(
            platform_categories("linux_arm64"),
            vec![
                "linux_arm64".to_string(),
                "arm".to_string(),
                "linux".to_string()
            ]
        );
        // 历史通用平台名只匹配自身，保持显式 --platform 的语义稳定
        assert_eq!(platform_categories("macos"), vec!["macos".to_string()]);
        assert_eq!(platform_categories("windows"), vec!["windows".to_string()]);
        assert_eq!(platform_categories("linux"), vec!["linux".to_string()]);
        // 历史 arm 输入按 Linux ARM64 平台分类处理
        assert_eq!(platform_categories("arm"), platform_categories("linux_arm64"));
    }

    #[test]
    fn reports_os_and_chip_names() {
        for (platform, os, arch) in [
            ("windows_x64", "windows", Some("x64")),
            ("windows_arm64", "windows", Some("arm64")),
            ("linux_x64", "linux", Some("x64")),
            ("linux_arm64", "linux", Some("arm64")),
            ("macos_x64", "macos", Some("x64")),
            ("macos_arm64", "macos", Some("arm64")),
            ("mac_x64", "macos", Some("x64")),
            ("win_x64", "windows", Some("x64")),
        ] {
            assert_eq!(platform_os(platform), Some(os), "os for {platform}");
            assert_eq!(platform_arch(platform), arch, "arch for {platform}");
        }
        // 通用平台名只有系统名称，没有芯片信息
        assert_eq!(platform_os("macos"), Some("macos"));
        assert_eq!(platform_arch("macos"), None);
        assert_eq!(platform_os("arm"), Some("linux"));
        assert_eq!(platform_arch("arm"), Some("arm64"));
        assert_eq!(platform_os("freebsd"), None);
        assert_eq!(PLATFORM_SYSTEMS, ["windows", "linux", "macos"]);
        assert_eq!(PLATFORM_ARCHS, ["x64", "arm64"]);
    }

    #[test]
    fn reports_platform_family() {
        assert_eq!(platform_family("macos_x64"), "macos");
        assert_eq!(platform_family("mac_x64"), "macos");
        assert_eq!(platform_family("macos_arm64"), "macos");
        assert_eq!(platform_family("macos"), "macos");
        assert_eq!(platform_family("windows_x64"), "windows");
        assert_eq!(platform_family("win_x64"), "windows");
        assert_eq!(platform_family("linux_arm64"), "arm");
        assert_eq!(platform_family("arm"), "arm");
        assert_eq!(platform_family("linux_x64"), "linux");
    }

    fn config(json: &str) -> DytesConfig {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn selects_all_matching_categories_for_download() {
        let config = config(
            r#"{
                "name": "piksel",
                "version": "1.0.0",
                "type": "core",
                "platform-exports": {
                    "macos": {"./res/common.json": "common.json"},
                    "mac_x64": {"./bin/piksel-x64": "piksel.app"},
                    "mac_arm64": {"./bin/piksel-arm": "piksel.app"},
                    "windows": {"./bin/piksel.exe": "piksel.exe"}
                }
            }"#,
        );

        let groups = select_export_groups(&config, "macos_x64").unwrap();
        assert_eq!(
            groups
                .iter()
                .map(|group| group.platform.unwrap())
                .collect::<Vec<_>>(),
            vec!["mac_x64", "macos"]
        );

        let entries = export_entries(&groups);
        let mut files: Vec<&str> = entries
            .iter()
            .map(|item| item.entry.file.as_str())
            .collect();
        files.sort_unstable();
        assert_eq!(files, vec!["common.json", "piksel.app"]);
        let binary = entries
            .iter()
            .find(|item| item.entry.file == "piksel.app")
            .unwrap();
        assert_eq!(binary.platform, Some("mac_x64"));
        assert_eq!(binary.source, "./bin/piksel-x64");

        // 单分类选择仍取优先级最高的分类
        let (_, tag) = select_exports(&config, "macos_x64").unwrap();
        assert_eq!(tag, Some("mac_x64"));

        // Apple Silicon 只取 mac_arm64 + macos
        let arm = export_entries(&select_export_groups(&config, "macos_arm64").unwrap());
        assert!(arm.iter().any(|item| item.source == "./bin/piksel-arm"));
        assert!(!arm.iter().any(|item| item.source == "./bin/piksel-x64"));
    }

    #[test]
    fn falls_back_to_legacy_platform_and_dedupes_target() {
        let legacy = config(
            r#"{
                "name": "demo",
                "version": "1.0.0",
                "platform-exports": {
                    "macos": {"./bin/piksel": "piksel.app"},
                    "windows": {"./bin/piksel.exe": "piksel.exe"}
                }
            }"#,
        );
        let (exports, tag) = select_exports(&legacy, "macos_x64").unwrap();
        assert_eq!(tag, Some("macos"));
        assert!(exports.contains_key("./bin/piksel"));

        let both = config(
            r#"{
                "name": "demo",
                "version": "1.0.0",
                "platform-exports": {
                    "macos": {"./bin/generic": "piksel.app", "./res.txt": "res.txt"},
                    "mac_x64": {"./bin/x64": "piksel.app"}
                }
            }"#,
        );
        let groups = select_export_groups(&both, "macos_x64").unwrap();
        let entries = export_entries(&groups);
        // 同一目标文件 piksel.app 只保留高优先级 mac_x64 的条目，资源文件来自 macos
        let binary = entries
            .iter()
            .find(|item| item.entry.file == "piksel.app")
            .unwrap();
        assert_eq!(binary.source, "./bin/x64");
        assert_eq!(binary.platform, Some("mac_x64"));
        assert!(entries.iter().any(|item| item.entry.file == "res.txt"));
        assert!(!entries.iter().any(|item| item.source == "./bin/generic"));
    }

    #[test]
    fn returns_none_when_platform_missing() {
        let config = config(
            r#"{
                "name": "demo",
                "version": "1.0.0",
                "platform-exports": {
                    "windows": {"./bin/demo.exe": "demo.exe"}
                }
            }"#,
        );
        assert!(select_export_groups(&config, "macos_x64").is_none());
        assert!(select_exports(&config, "macos_x64").is_none());
    }

    #[test]
    fn falls_back_to_shared_exports_when_no_platform_exports() {
        let config = config(
            r#"{
                "name": "web",
                "version": "1.0.0",
                "exports": {"./dist/app.js": "app.js"}
            }"#,
        );
        let groups = select_export_groups(&config, "macos_x64").unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].platform, None);
        assert_eq!(export_entries(&groups).len(), 1);
    }

    fn exports(pairs: &[(&str, &str)]) -> HashMap<String, ExportEntry> {
        pairs
            .iter()
            .map(|(source, dest)| (source.to_string(), ExportEntry::new(*dest)))
            .collect()
    }

    #[test]
    fn validates_platform_executable_suffix() {
        assert!(validate_platform_exports(
            &exports(&[("./target/release/dytes", "dytes.bin")]),
            "linux"
        )
        .is_ok());
        assert!(validate_platform_exports(
            &exports(&[("./target/release/dytes", "dytes.exe")]),
            "windows"
        )
        .is_ok());
        assert!(validate_platform_exports(
            &exports(&[("./target/release/dytes", "dytes.arm")]),
            "arm"
        )
        .is_ok());
        assert!(validate_platform_exports(
            &exports(&[("./target/release/piksel", "piksel.app")]),
            "macos_x64"
        )
        .is_ok());
        assert!(validate_platform_exports(
            &exports(&[("./target/release/piksel", "piksel.app")]),
            "mac_x64"
        )
        .is_ok());
        // 资源文件不参与校验
        assert!(validate_platform_exports(
            &exports(&[("./dist/index.html", "index.html")]),
            "linux"
        )
        .is_ok());
    }

    #[test]
    fn rejects_missing_platform_suffix() {
        let result =
            validate_platform_exports(&exports(&[("./target/release/dytes", "dytes")]), "linux");
        assert!(result.unwrap_err().contains(".bin"));

        let result = validate_platform_exports(
            &exports(&[("./target/release/piksel.exe", "piksel.exe")]),
            "linux",
        );
        assert!(result.unwrap_err().contains(".bin"));

        let result =
            validate_platform_exports(&exports(&[("./target/release/dytes", "dytes.bin")]), "arm");
        assert!(result.unwrap_err().contains(".arm"));

        let result = validate_platform_exports(
            &exports(&[("./target/release/piksel", "piksel.bin")]),
            "macos_x64",
        );
        assert!(result.unwrap_err().contains(".app"));
    }
}
