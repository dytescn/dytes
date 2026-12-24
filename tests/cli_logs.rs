//! `dytes logs` 命令测试：校验目录收集、uuid 解析与 dry-run 输出（不访问网络）。

mod common;

use common::{assert_code, stderr, stdout, TestEnv};
use serde_json::json;

const PKG_UUID: &str = "11111111-2222-3333-4444-555555555555";

fn write_manifest(env: &TestEnv, uuid: Option<&str>) {
    let mut value = json!({
        "name": "demo",
        "version": "1.0.0",
        "type": "sys",
        "exports": {},
    });
    if let Some(uuid) = uuid {
        value["uuid"] = json!(uuid);
    }
    env.write_json("dytes.json", &value);
}

#[test]
fn dry_run_json_lists_text_files_and_target_key() {
    let env = TestEnv::new();
    write_manifest(&env, Some(PKG_UUID));
    env.write("logs/a.log", "alpha\n");
    env.write("logs/note.txt", "beta");
    env.write("logs/sub/readme.md", "# gamma");
    env.write("logs/image.png", "not-text");
    env.write("logs/binary.log", "bin\0data");
    env.write("logs/node_modules/dep.log", "skipped");
    env.write("logs/.hidden.log", "hidden");

    let out = env.run(&["logs", "logs", "--dry-run", "--json"]);
    assert_code(&out, 0);

    let value: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(value["uploaded"], false);
    assert_eq!(value["dry_run"], true);
    assert_eq!(value["uuid"], PKG_UUID);
    assert_eq!(
        value["files"],
        json!(["a.log", "note.txt", "sub/readme.md"])
    );
    assert!(value["bytes"].as_u64().unwrap() > 0);

    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let key = value["key"].as_str().unwrap();
    let parts: Vec<&str> = key.split('/').collect();
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0], "logs");
    assert_eq!(parts[1], date);
    assert_eq!(parts[2], PKG_UUID);
    assert!(parts[3].ends_with(".log"));
    let random = parts[3].trim_end_matches(".log");
    uuid::Uuid::parse_str(random).expect("随机文件名应为合法 UUID");
}

#[test]
fn dry_run_text_prints_files_and_target() {
    let env = TestEnv::new();
    write_manifest(&env, Some(PKG_UUID));
    env.write("logs/a.log", "alpha");

    let out = env.run(&["logs", "logs", "--dry-run"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    assert!(text.contains("[dry-run]"));
    assert!(text.contains("a.log"));
    assert!(text.contains(&format!(
        "logs/{}/{}",
        chrono::Local::now().format("%Y-%m-%d"),
        PKG_UUID
    )));
    assert!(text.contains(".log"));
}

#[test]
fn manifest_missing_or_without_uuid_is_config_error() {
    let env = TestEnv::new();
    env.write("logs/a.log", "alpha");

    let out = env.run(&["logs", "logs", "--dry-run"]);
    assert_code(&out, 3);
    assert!(stderr(&out).contains("dytes.json"));

    write_manifest(&env, None);
    let out = env.run(&["logs", "logs", "--dry-run"]);
    assert_code(&out, 3);
    assert!(stderr(&out).contains("uuid"));
}

#[test]
fn missing_directory_and_empty_logs_have_distinct_errors() {
    let env = TestEnv::new();
    write_manifest(&env, Some(PKG_UUID));

    let out = env.run(&["logs", "missing-dir", "--dry-run"]);
    assert_code(&out, 2);
    assert!(stderr(&out).contains("日志目录不存在"));

    env.write("logs/only-image.png", "not-text");
    let out = env.run(&["logs", "logs", "--dry-run"]);
    assert_code(&out, 1);
    assert!(stderr(&out).contains("没有可上传"));
}

#[test]
fn config_option_overrides_manifest_location() {
    let env = TestEnv::new();
    const OTHER_UUID: &str = "22222222-3333-4444-5555-666666666666";
    env.write_json(
        "other/package.json",
        &json!({ "name": "other", "version": "1.0.0", "type": "sys", "uuid": OTHER_UUID }),
    );
    env.write("logs/a.log", "alpha");

    let out = env.run(&[
        "logs",
        "logs",
        "--config",
        "other/package.json",
        "--dry-run",
        "--json",
    ]);
    assert_code(&out, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(value["uuid"], OTHER_UUID);
    assert!(value["key"]
        .as_str()
        .unwrap()
        .contains(&format!("/{OTHER_UUID}/")));
}

#[test]
fn default_directory_is_current_directory() {
    let env = TestEnv::new();
    write_manifest(&env, Some(PKG_UUID));
    env.write("app.log", "alpha");

    let out = env.run(&["logs", "--dry-run", "--json"]);
    assert_code(&out, 0);
    let value: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let files = value["files"].as_array().unwrap();
    assert!(files.iter().any(|item| item == "app.log"));
    assert!(files.iter().any(|item| item == "dytes.json"));
}
