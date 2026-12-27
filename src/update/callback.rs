//! 更新完成后的回调程序执行。
//!
//! 发起更新的程序（例如 Piksel）可以通过 `dytes update --callback <PROGRAM>
//! --callback-arg <ARG>` 注册回调；更新成功后 dytes 在工作目录下以原始参数
//! 启动该程序（不经 shell，参数保持原样），用于重新拉起新版本应用。

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// `--callback` / `--callback-arg` 解析后的回调配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackSpec {
    pub program: String,
    pub args: Vec<String>,
}

impl CallbackSpec {
    /// 校验并构造回调配置；未提供 `--callback` 时返回 `None`。
    pub fn from_cli(program: Option<String>, args: Vec<String>) -> std::result::Result<Option<Self>, String> {
        let Some(program) = program
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        else {
            if !args.is_empty() {
                return Err("--callback-arg 需要与 --callback 同时使用".to_string());
            }
            return Ok(None);
        };

        Ok(Some(Self { program, args }))
    }

    /// 解析回调程序：绝对路径保持不变；带路径分隔符的相对路径相对更新目录；
    /// 裸命令名优先命中更新目录中的同名文件，否则交给系统 `PATH` 查找。
    pub fn resolve_program(&self, dir: &Path) -> PathBuf {
        let raw = Path::new(&self.program);
        if raw.is_absolute() {
            return raw.to_path_buf();
        }
        let has_separator = raw.components().count() > 1;
        let candidate = dir.join(raw);
        if has_separator || candidate.is_file() {
            candidate
        } else {
            PathBuf::from(&self.program)
        }
    }

    /// 在更新目录下启动回调程序，不等待其退出。
    pub fn spawn(&self, dir: &Path) -> Result<u32> {
        let program = self.resolve_program(dir);
        let mut command = Command::new(&program);
        command.args(&self.args).current_dir(dir);
        let child = command.spawn().with_context(|| {
            format!(
                "启动回调程序失败: {} {}",
                program.display(),
                self.args.join(" ")
            )
        })?;
        println!(
            "已启动回调程序: {} {} (PID: {})",
            program.display(),
            self.args.join(" "),
            child.id()
        );
        Ok(child.id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_callback_and_args() {
        let spec = CallbackSpec::from_cli(
            Some("piksel.exe".into()),
            vec!["--restarted".into(), "arg with space".into()],
        )
        .unwrap()
        .unwrap();
        assert_eq!(spec.program, "piksel.exe");
        assert_eq!(spec.args, vec!["--restarted", "arg with space"]);
    }

    #[test]
    fn rejects_args_without_callback() {
        let error = CallbackSpec::from_cli(None, vec!["x".into()]).unwrap_err();
        assert!(error.contains("--callback-arg"));
    }

    #[test]
    fn resolves_relative_program_against_update_dir() {
        let dir = std::env::temp_dir().join(format!("dytes-callback-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let program = dir.join("piksel.exe");
        std::fs::write(&program, b"").unwrap();

        let spec = CallbackSpec::from_cli(Some("piksel.exe".into()), Vec::new())
            .unwrap()
            .unwrap();
        assert_eq!(spec.resolve_program(&dir), program);

        let nested = CallbackSpec::from_cli(Some("./bin/../piksel.exe".into()), Vec::new())
            .unwrap()
            .unwrap();
        assert!(nested.resolve_program(&dir).ends_with("piksel.exe"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
