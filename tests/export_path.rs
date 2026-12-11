//! 导出目标的本地路径解析（Issues I-23）。

use std::path::Path;

use dytes::utils::export_path::resolve;

#[test]
fn keeps_nested_relative_path() {
    let target = resolve(Path::new("/app/web/videoplayer"), "assets/css/base.css");
    assert_eq!(
        target.path,
        Path::new("/app/web/videoplayer/assets/css/base.css")
    );
    assert_eq!(
        target.dir,
        Path::new("/app/web/videoplayer/assets/css")
    );
    assert_eq!(target.name, "base.css");
}

#[test]
fn plain_filename_stays_in_root() {
    let target = resolve(Path::new("/app/web/player"), "index.html");
    assert_eq!(target.path, Path::new("/app/web/player/index.html"));
    assert_eq!(target.dir, Path::new("/app/web/player"));
    assert_eq!(target.name, "index.html");
}

#[test]
fn handles_dot_segments_inside_exports() {
    let target = resolve(Path::new("/app"), "./assets/videojs.min.js");
    assert_eq!(target.path, Path::new("/app/assets/videojs.min.js"));
    assert_eq!(target.name, "videojs.min.js");
}
