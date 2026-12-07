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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    #[default]
    All,
    Files,
    Folders,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSettings {
    #[serde(default)]
    pub placement: WindowPlacement,
    #[serde(default)]
    pub compositor_integration: CompositorIntegration,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowPlacement {
    #[default]
    Auto,
    Center,
    Mouse,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompositorIntegration {
    #[default]
    Auto,
    None,
    Hyprland,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tile_order: Vec<String>,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        Self {
            columns: default_launcher_columns(),
            rows: default_launcher_rows(),
            tile_order: Vec::new(),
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
    #[serde(default = "default_clipboard_pinned")]
    pub pinned: bool,
    #[serde(default = "default_clipboard_max_items")]
    pub max_items: usize,
    #[serde(default = "default_clipboard_auto_paste")]
    pub auto_paste: bool,
}

impl Default for ClipboardSettings {
    fn default() -> Self {
        Self {
            enabled: default_clipboard_enabled(),
            pinned: default_clipboard_pinned(),
            max_items: default_clipboard_max_items(),
            auto_paste: default_clipboard_auto_paste(),
        }
    }
}

fn default_clipboard_enabled() -> bool {
    true
}

fn default_clipboard_pinned() -> bool {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    Light,
    GlassLight,
    Dark,
    GlassDark,
    Catppuccin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    #[default]
    Blue,
    Indigo,
    Emerald,
    Violet,
    Rose,
    Amber,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppearanceSettings {
    #[serde(default)]
    pub theme: ThemePreset,
    #[serde(default)]
    pub accent: AccentColor,
    #[serde(default = "default_appearance_opacity")]
    pub opacity: u8,
    #[serde(default = "default_appearance_corner_radius")]
    pub corner_radius: u8,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ThemePreset::Light,
            accent: AccentColor::Blue,
            opacity: default_appearance_opacity(),
            corner_radius: default_appearance_corner_radius(),
        }
    }
}

fn default_appearance_opacity() -> u8 {
    100
}

fn default_appearance_corner_radius() -> u8 {
    14
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartSettings {
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSettings {
    #[serde(default = "default_plugins_enabled")]
    pub enabled: bool,
    #[serde(default = "default_plugin_dirs")]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub disabled: Vec<String>,
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default = "default_plugin_timeout_ms")]
    pub default_timeout_ms: u64,
}

impl Default for PluginSettings {
    fn default() -> Self {
        Self {
            enabled: default_plugins_enabled(),
            dirs: default_plugin_dirs(),
            disabled: Vec::new(),
            pinned: Vec::new(),
            default_timeout_ms: default_plugin_timeout_ms(),
        }
    }
}

fn default_plugins_enabled() -> bool {
    true
}

pub fn default_plugin_dirs() -> Vec<String> {
    vec!["plugins".to_string()]
}

pub fn default_plugin_timeout_ms() -> u64 {
    5000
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
    pub appearance: AppearanceSettings,
    #[serde(default)]
    pub plugins: PluginSettings,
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
            appearance: AppearanceSettings::default(),
            plugins: PluginSettings::default(),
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

    #[test]
    fn appearance_settings_round_trip_and_default_for_existing_configs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut settings = Settings::default();
        settings.appearance.theme = ThemePreset::GlassDark;
        settings.appearance.accent = AccentColor::Violet;
        settings.appearance.opacity = 82;
        settings.appearance.corner_radius = 16;

        save_settings(&path, &settings).unwrap();
        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.appearance.theme, ThemePreset::GlassDark);
        assert_eq!(loaded.appearance.accent, AccentColor::Violet);
        assert_eq!(loaded.appearance.opacity, 82);
        assert_eq!(loaded.appearance.corner_radius, 16);
    }

    #[test]
    fn plugin_settings_round_trip_and_default_for_existing_configs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut settings = Settings::default();
        settings.plugins.enabled = false;
        settings.plugins.dirs = vec!["plugins".to_string(), "~/.config/larj/plugins".to_string()];
        settings.plugins.disabled = vec!["demo".to_string()];
        settings.plugins.pinned = vec!["quick_tools".to_string()];
        settings.plugins.default_timeout_ms = 8000;

        save_settings(&path, &settings).unwrap();
        let loaded = load_settings(&path).unwrap();

        assert!(!loaded.plugins.enabled);
        assert_eq!(
            loaded.plugins.dirs,
            vec!["plugins".to_string(), "~/.config/larj/plugins".to_string()]
        );
        assert_eq!(loaded.plugins.disabled, vec!["demo".to_string()]);
        assert_eq!(loaded.plugins.pinned, vec!["quick_tools".to_string()]);
        assert_eq!(loaded.plugins.default_timeout_ms, 8000);
    }

    #[test]
    fn glass_light_theme_tile_order_and_clipboard_pinned_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut settings = Settings::default();
        settings.appearance.theme = ThemePreset::GlassLight;
        settings.clipboard.pinned = false;
        settings.launcher.tile_order = vec![
            "plugin:screenshot".to_string(),
            "plugin:clipboard".to_string(),
            "app:kitty".to_string(),
        ];

        save_settings(&path, &settings).unwrap();
        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.appearance.theme, ThemePreset::GlassLight);
        assert!(!loaded.clipboard.pinned);
        assert_eq!(loaded.launcher.tile_order, settings.launcher.tile_order);
    }
}
