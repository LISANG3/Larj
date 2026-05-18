use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchProviderPreference {
    Auto,
    Plocate,
    Fd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    All,
    Files,
    Folders,
}

impl Default for SearchKind {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSettings {
    #[serde(default)]
    pub placement: WindowPlacement,
    #[serde(default)]
    pub compositor_integration: CompositorIntegration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowPlacement {
    Auto,
    Center,
    Mouse,
}

impl Default for WindowPlacement {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompositorIntegration {
    Auto,
    None,
    Hyprland,
}

impl Default for CompositorIntegration {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSettings {
    pub max_results: usize,
    pub provider_preference: SearchProviderPreference,
    pub fd_roots: Vec<String>,
    #[serde(default)]
    pub kind: SearchKind,
    #[serde(default = "default_include_hidden")]
    pub include_hidden: bool,
    #[serde(default)]
    pub match_file_name_only: bool,
    #[serde(default = "default_exclude_dirs")]
    pub exclude_dirs: Vec<String>,
    #[serde(default)]
    pub include_extensions: Vec<String>,
    #[serde(default)]
    pub exclude_extensions: Vec<String>,
}

fn default_include_hidden() -> bool {
    true
}

fn default_exclude_dirs() -> Vec<String> {
    vec![
        "node_modules".to_string(),
        "target".to_string(),
        ".git".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherSettings {
    #[serde(default = "default_launcher_columns")]
    pub columns: usize,
    #[serde(default = "default_launcher_rows")]
    pub rows: usize,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            columns: default_launcher_columns(),
            rows: default_launcher_rows(),
        }
    }
}

pub fn default_launcher_columns() -> usize {
    5
}

pub fn default_launcher_rows() -> usize {
    3
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardSettings {
    #[serde(default = "default_clipboard_enabled")]
    pub enabled: bool,
    #[serde(default = "default_clipboard_max_items")]
    pub max_items: usize,
    #[serde(default = "default_clipboard_auto_paste")]
    pub auto_paste: bool,
}

impl Default for ClipboardSettings {
    fn default() -> Self {
        Self {
            enabled: default_clipboard_enabled(),
            max_items: default_clipboard_max_items(),
            auto_paste: default_clipboard_auto_paste(),
        }
    }
}

fn default_clipboard_enabled() -> bool {
    true
}

fn default_clipboard_max_items() -> usize {
    30
}

fn default_clipboard_auto_paste() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySettings {
    #[serde(default = "default_hotkey_trigger_key")]
    pub trigger_key: String,
    #[serde(default = "default_hotkey_fallback_keys")]
    pub fallback_keys: Vec<String>,
    #[serde(default = "default_hotkey_enabled")]
    pub enabled: bool,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            trigger_key: default_hotkey_trigger_key(),
            fallback_keys: default_hotkey_fallback_keys(),
            enabled: default_hotkey_enabled(),
        }
    }
}

fn default_hotkey_trigger_key() -> String {
    "xbutton2".to_string()
}

fn default_hotkey_fallback_keys() -> Vec<String> {
    vec!["ctrl+space".to_string()]
}

fn default_hotkey_enabled() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartSettings {
    #[serde(default)]
    pub enabled: bool,
}

impl Default for AutostartSettings {
    fn default() -> Self {
        Self { enabled: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomApp {
    pub name: String,
    pub exec: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_folder: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub prefer_activate_existing: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub window: WindowSettings,
    pub search: SearchSettings,
    #[serde(default)]
    pub launcher: LauncherSettings,
    #[serde(default)]
    pub clipboard: ClipboardSettings,
    #[serde(default)]
    pub hotkey: HotkeySettings,
    #[serde(default)]
    pub autostart: AutostartSettings,
    #[serde(default)]
    pub custom_apps: Vec<CustomApp>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            window: WindowSettings {
                placement: WindowPlacement::Auto,
                compositor_integration: CompositorIntegration::Auto,
            },
            search: SearchSettings {
                max_results: 50,
                provider_preference: SearchProviderPreference::Auto,
                fd_roots: vec!["~".to_string()],
                kind: SearchKind::All,
                include_hidden: true,
                match_file_name_only: false,
                exclude_dirs: default_exclude_dirs(),
                include_extensions: Vec::new(),
                exclude_extensions: Vec::new(),
            },
            launcher: LauncherSettings::default(),
            clipboard: ClipboardSettings::default(),
            hotkey: HotkeySettings::default(),
            autostart: AutostartSettings::default(),
            custom_apps: Vec::new(),
        }
    }
}

pub fn default_settings_path() -> PathBuf {
    PathBuf::from("config/settings.toml")
}

pub fn load_settings(path: &Path) -> Result<Settings> {
    if !path.exists() {
        let settings = Settings::default();
        save_settings(path, &settings)?;
        return Ok(settings);
    }

    let raw = fs::read_to_string(path)
        .with_context(|| format!("read settings from {}", path.display()))?;
    toml::from_str(&raw).with_context(|| format!("parse settings from {}", path.display()))
}

pub fn save_settings(path: &Path, settings: &Settings) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create settings dir {}", parent.display()))?;
    }

