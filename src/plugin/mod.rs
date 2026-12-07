pub mod config_store;
pub mod discovery;
pub mod manifest;
pub mod protocol;
pub mod runner;

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::config::PluginSettings;
use crate::platform::clipboard::read_text as read_clipboard_text;
use crate::platform::plugin_runtime::current_os_name;
use crate::platform::secret::default_secrets_dir;

pub use config_store::{
    default_plugin_config_dir, default_plugin_data_dir, delete_plugin_config_and_secrets,
    load_plugin_settings_map, missing_required_settings, save_plugin_settings_map,
};
pub use discovery::{
    create_script_plugin, default_script_for_template, delete_plugin_dir, discover_plugins,
    discover_plugins_in_dirs, import_plugin_dir, primary_plugins_dir, resolve_plugin_dirs,
    suggest_plugin_id, NewPluginSpec, PluginDiscoveryResult, PluginLoadError, PluginTemplate,
};
pub use manifest::{
    validate_plugin_id, LoadedPlugin, PluginCapabilities, PluginManifest, PluginPermissions,
    PluginRuntimeConfig, PluginRuntimeMode, PluginSettingField, PluginSettingKind, PluginTrigger,
    SettingValue, PLUGIN_API_VERSION,
};
pub use protocol::{
    ButtonStyle, KvItem, PageBlock, PluginAction, PluginExecuteResponse, PluginNamedAction,
    PluginPageResponse, PluginQueryResponse, PluginRequest, PluginRequestContext,
    PluginRequestKind, PluginResultItem, SelectOption,
};
pub use runner::{
    launch_external_window, run_plugin_execute, run_plugin_json_cancellable,
    run_plugin_page_cancellable, run_plugin_query_cancellable,
};

#[derive(Debug, Clone)]
pub struct PluginRegistry {
    pub plugins: Vec<LoadedPlugin>,
    pub load_errors: Vec<PluginLoadError>,
    pub config_dir: PathBuf,
    pub secrets_dir: PathBuf,
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            load_errors: Vec::new(),
            config_dir: default_plugin_config_dir(),
            secrets_dir: default_secrets_dir(),
        }
    }
}

impl PluginRegistry {
    pub fn load(settings: &PluginSettings) -> Self {
        let mut registry = Self::default();
        registry.reload(settings);
        registry
    }

    pub fn reload(&mut self, settings: &PluginSettings) {
        let discovered = discover_plugins(settings);
        self.plugins = discovered.plugins;
        self.load_errors = discovered.errors;
    }

    pub fn find_by_id(&self, plugin_id: &str) -> Option<&LoadedPlugin> {
        self.plugins.iter().find(|plugin| plugin.id() == plugin_id)
    }

    pub fn pinned_plugins(&self, settings: &PluginSettings) -> Vec<&LoadedPlugin> {
        if !settings.enabled {
            return Vec::new();
        }
        let mut result = Vec::new();
        for pinned_id in &settings.pinned {
            if let Some(plugin) = self.find_by_id(pinned_id) {
                if plugin.enabled && plugin.manifest.capabilities.tile {
                    result.push(plugin);
                }
            }
        }
        result
    }

    pub fn match_keyword_query(
        &self,
        settings: &PluginSettings,
        raw_query: &str,
    ) -> Option<(&LoadedPlugin, String, String)> {
        if !settings.enabled {
            return None;
        }
        for plugin in &self.plugins {
            if let Some((keyword, argument)) = plugin.match_keyword_query(raw_query) {
                return Some((plugin, keyword, argument));
            }
        }
        None
    }

    pub fn matching_plugins(
        &self,
        settings: &PluginSettings,
        raw_query: &str,
        limit: usize,
    ) -> Vec<LoadedPlugin> {
        if !settings.enabled {
            return Vec::new();
        }
        let term = raw_query.trim().to_lowercase();
        if term.is_empty() {
            return Vec::new();
        }
        self.plugins
            .iter()
            .filter(|plugin| plugin.matches_search_term(&term))
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn load_settings_for(
        &self,
        plugin: &LoadedPlugin,
    ) -> Result<HashMap<String, serde_json::Value>> {
        load_plugin_settings_map(&plugin.manifest, &self.config_dir, &self.secrets_dir)
    }

    pub fn save_settings_for(
        &self,
        plugin: &LoadedPlugin,
        values: &HashMap<String, serde_json::Value>,
    ) -> Result<()> {
        save_plugin_settings_map(
            &plugin.manifest,
            values,
            &self.config_dir,
            &self.secrets_dir,
        )
    }

    pub fn build_request(
        &self,
        plugin: &LoadedPlugin,
        kind: PluginRequestKind,
    ) -> Result<PluginRequest> {
        let settings = self.load_settings_for(plugin)?;
        let missing = missing_required_settings(&plugin.manifest, &settings);
        if !missing.is_empty() {
            bail!(
                "插件「{}」缺少必填配置：{}",
                plugin.name(),
                missing.join("、")
            );
        }

        let data_dir = absolutize_path(&default_plugin_data_dir(plugin.id()));
        let _ = fs::create_dir_all(&data_dir);
        let plugin_dir = absolutize_path(&plugin.root_dir);

        let clipboard_text = if plugin.manifest.permissions.clipboard_read {
            read_clipboard_text().ok().flatten()
        } else {
            None
        };

        let context = PluginRequestContext {
            os: current_os_name().to_string(),
            plugin_dir: plugin_dir.display().to_string(),
            data_dir: data_dir.display().to_string(),
            clipboard_text,
        };

        Ok(PluginRequest::new(kind, settings, context))
    }
}

fn absolutize_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    fs::canonicalize(path)
        .or_else(|_| env::current_dir().map(|cwd| cwd.join(path)))
        .unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn registry_respects_pin_order_and_keyword_routing() {
        let dir = tempdir().unwrap();
        let make_plugin = |id: &str, name: &str, kw: &str| {
            create_script_plugin(
                dir.path(),
                &NewPluginSpec {
                    id: id.to_string(),
                    name: name.to_string(),
                    description: String::new(),
                    keywords: vec![kw.to_string()],
                    template: PluginTemplate::SearchShell,
                    enable_search: true,
                    enable_page: false,
                    enable_action: false,
                    keep_open_on_blur: false,
                    custom_script: None,
                },
            )
            .unwrap()
        };
        make_plugin("alpha", "Alpha", "al");
        make_plugin("beta", "Beta", "be");

        let settings = PluginSettings {
            enabled: true,
            dirs: vec![dir.path().display().to_string()],
            disabled: Vec::new(),
            pinned: vec!["beta".to_string(), "alpha".to_string()],
            default_timeout_ms: 5000,
        };

        let registry = PluginRegistry::load(&settings);
        let pinned_ids: Vec<&str> = registry
            .pinned_plugins(&settings)
            .into_iter()
            .map(LoadedPlugin::id)
            .collect();
        assert_eq!(pinned_ids, vec!["beta", "alpha"]);

        let (matched, kw, arg) = registry.match_keyword_query(&settings, "be hello").unwrap();
        assert_eq!(matched.id(), "beta");
        assert_eq!(kw, "be");
        assert_eq!(arg, "hello");

        let req = registry
            .build_request(matched, PluginRequestKind::Query)
            .unwrap();
        assert!(Path::new(&req.context.plugin_dir).is_absolute());
        assert!(Path::new(&req.context.data_dir).is_absolute());
    }
}
