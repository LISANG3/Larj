use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::desktop_entry::{parse_desktop_entry, DesktopEntry};
use crate::launcher::{split_exec_with_args, AppEntry};

pub fn desktop_entry_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
    ];
    if let Ok(home) = env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs
}

pub fn discover_apps() -> Result<Vec<DesktopEntry>> {
    discover_in_dirs(&desktop_entry_dirs())
}

pub fn discover_in_dirs(dirs: &[PathBuf]) -> Result<Vec<DesktopEntry>> {
    let mut apps = Vec::new();
    for dir in dirs {
        if !dir.exists() {
            continue;
        }
        for item in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let path = item?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let raw = match fs::read_to_string(&path) {
                Ok(raw) => raw,
                Err(err) => {
                    tracing::warn!(
                        "skipping unreadable desktop entry {}: {err}",
                        path.display()
                    );
                    continue;
                }
            };
            match parse_desktop_entry(&raw) {
                Ok(Some(entry)) => apps.push(entry),
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!("skipping invalid desktop entry {}: {err}", path.display());
                }
            }
        }
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok(apps)
}

pub fn launch_exec(exec: &str) -> Result<()> {
    launch_exec_with_args(exec, None)
}

pub fn launch_exec_with_args(exec: &str, args: Option<&str>) -> Result<()> {
    let home = env::var_os("HOME").map(PathBuf::from);
    match launch_plan(exec, args)? {
        LaunchPlan::Direct { program, args } => {
            let mut command = Command::new(&program);
            command.args(&args);
            if let Some(home) = &home {
                command.current_dir(home);
            }
            command
                .spawn()
                .with_context(|| format!("launch {program}"))?;
        }
        LaunchPlan::Shell { command } => {
            let shell = user_shell();
            let mut shell_command = Command::new(&shell);
            shell_command.arg(shell_command_flag(&shell)).arg(&command);
            if let Some(home) = &home {
                shell_command.current_dir(home);
            }
            shell_command
                .spawn()
                .with_context(|| format!("launch shell command {command} with {shell}"))?;
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum LaunchPlan {
    Direct { program: String, args: Vec<String> },
    Shell { command: String },
}

fn launch_plan(exec: &str, args: Option<&str>) -> Result<LaunchPlan> {
    let command = command_text_with_args(exec, args);
    if command.is_empty() {
        bail!("empty launch command");
    }

    if command_needs_shell(&command) {
        return Ok(LaunchPlan::Shell { command });
    }

    let parts = split_exec_with_args(exec, args)?;
    let Some((program, args)) = parts.split_first() else {
        bail!("empty launch command");
    };
    if !program_is_executable(program) {
        return Ok(LaunchPlan::Shell { command });
    }
    Ok(LaunchPlan::Direct {
        program: program.to_string(),
        args: args.to_vec(),
    })
}

fn command_text_with_args(exec: &str, args: Option<&str>) -> String {
    let exec = exec.trim();
    match args.map(str::trim).filter(|args| !args.is_empty()) {
        Some(args) if exec.is_empty() => args.to_string(),
        Some(args) => format!("{exec} {args}"),
        None => exec.to_string(),
    }
}

fn command_needs_shell(command: &str) -> bool {
    starts_with_env_assignment(command) || contains_shell_operator(command)
}

fn starts_with_env_assignment(command: &str) -> bool {
    let Some(token) = command.split_whitespace().next() else {
        return false;
    };
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn contains_shell_operator(command: &str) -> bool {
    let mut chars = command.char_indices().peekable();
    let mut quote = None;
    let mut escaped = false;
    let mut previous = None;

    while let Some((_, ch)) = chars.next() {
        let next = chars.peek().map(|(_, ch)| *ch);

        if escaped {
            escaped = false;
            previous = Some(ch);
            continue;
        }

        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                }
            }
            Some('"') => {
                if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                } else if ch == '`' || (ch == '$' && matches!(next, Some('(' | '{'))) {
                    return true;
                }
            }
            _ => {
                if ch == '\\' {
                    escaped = true;
                } else if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                } else if matches!(ch, '|' | ';' | '<' | '>' | '\n' | '\r' | '`')
                    || (ch == '$' && matches!(next, Some('(' | '{')))
                    || (ch == '&' && ampersand_is_operator(previous, next))
                {
                    return true;
                }
            }
        }
        previous = Some(ch);
    }

    false
}

fn ampersand_is_operator(previous: Option<char>, next: Option<char>) -> bool {
    previous.is_none_or(|ch| ch.is_whitespace() || ch == '>' || ch == '&')
        || next.is_none_or(|ch| ch.is_whitespace() || ch == '&')
}

fn program_is_executable(program: &str) -> bool {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return is_executable(candidate);
    }

    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var)
        .map(|dir| dir.join(program))
        .any(|path| is_executable(&path))
}

fn is_executable(path: &Path) -> bool {
    path.is_file()
        && fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

fn user_shell() -> String {
    env::var("SHELL")
        .ok()
        .map(|shell| shell.trim().to_string())
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "sh".to_string())
}

fn shell_command_flag(shell: &str) -> &'static str {
    match Path::new(shell).file_name().and_then(|name| name.to_str()) {
        Some("bash" | "fish" | "ksh" | "zsh") => "-lc",
        _ => "-c",
    }
}

