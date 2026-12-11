use anyhow::{Context as AnyhowContext, Result};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use crate::update::env::get_app_dir;
use crate::update::script;

const PID_FILE: &str = "./run.pid";

/// cyctron 的候选文件名（发布产物按平台命名，安装器可能创建无后缀入口）。
const CYCTRON_CANDIDATES: [&str; 5] = [
    "cyctron",
    "cyctron.exe",
    "cyctron.bin",
    "cyctron.arm",
    "cyctron.app",
];

/// 指定目录是否存在 cyctron 可执行文件。
pub fn cyctron_available_in(dir: &Path) -> bool {
    CYCTRON_CANDIDATES
        .iter()
        .any(|name| dir.join(name).is_file())
}

/// 当前目录是否存在 cyctron 可执行文件。
pub fn cyctron_available() -> bool {
    cyctron_available_in(Path::new("."))
}

/// 检测 cyctron.exe 是否运行（若 PID 文件存在但进程已死，则清理文件并返回 false）
pub fn is_cyctron_running() -> bool {
    let pid_path = Path::new(PID_FILE);
    if !pid_path.exists() {
        return false;
    }

    let content = match fs::read_to_string(PID_FILE) {
        Ok(c) => c,
        Err(_) => {
            let _ = fs::remove_file(PID_FILE);
            return false;
        }
    };

    let pid: u32 = match content.trim().parse() {
        Ok(p) => p,
        Err(_) => {
            let _ = fs::remove_file(PID_FILE);
            return false;
        }
    };

    let alive = is_process_alive(pid);
    if !alive {
        let _ = fs::remove_file(PID_FILE);
    }
    alive
}

/// 检测进程是否存活
fn is_process_alive(pid: u32) -> bool {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, 0) == 0
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 || handle == INVALID_HANDLE_VALUE {
            false
        } else {
            let _ = CloseHandle(handle);
            true
        }
    }
}

/// 停止 cyctron.exe（公共导出）
pub fn stop_cyctron() -> Result<()> {
    if !is_cyctron_running() {
        println!("  cyctron.exe 未运行");
        let _ = fs::remove_file(PID_FILE);
        return Ok(());
    }

    let content = fs::read_to_string(PID_FILE)?;
    let pid: u32 = content.trim().parse()?;

    #[cfg(windows)]
    {
        let output = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output()?;

        if output.status.success() {
            println!("  cyctron.exe (PID: {}) 已停止", pid);
            let _ = fs::remove_file(PID_FILE);
            Ok(())
        } else {
            let err_msg = String::from_utf8_lossy(&output.stderr);
            Err(anyhow::anyhow!("停止 cyctron.exe 失败: {}", err_msg))
        }
    }

    #[cfg(unix)]
    {
        unsafe {
            if libc::kill(pid as i32, libc::SIGTERM) == 0 {
                println!("  cyctron.exe (PID: {}) 已停止", pid);
                let _ = fs::remove_file(PID_FILE);
                Ok(())
            } else {
                Err(anyhow::anyhow!("停止 cyctron.exe 失败"))
            }
        }
    }
}

/// 等待本机端口就绪（cyctron 启动后 setup 请求需要服务已监听）
fn wait_for_port(port: u16, timeout: Duration) -> bool {
    let address = format!("127.0.0.1:{port}");
    let deadline = std::time::Instant::now() + timeout;

    while std::time::Instant::now() < deadline {
        if std::net::TcpStream::connect_timeout(
            &address.parse().expect("invalid address"),
            Duration::from_millis(500),
        )
        .is_ok()
        {
            return true;
        }
        thread::sleep(Duration::from_millis(200));
    }

    false
}