    let tmp_path = path.with_extension("toml.tmp");
    let raw = toml::to_string_pretty(settings).context("serialize settings")?;
    {
        let mut file = fs::File::create(&tmp_path)
            .with_context(|| format!("create temp settings {}", tmp_path.display()))?;
        file.write_all(raw.as_bytes())
            .context("write settings temp file")?;
        file.sync_all().context("sync settings temp file")?;
    }
    fs::rename(&tmp_path, path).with_context(|| format!("replace settings {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn default_settings_include_linux_search_fallbacks() {
        let settings = Settings::default();
        assert_eq!(settings.window.placement, WindowPlacement::Auto);
        assert_eq!(
            settings.window.compositor_integration,
            CompositorIntegration::Auto
        );
        assert_eq!(settings.search.max_results, 50);
        assert_eq!(
            settings.search.provider_preference,
            SearchProviderPreference::Auto
        );
        assert!(settings.search.fd_roots.iter().any(|root| root == "~"));
        assert_eq!(settings.search.kind, SearchKind::All);
        assert!(settings.search.include_hidden);
        assert!(!settings.search.match_file_name_only);
        assert_eq!(
            settings.search.exclude_dirs,
            vec![
                "node_modules".to_string(),
                "target".to_string(),
                ".git".to_string()
            ]
        );
        assert!(settings.search.include_extensions.is_empty());
        assert!(settings.search.exclude_extensions.is_empty());
        assert_eq!(settings.launcher.columns, 5);
        assert_eq!(settings.launcher.rows, 3);
        assert!(settings.clipboard.enabled);
        assert_eq!(settings.clipboard.max_items, 30);
        assert!(settings.clipboard.auto_paste);
        assert_eq!(settings.hotkey.trigger_key, "xbutton2");
        assert_eq!(settings.hotkey.fallback_keys, vec!["ctrl+space"]);
        assert!(settings.hotkey.enabled);
        assert!(!settings.autostart.enabled);
        assert!(settings.custom_apps.is_empty());
    }

    #[test]
    fn serialized_settings_use_launcher_layout_and_hotkey_block() {
        let raw = toml::to_string_pretty(&Settings::default()).unwrap();

        assert!(raw.contains("[launcher]"));
        assert!(raw.contains("columns = 5"));
        assert!(raw.contains("rows = 3"));
        assert!(raw.contains("[clipboard]"));
        assert!(raw.contains("enabled = true"));
        assert!(raw.contains("auto_paste = true"));
        assert!(!raw.contains("width ="));
        assert!(!raw.contains("height ="));
        assert!(raw.contains("[hotkey]"));
        assert!(raw.contains("trigger_key = \"xbutton2\""));
        assert!(raw.contains("[autostart]"));
        assert!(raw.contains("enabled = false"));
    }

    #[test]
    fn save_then_load_round_trips_settings() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut settings = Settings::default();
        settings.launcher.columns = 6;
        settings.launcher.rows = 4;
        settings.search.max_results = 25;
        settings.search.kind = SearchKind::Files;
        settings.search.include_hidden = false;
        settings.search.match_file_name_only = true;
        settings.search.exclude_dirs = vec!["target".to_string(), ".git".to_string()];
        settings.search.include_extensions = vec!["rs".to_string(), "md".to_string()];
        settings.search.exclude_extensions = vec!["lock".to_string()];
        settings.custom_apps.push(CustomApp {
            name: "自定义终端".to_string(),
            exec: "kitty --single-instance".to_string(),
            icon: Some("kitty".to_string()),
            args: Some("--class larj".to_string()),
            is_folder: false,
            prefer_activate_existing: true,
        });
        settings.hotkey.trigger_key = "ctrl+space".to_string();
        settings.hotkey.fallback_keys = vec!["alt+space".to_string()];
        settings.hotkey.enabled = false;
        settings.autostart.enabled = true;

        save_settings(&path, &settings).unwrap();
        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.launcher.columns, 6);
        assert_eq!(loaded.launcher.rows, 4);
        assert_eq!(loaded.clipboard.max_items, 30);
        assert!(loaded.clipboard.auto_paste);
        assert_eq!(loaded.search.max_results, 25);
        assert_eq!(loaded.search.kind, SearchKind::Files);
        assert!(!loaded.search.include_hidden);
        assert!(loaded.search.match_file_name_only);
        assert_eq!(loaded.search.exclude_dirs, vec!["target", ".git"]);
        assert_eq!(loaded.search.include_extensions, vec!["rs", "md"]);
        assert_eq!(loaded.search.exclude_extensions, vec!["lock"]);
        assert_eq!(loaded.custom_apps.len(), 1);
        assert_eq!(loaded.custom_apps[0].name, "自定义终端");
        assert_eq!(loaded.custom_apps[0].exec, "kitty --single-instance");
        assert_eq!(loaded.custom_apps[0].icon.as_deref(), Some("kitty"));
        assert_eq!(loaded.custom_apps[0].args.as_deref(), Some("--class larj"));
        assert!(!loaded.custom_apps[0].is_folder);
        assert!(loaded.custom_apps[0].prefer_activate_existing);
        assert_eq!(loaded.hotkey.trigger_key, "ctrl+space");
        assert_eq!(loaded.hotkey.fallback_keys, vec!["alt+space"]);
        assert!(!loaded.hotkey.enabled);
        assert!(loaded.autostart.enabled);
    }

