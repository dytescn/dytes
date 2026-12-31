//! `dytes update` 的离线 / 参数分支测试（空目录与缺清单场景，不触发网络）。

mod common;

use common::{assert_code, stderr, stdout, TestEnv};

#[test]
fn update_check_requires_manifest() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--check"]);
    assert_code(&out, 1);
    assert!(stderr(&out).contains("检查更新失败"));
}

#[test]
fn update_startup_requires_manifest() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--startup"]);
    assert_code(&out, 1);
    assert!(stderr(&out).contains("检查启动更新状态失败"));
}

#[test]
fn update_with_type_filter_requires_manifest() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--type", "sys"]);
    assert_code(&out, 1);
    assert!(stderr(&out).contains("更新失败"));
}

#[test]
fn update_offline_requires_manifest() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--offline"]);
    assert_code(&out, 1);
    assert!(stderr(&out).contains("更新失败"));
}

#[test]
fn update_help_succeeds() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--help"]);
    assert_code(&out, 0);
    let help = stdout(&out);
    assert!(help.contains("--callback"));
    assert!(help.contains("--callback-arg"));
}

fn wait_for_file(path: &std::path::Path, timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if path.is_file() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    path.is_file()
}

#[cfg(windows)]
fn callback_command(marker: &str) -> Vec<String> {
    vec![
        "cmd".into(),
        "--callback-arg".into(),
        "/C".into(),
        "--callback-arg".into(),
        format!("echo hello world> {marker}"),
    ]
}

#[cfg(not(windows))]
fn callback_command(marker: &str) -> Vec<String> {
    vec![
        "sh".into(),
        "--callback-arg".into(),
        "-c".into(),
        "--callback-arg".into(),
        format!("echo hello world > {marker}"),
    ]
}

#[test]
fn update_init_runs_callback_with_args_in_update_dir() {
    let env = TestEnv::new();
    let mut args = vec!["update".to_string(), "--init".to_string(), "--callback".into()];
    args.extend(callback_command("callback-marker.txt"));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = env.run(&refs);
    assert_code(&out, 0);

    let marker = env.root().join("callback-marker.txt");
    assert!(
        wait_for_file(&marker, std::time::Duration::from_secs(5)),
        "回调程序未生成标记文件: {}\nstdout:\n{}\nstderr:\n{}",
        marker.display(),
        stdout(&out),
        stderr(&out)
    );
    let text = std::fs::read_to_string(&marker).unwrap();
    assert!(text.contains("hello world"), "回调参数未正确传入: {text}");
}

#[test]
fn update_failure_does_not_run_callback() {
    let env = TestEnv::new();
    let mut args = vec!["update".to_string(), "--callback".into()];
    args.extend(callback_command("callback-marker.txt"));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = env.run(&refs);
    assert_code(&out, 1);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!env.root().join("callback-marker.txt").exists());
}

#[test]
fn update_check_rejects_callback() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--check", "--callback", "echo"]);
    assert_code(&out, 2);
    assert!(stderr(&out).contains("--callback"));
}

#[test]
fn update_callback_arg_accepts_hyphen_prefixed_value() {
    let env = TestEnv::new();
    // piksel 调用：`--callback-arg --restarted`，值以 `-` 开头必须能解析
    let out = env.run(&[
        "update",
        "--check",
        "--callback",
        "echo",
        "--callback-arg",
        "--restarted",
    ]);
    // --callback 与 --check 互斥，走到业务校验说明参数解析成功
    assert!(
        stderr(&out).contains("--callback 只能在执行更新时使用"),
        "stderr:\n{}",
        stderr(&out)
    );
}

#[test]
fn update_callback_arg_requires_callback() {
    let env = TestEnv::new();
    let out = env.run(&["update", "--init", "--callback-arg", "x"]);
    assert_code(&out, 2);
    assert!(stderr(&out).contains("--callback-arg"));
}
