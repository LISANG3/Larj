use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result};

pub fn current_os_name() -> &'static str {
    "windows"
}

pub fn select_runtime_command<'a>(
    default_command: &'a str,
    _linux_command: Option<&'a str>,
    windows_command: Option<&'a str>,
) -> &'a str {
    windows_command
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_command)
}

pub fn select_runtime_args<'a>(
    default_args: &'a [String],
    _linux_args: Option<&'a [String]>,
    windows_args: Option<&'a [String]>,
) -> &'a [String] {
    windows_args.unwrap_or(default_args)
}

pub fn python_command_name() -> &'static str {
    "python"
}

pub fn shell_script_runtime() -> (&'static str, Vec<&'static str>, &'static str) {
    (
        "powershell",
        vec![
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            "main.ps1",
        ],
        "main.ps1",
    )
}

pub fn make_script_executable(_path: &Path) -> Result<()> {
    Ok(())
}

pub fn spawn_plugin_command(program: &str, args: &[String], working_dir: &Path) -> Result<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .with_context(|| format!("spawn plugin process {program}"))
}

pub fn spawn_detached_plugin_command(
    program: &str,
    args: &[String],
    working_dir: &Path,
) -> Result<()> {
    Command::new(program)
        .args(args)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("spawn external plugin window {program}"))?;
    Ok(())
}
