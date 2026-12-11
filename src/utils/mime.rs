//! 上传对象的 Content-Type 推导。
//!
//! `dytes publish` 通过 S3 `PutObject` / `CreateMultipartUpload` 上传产物时，
//! 需要显式设置 Content-Type；否则又拍云会以 `application/octet-stream` 返回
//! CSS / 字体 / HTML，浏览器拒绝按预期解析（见 `docs/issues.md` I-30）。

use std::path::Path;

/// 按对象名的扩展名推导 Content-Type；未识别时返回 `None`。
///
/// 返回 `None` 表示调用方不应设置该字段，保持 S3 默认行为。
pub fn content_type_for(object_name: &str) -> Option<&'static str> {
    let extension = Path::new(object_name)
        .extension()
        .and_then(|value| value.to_str())?
        .to_ascii_lowercase();
    Some(match extension.as_str() {
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        _ => return None,
    })
}
