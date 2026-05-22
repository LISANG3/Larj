use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const AUTOSTART_FILE: &str = "larj-trigger.desktop";

pub fn set_enabled(enabled: bool) -> Result<()> {
    let path = autostart_file_path();
    if enabled {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create autostart dir {}", parent.display()))?;
        }
        fs::write(&path, desktop_entry_content(&trigger_exec_path()))
            .with_context(|| format!("write autostart entry {}", path.display()))?;
    } else {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("remove autostart entry {}", path.display()));
            }
        }
    }
    Ok(())
}

pub fn is_enabled() -> Result<bool> {
    Ok(autostart_file_path().exists())
}

fn autostart_file_path() -> PathBuf {
    config_home().join("autostart").join(AUTOSTART_FILE)
}

fn config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

fn trigger_exec_path() -> PathBuf {
    env::current_exe()
        .map(|path| path.with_file_name("larj-trigger"))
        .unwrap_or_else(|_| PathBuf::from("larj-trigger"))
}

fn desktop_entry_content(exec: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Larj Trigger\nExec={}\nHidden=false\nX-GNOME-Autostart-enabled=true\n",
        exec.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn set_enabled_writes_and_removes_desktop_entry() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let old_config_home = env::var_os("XDG_CONFIG_HOME");
        env::set_var("XDG_CONFIG_HOME", dir.path());

        set_enabled(true).unwrap();
        let entry = dir.path().join("autostart").join(AUTOSTART_FILE);
        let raw = fs::read_to_string(&entry).unwrap();
        assert!(raw.contains("Exec="));
        assert!(raw.contains("larj-trigger"));
        assert!(is_enabled().unwrap());

        set_enabled(false).unwrap();
        assert!(!entry.exists());
        assert!(!is_enabled().unwrap());

        restore_env("XDG_CONFIG_HOME", old_config_home);
    }

    fn restore_env(key: &str, old: Option<std::ffi::OsString>) {
        match old {
            Some(value) => env::set_var(key, value),
            None => env::remove_var(key),
        }
    }
}
