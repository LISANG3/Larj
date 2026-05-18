use std::env;
use std::fs;
use std::path::PathBuf;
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
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(apps)
}

pub fn launch_exec(exec: &str) -> Result<()> {
    launch_exec_with_args(exec, None)
}

pub fn launch_exec_with_args(exec: &str, args: Option<&str>) -> Result<()> {
    let parts = split_exec_with_args(exec, args)?;
    let Some((program, args)) = parts.split_first() else {
        bail!("empty launch command");
    };
    Command::new(program)
        .args(args)
        .spawn()
        .with_context(|| format!("launch {program}"))?;
    Ok(())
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
