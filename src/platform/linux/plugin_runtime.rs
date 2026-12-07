use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result};

pub fn current_os_name() -> &'static str {
    "linux"
}

pub fn select_runtime_command<'a>(
    default_command: &'a str,
    linux_command: Option<&'a str>,
    _windows_command: Option<&'a str>,
) -> &'a str {
    linux_command
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_command)
}

pub fn select_runtime_args<'a>(
    default_args: &'a [String],
    linux_args: Option<&'a [String]>,
    _windows_args: Option<&'a [String]>,
) -> &'a [String] {
    linux_args.unwrap_or(default_args)
}

pub fn python_command_name() -> &'static str {
    "python3"
}

pub fn shell_script_runtime() -> (&'static str, Vec<&'static str>, &'static str) {
    ("sh", vec!["main.sh"], "main.sh")
}

pub fn make_script_executable(path: &Path) -> Result<()> {
    let mut perms = fs::metadata(path)
        .with_context(|| format!("read script metadata {}", path.display()))?
        .permissions();
    perms.set_mode(perms.mode() | 0o755);
    fs::set_permissions(path, perms).with_context(|| format!("chmod +x {}", path.display()))
}

pub fn spawn_plugin_command(program: &str, args: &[String], working_dir: &Path) -> Result<Child> {
    Command::new(program)
        .args(args)
        .current_dir(working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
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