/// 启动 cyctron（公共导出）。
pub fn start_cyctron() -> Result<()> {
    // 发布产物按平台命名（cyctron.bin / cyctron.arm / cyctron.app）；安装器会创建
    // 无后缀的 `cyctron` 命令入口。这里按优先级回退，兼容旧安装。
    let candidates = [
        "./cyctron",
        "./cyctron.exe",
        "./cyctron.bin",
        "./cyctron.arm",
        "./cyctron.app",
    ];
    let exe = candidates
        .iter()
        .copied()
        .find(|path| Path::new(path).is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "未找到 cyctron（cyctron / cyctron.exe / cyctron.bin / cyctron.arm / cyctron.app）"
            )
        })?;
    let exe_name = Path::new(exe)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(exe);
    if is_cyctron_running() {
        println!("  {exe_name} 已在运行");
        return Ok(());
    }

    println!("  启动: {}", exe);

    // 兼容旧安装：0.1.14 之前下载的 core 产物可能是 0644。
    #[cfg(unix)]
    if Path::new(exe).exists() {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(exe) {
            let mut permissions = metadata.permissions();
            if permissions.mode() & 0o111 == 0 {
                permissions.set_mode(0o755);
                let _ = fs::set_permissions(exe, permissions);
                println!("  已设置执行位: {}", exe);
            }
        }
    }

    let child = Command::new(exe)
        .arg("start")
        .spawn()
        .with_context(|| format!("启动 {exe_name} 失败"))?;

    thread::sleep(Duration::from_millis(500));
    if wait_for_port(44944, Duration::from_secs(30)) {
        println!("  cyctron 端口 44944 已就绪");
    } else {
        println!("  警告: 等待 cyctron 端口 44944 超时");
    }

    #[cfg(windows)]
    let pid = child.id();

    #[cfg(unix)]
    let pid = child.id();

    fs::write(PID_FILE, pid.to_string())?;
    println!("  {exe_name} (PID: {}) 已启动", pid);

    Ok(())
}

/// 执行单个 init 脚本（读取 setup.json 并通过 FFI 执行）
async fn execute_init_script(script_path: &str) -> Result<()> {
    println!("  执行初始化脚本: {}", script_path);

    if !script_path.to_ascii_lowercase().ends_with(".json") {
        anyhow::bail!("不再支持 JS/TS init 脚本，请改用 setup.json: {script_path}");
    }

    let requests = script::load(script_path)?;
    if requests.is_empty() {
        anyhow::bail!("JSON init 没有请求: {script_path}");
    }

    println!("  读取到 {} 个 FFI 请求", requests.len());
    let app_dir = get_app_dir();
    script::execute(Path::new(&app_dir), &requests)?;
    println!("  init 脚本执行成功（JSON）");
    Ok(())
}

/// 执行单个包内的所有 init 脚本（不管理 cyctron 生命周期，需外部保证 cyctron 已启动）
pub async fn setup_webs_init(web_dir: &str, init_scripts: &[String]) -> Result<()> {
    if init_scripts.is_empty() {
        println!("  没有 init 脚本需要执行");
        return Ok(());
    }

    let mut has_error = false;
    for script in init_scripts {
        let clean_script = script.trim_start_matches("./");
        let script_path = Path::new(web_dir).join(clean_script);

        if script_path.exists() {
            if let Err(e) = execute_init_script(script_path.to_str().unwrap_or(script)).await {
                eprintln!("  执行 init 脚本 {} 失败: {}", script, e);
                has_error = true;
            }
        } else {
            eprintln!("  init 脚本不存在: {}", script_path.display());
            has_error = true;
        }
    }

    if has_error {
        Err(anyhow::anyhow!("部分脚本执行失败"))
    } else {
        Ok(())
    }
}

/// 批量执行所有 Web 包的 init 脚本（统一管理 cyctron 生命周期）
pub async fn run_all_init_scripts(scripts_list: Vec<(String, Vec<String>)>) -> Result<()> {
    if scripts_list.is_empty() {
        println!("  没有需要执行的 init 脚本");
        return Ok(());
    }

    println!(
        "  检测到 {} 个 Web 包需要执行 init 脚本，统一处理...",
        scripts_list.len()
    );

    // 1. 启动 cyctron
    start_cyctron()?;

    // 2. 依次执行每个包的所有脚本
    let mut overall_error = false;
    for (web_dir, init_scripts) in scripts_list {
        println!("  执行包: {}", web_dir);
        if let Err(e) = setup_webs_init(&web_dir, &init_scripts).await {
            eprintln!("  包 {} 的脚本执行失败: {}", web_dir, e);
            overall_error = true;
        }
    }

    // 3. 统一关闭 cyctron（并删除 PID 文件）
    println!("  关闭 cyctron.exe...");
    if let Err(e) = stop_cyctron() {
        eprintln!("  关闭 cyctron.exe 失败: {}", e);
        let _ = fs::remove_file(PID_FILE);
    }

    if overall_error {
        Err(anyhow::anyhow!("部分包的 init 脚本执行失败"))
    } else {
        println!("  所有 init 脚本执行完成");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cyctron_candidates() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!cyctron_available_in(dir.path()));
        std::fs::write(dir.path().join("cyctron.bin"), b"x").unwrap();
        assert!(cyctron_available_in(dir.path()));
    }
}
