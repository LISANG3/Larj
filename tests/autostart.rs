#[cfg(target_os = "linux")]
mod linux {
    use std::sync::Mutex;

    use larj_rust::platform::autostart::{is_enabled, set_enabled};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn linux_autostart_writes_and_removes_desktop_file() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let old_config_home = std::env::var_os("XDG_CONFIG_HOME");
        std::env::set_var("XDG_CONFIG_HOME", dir.path());

        set_enabled(true).unwrap();
        let entry = dir.path().join("autostart/larj-trigger.desktop");
        let raw = std::fs::read_to_string(&entry).unwrap();
        assert!(raw.contains("Name=Larj Trigger"));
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
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}