pub fn launch_app_entry(app: &AppEntry) -> Result<()> {
    if app.is_folder {
        open_path(&app.exec)
    } else {
        launch_exec_with_args(&app.exec, app.args.as_deref())
    }
}

pub fn open_path(path: &str) -> Result<()> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .with_context(|| format!("open {path}"))?;
    Ok(())
}

/// 将 Linux 图标主题中的 SVG 光栅化为 PNG 字节，并按路径+修改时间缓存到磁盘，
/// 避免每次打开面板重复启动外部光栅化器。
pub fn rasterize_svg_to_png(path: &Path, size: u32) -> Option<Vec<u8>> {
    let size = size.clamp(16, 256);
    let cache_path = svg_cache_file(path, size);
    if let Some(cached) = cache_path
        .as_ref()
        .and_then(|cache| fs::read(cache).ok())
        .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
    {
        return Some(cached);
    }

    let png_bytes = run_rsvg_convert(path, size).or_else(|| run_resvg_cli(path, size))?;
    if let Some(cache) = cache_path {
        if let Some(parent) = cache.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = cache.with_extension("png.tmp");
        if fs::write(&tmp, &png_bytes).is_ok() {
            let _ = fs::rename(&tmp, &cache);
        }
    }
    Some(png_bytes)
}

fn run_rsvg_convert(path: &Path, size: u32) -> Option<Vec<u8>> {
    let dim = size.to_string();
    let output = Command::new("rsvg-convert")
        .args(["-a", "-w", &dim, "-h", &dim])
        .arg(path)
        .output()
        .ok()?;
    if output.status.success() && output.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(output.stdout)
    } else {
        None
    }
}

fn run_resvg_cli(path: &Path, size: u32) -> Option<Vec<u8>> {
    let dim = size.to_string();
    let tmp = env::temp_dir().join(format!(
        "larj-svg-{}-{}.png",
        std::process::id(),
        fnv1a64(path.to_string_lossy().as_bytes())
    ));
    let status = Command::new("resvg")
        .args(["-w", &dim, "-h", &dim])
        .arg(path)
        .arg(&tmp)
        .status()
        .ok()?;
    let bytes = if status.success() {
        fs::read(&tmp).ok()
    } else {
        None
    };
    let _ = fs::remove_file(&tmp);
    bytes.filter(|data| data.starts_with(b"\x89PNG\r\n\x1a\n"))
}

fn svg_cache_file(path: &Path, size: u32) -> Option<PathBuf> {
    let cache_root = env::var_os("XDG_CACHE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })?;
    let mtime = fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|ts| ts.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let hash = fnv1a64(path.to_string_lossy().as_bytes());
    Some(
        cache_root
            .join("larj")
            .join("icons")
            .join(format!("{hash:016x}_{mtime}_{size}.png")),
    )
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io;
    use std::thread;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    #[test]
    fn launch_exec_supports_shell_redirection_for_custom_commands() {
        let dir = tempdir().unwrap();
        let output = dir.path().join("launcher-output.txt");
        let command = format!("printf persistent > {}", output.display());

        launch_exec_with_args(&command, None).unwrap();

        let contents = wait_for_file_contents(&output);
        assert_eq!(contents, "persistent");
    }

    #[test]
    fn simple_launch_commands_stay_direct() {
        let plan = launch_plan("sh", Some("-c 'exit 0'")).unwrap();

        assert_eq!(
            plan,
            LaunchPlan::Direct {
                program: "sh".to_string(),
                args: vec!["-c".to_string(), "exit 0".to_string()],
            }
        );
    }

    #[test]
    fn background_redirection_commands_use_shell() {
        let command = "nohup /opt/frpc -c /opt/frpc.toml > /tmp/frpc.log 2>&1 &";
        let plan = launch_plan(command, None).unwrap();

        assert_eq!(
            plan,
            LaunchPlan::Shell {
                command: command.to_string(),
            }
        );
    }

    #[test]
    fn unresolved_plain_commands_use_shell() {
        let command = "larj-command-that-should-not-exist-7f4b7f";
        let plan = launch_plan(command, None).unwrap();

        assert_eq!(
            plan,
            LaunchPlan::Shell {
                command: command.to_string(),
            }
        );
    }

    #[test]
    fn fish_shell_uses_login_command_flag() {
        assert_eq!(shell_command_flag("/usr/bin/fish"), "-lc");
        assert_eq!(shell_command_flag("sh"), "-c");
    }

    #[test]
    fn rasterizes_minimal_svg_to_valid_png_when_tool_available() {
        let dir = tempdir().unwrap();
        let svg_path = dir.path().join("sample.svg");
        fs::write(
            &svg_path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#3b82f6"/></svg>"##,
        )
        .unwrap();

        if let Some(png) = rasterize_svg_to_png(&svg_path, 48) {
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            let decoded = image::load_from_memory(&png).unwrap();
            assert_eq!(decoded.width(), 48);
            assert_eq!(decoded.height(), 48);
        }
    }

    fn wait_for_file_contents(path: &std::path::Path) -> String {
        let started = Instant::now();
        loop {
            match fs::read_to_string(path) {
                Ok(contents) => return contents,
                Err(err)
                    if err.kind() == io::ErrorKind::NotFound
                        && started.elapsed() < Duration::from_secs(1) =>
                {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(err) => panic!("read {}: {err}", path.display()),
            }
        }
    }
}
