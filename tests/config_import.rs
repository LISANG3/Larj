use larj_rust::config::{SearchProviderPreference, WindowPlacement};
use larj_rust::config_import::import_from;

#[test]
fn imports_old_windows_apps_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("apps.json"),
        r#"
{
  "apps": [
    {
      "id": "wx",
      "name": "Weixin",
      "path": "D:/APP/Weixin/Weixin.exe",
      "icon_path": "",
      "args": "",
      "is_folder": false,
      "prefer_activate_existing": true,
      "usage_count": 42,
      "created_at": "2026-05-01T00:00:00",
      "last_used": "2026-05-02T00:00:00"
    },
    {
      "name": "Projects",
      "path": "D:/Projects",
      "icon_path": "folder",
      "args": "--select",
      "is_folder": true
    }
  ]
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        r#"
{
  "hotkey": {
    "trigger_key": "xbutton2",
    "fallback_keys": ["ctrl+space", "alt+space"],
    "enabled": false
  },
  "search": {
    "max_results": 25
  },
  "window": {
    "width": 1200,
    "height": 800,
    "follow_mouse": true,
    "hide_on_focus_loss": false
  }
}
"#,
    )
    .unwrap();

    let settings = import_from(dir.path()).unwrap();

    assert_eq!(settings.custom_apps.len(), 2);
    assert_eq!(settings.custom_apps[0].name, "Weixin");
    assert_eq!(settings.custom_apps[0].exec, "D:/APP/Weixin/Weixin.exe");
    assert_eq!(settings.custom_apps[0].icon, None);
    assert_eq!(settings.custom_apps[0].args, None);
    assert!(settings.custom_apps[0].prefer_activate_existing);
    assert_eq!(settings.custom_apps[1].icon.as_deref(), Some("folder"));
    assert_eq!(settings.custom_apps[1].args.as_deref(), Some("--select"));
    assert!(settings.custom_apps[1].is_folder);
    assert_eq!(settings.hotkey.trigger_key, "xbutton2");
    assert_eq!(
        settings.hotkey.fallback_keys,
        vec!["ctrl+space", "alt+space"]
    );
    assert!(!settings.hotkey.enabled);
    assert_eq!(settings.search.max_results, 25);
    assert_eq!(
        settings.search.provider_preference,
        SearchProviderPreference::Auto
    );
    assert_eq!(settings.window.placement, WindowPlacement::Mouse);

    let raw = toml::to_string_pretty(&settings).unwrap();
    assert!(!raw.contains("usage_count"));
    assert!(!raw.contains("created_at"));
    assert!(!raw.contains("last_used"));
    assert!(!raw.contains("id ="));
    assert!(!raw.contains("width ="));
    assert!(!raw.contains("height ="));
}

#[test]
fn missing_old_json_files_import_as_defaults() {
    let dir = tempfile::tempdir().unwrap();

    let settings = import_from(dir.path()).unwrap();

    assert!(settings.custom_apps.is_empty());
    assert_eq!(settings.hotkey.trigger_key, "xbutton2");
}
