use std::path::{Path, PathBuf};

#[cfg(windows)]
use anyhow::bail;
use anyhow::{anyhow, Result};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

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

pub fn launch_exec(exec: &str) -> Result<()> {
    launch_exec_with_args(exec, None)
}

pub fn launch_exec_with_args(exec: &str, args: Option<&str>) -> Result<()> {
    shell_execute(exec, args)
}

pub fn launch_app_entry(app: &AppEntry) -> Result<()> {
    if app.is_folder {
        open_path(&app.exec)
    } else {
        launch_exec_with_args(&app.exec, app.args.as_deref())
    }
}

pub fn open_path(path: &str) -> Result<()> {
    shell_execute(path, None)
}

pub fn rasterize_svg_to_png(_path: &Path, _size: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
fn shell_execute(file: &str, args: Option<&str>) -> Result<()> {
    let file = file.trim();
    if file.is_empty() {
        bail!("empty launch path");
    }

    let operation = utf16_null("open");
    let file = utf16_null(file);
    let args = args
        .map(str::trim)
        .filter(|args| !args.is_empty())
        .map(utf16_null);
    let args = args
        .as_ref()
        .map(|args| PCWSTR(args.as_ptr()))
        .unwrap_or(PCWSTR(std::ptr::null()));

    let result = unsafe {
        ShellExecuteW(
            HWND(0),
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            args,
            PCWSTR(std::ptr::null()),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        bail!("ShellExecuteW failed with code {}", result.0 as isize);
    }
    Ok(())
}

#[cfg(not(windows))]
fn shell_execute(_file: &str, _args: Option<&str>) -> Result<()> {
    Err(anyhow!("Windows launcher is only available on Windows"))
}

#[cfg(windows)]
fn utf16_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
