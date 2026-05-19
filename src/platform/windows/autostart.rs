use std::path::PathBuf;
use std::process::Command;

use anyhow::{bail, Context, Result};

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "LarjTrigger";

pub fn set_enabled(enabled: bool) -> Result<()> {
    if enabled {
        let value = trigger_exec_path().display().to_string();
        let status = Command::new("reg")
            .args(["add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d"])
            .arg(value)
            .args(["/f"])
            .status()
            .context("run reg add for Larj autostart")?;
        if !status.success() {
            bail!("reg add failed with status {status}");
        }
    } else {
        let status = Command::new("reg")
            .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
            .status()
            .context("run reg delete for Larj autostart")?;
        if !status.success() {
            return Ok(());
        }
    }
    Ok(())
}

pub fn is_enabled() -> Result<bool> {
    let status = Command::new("reg")
        .args(["query", RUN_KEY, "/v", VALUE_NAME])
        .status()
        .context("run reg query for Larj autostart")?;
    Ok(status.success())
}

fn trigger_exec_path() -> PathBuf {
    std::env::current_exe()
        .map(|path| path.with_file_name("larj-trigger.exe"))
        .unwrap_or_else(|_| PathBuf::from("larj-trigger.exe"))
}
