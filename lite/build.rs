use std::env;

fn main() {
    // Lite 构建标识：运行时据此选择 dytes-lite.exe，避免被完整版覆盖。
    println!("cargo:rustc-env=DYTES_EDITION=lite");

    let vars = [
        ("UPYUN_API_KEY", "DYTES_BUILTIN_UPYUN_API_KEY"),
        ("UPYUN_API_SECRET", "DYTES_BUILTIN_UPYUN_API_SECRET"),
        ("UPYUN_BUCKET", "DYTES_BUILTIN_UPYUN_BUCKET"),
        ("UPYUN_ENDPOINT", "DYTES_BUILTIN_UPYUN_ENDPOINT"),
    ];

    for (source, target) in vars {
        println!("cargo:rerun-if-env-changed={source}");
        if let Ok(value) = env::var(source) {
            let value = value.trim();
            if !value.is_empty() {
                println!("cargo:rustc-env={target}={value}");
            }
        }
    }
}
