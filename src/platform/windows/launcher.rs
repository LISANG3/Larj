use std::path::PathBuf;

use anyhow::{anyhow, Result};

use crate::desktop_entry::DesktopEntry;
use crate::launcher::AppEntry;

pub fn desktop_entry_dirs() -> Vec<PathBuf> {
    Vec::new()
}

pub fn discover_apps() -> Result<Vec<DesktopEntry>> {
    Ok(Vec::new())
}

pub fn discover_in_dirs(_dirs: &[PathBuf]) -> Result<Vec<DesktopEntry>> {
    Ok(Vec::new())
}

pub fn launch_exec(_exec: &str) -> Result<()> {
    Err(anyhow!("Windows launcher: not implemented yet"))
}

pub fn launch_exec_with_args(_exec: &str, _args: Option<&str>) -> Result<()> {
    Err(anyhow!("Windows launcher: not implemented yet"))
}

pub fn launch_app_entry(_app: &AppEntry) -> Result<()> {
    Err(anyhow!("Windows launcher: not implemented yet"))
}

pub fn open_path(_path: &str) -> Result<()> {
    Err(anyhow!("Windows launcher: not implemented yet"))
}