    #[test]
    fn missing_custom_apps_defaults_to_empty_for_existing_configs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"
[window]
width = 600
height = 400
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]

[hotkey]
trigger = "Ctrl+Space"
"#,
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.launcher, LauncherSettings::default());
        assert!(loaded.clipboard.enabled);
        assert!(loaded.custom_apps.is_empty());
    }

    #[test]
    fn missing_search_filter_fields_default_for_existing_configs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"
[window]
width = 600
height = 400
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]

[hotkey]
trigger = "Ctrl+Space"
"#,
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.launcher, LauncherSettings::default());
        assert_eq!(loaded.search.kind, SearchKind::All);
        assert!(loaded.search.include_hidden);
        assert!(!loaded.search.match_file_name_only);
        assert_eq!(
            loaded.search.exclude_dirs,
            vec!["node_modules", "target", ".git"]
        );
        assert!(loaded.search.include_extensions.is_empty());
        assert!(loaded.search.exclude_extensions.is_empty());
    }

    #[test]
    fn missing_shortcut_fields_default_for_existing_configs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"
[window]
width = 600
height = 400
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]

[hotkey]
trigger = "Ctrl+Space"

[[custom_apps]]
name = "终端"
exec = "kitty"
"#,
        )
        .unwrap();

        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.launcher, LauncherSettings::default());
        assert_eq!(loaded.custom_apps.len(), 1);
        assert_eq!(loaded.custom_apps[0].args, None);
        assert!(!loaded.custom_apps[0].is_folder);
        assert!(!loaded.custom_apps[0].prefer_activate_existing);
    }
}
