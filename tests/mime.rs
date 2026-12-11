//! `utils::mime` 的 Content-Type 映射（Issues I-30）。

use dytes::utils::mime::content_type_for;

#[test]
fn maps_web_and_font_assets() {
    assert_eq!(
        content_type_for("webs/icons/0.1.2/ic.css"),
        Some("text/css; charset=utf-8")
    );
    assert_eq!(
        content_type_for("ic.woff2"),
        Some("font/woff2")
    );
    assert_eq!(
        content_type_for("ic.json"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        content_type_for("index.html"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(
        content_type_for("videojs.min.js"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(content_type_for("logo.svg"), Some("image/svg+xml"));
    assert_eq!(content_type_for("logo.ico"), Some("image/x-icon"));
}

#[test]
fn extension_matching_is_case_insensitive() {
    assert_eq!(content_type_for("STYLE.CSS"), Some("text/css; charset=utf-8"));
    assert_eq!(content_type_for("FONT.WOFF2"), Some("font/woff2"));
}

#[test]
fn unknown_extension_keeps_s3_default() {
    assert_eq!(content_type_for("libary/info_lib.dll"), None);
    assert_eq!(content_type_for("app/piksel.exe"), None);
    assert_eq!(content_type_for("no-extension"), None);
}
