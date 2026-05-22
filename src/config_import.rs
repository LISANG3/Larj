use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::config::{CustomApp, Settings, WindowPlacement};

pub fn import_from(path: &Path) -> Result<Settings> {
    let mut settings = Settings {
        custom_apps: import_apps(path)?,
        ..Default::default()
    };
    apply_old_settings(path, &mut settings)?;
    Ok(settings)
}

fn import_apps(path: &Path) -> Result<Vec<CustomApp>> {
    let apps_path = path.join("apps.json");
    if !apps_path.exists() {
        return Ok(Vec::new());
    }

    let raw = fs::read_to_string(&apps_path)
        .with_context(|| format!("read old apps from {}", apps_path.display()))?;
    let parsed: OldAppsJson = serde_json::from_str(&raw)
        .with_context(|| format!("parse old apps from {}", apps_path.display()))?;
    Ok(parsed
        .into_apps()
        .into_iter()
        .filter_map(OldApp::into_custom_app)
        .collect())
}

fn apply_old_settings(path: &Path, settings: &mut Settings) -> Result<()> {
    let settings_path = path.join("settings.json");
    if !settings_path.exists() {
        return Ok(());
    }

    let raw = fs::read_to_string(&settings_path)
        .with_context(|| format!("read old settings from {}", settings_path.display()))?;
    let old: OldSettings = serde_json::from_str(&raw)
        .with_context(|| format!("parse old settings from {}", settings_path.display()))?;

    if let Some(hotkey) = old.hotkey {
        if let Some(trigger_key) = non_empty_string(hotkey.trigger_key) {
            settings.hotkey.trigger_key = trigger_key;
        }
        if let Some(fallback_keys) = hotkey.fallback_keys {
            settings.hotkey.fallback_keys = fallback_keys
                .into_iter()
                .filter_map(|value| non_empty_string(Some(value)))
                .collect();
        }
        if let Some(enabled) = hotkey.enabled {
            settings.hotkey.enabled = enabled;
        }
    }

    if let Some(search) = old.search {
        if let Some(max_results) = search.max_results {
            settings.search.max_results = max_results;
        }
    }

    if old.window.and_then(|window| window.follow_mouse) == Some(true) {
        settings.window.placement = WindowPlacement::Mouse;
    }

    Ok(())
}

fn non_empty_string(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OldAppsJson {
    Object { apps: Vec<OldApp> },
    Array(Vec<OldApp>),
}

impl OldAppsJson {
    fn into_apps(self) -> Vec<OldApp> {
        match self {
            Self::Object { apps } | Self::Array(apps) => apps,
        }
    }
}

#[derive(Debug, Deserialize)]
struct OldApp {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "path")]
    exec: String,
    #[serde(default)]
    icon_path: Option<String>,
    #[serde(default)]
    args: Option<String>,
    #[serde(default)]
    is_folder: bool,
    #[serde(default)]
    prefer_activate_existing: bool,
}

impl OldApp {
    fn into_custom_app(self) -> Option<CustomApp> {
        let name = self.name.trim().to_string();
        let exec = self.exec.trim().to_string();
        if name.is_empty() || exec.is_empty() {
            return None;
        }

        Some(CustomApp {
            name,
            exec,
            icon: non_empty_string(self.icon_path),
            args: non_empty_string(self.args),
            is_folder: self.is_folder,
            prefer_activate_existing: self.prefer_activate_existing,
        })
    }
}

#[derive(Debug, Deserialize)]
struct OldSettings {
    hotkey: Option<OldHotkey>,
    search: Option<OldSearch>,
    window: Option<OldWindow>,
}

#[derive(Debug, Deserialize)]
struct OldHotkey {
    #[serde(alias = "trigger")]
    trigger_key: Option<String>,
    fallback_keys: Option<Vec<String>>,
    enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct OldSearch {
    max_results: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct OldWindow {
    follow_mouse: Option<bool>,
}
