use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::platform::plugin_runtime::{select_runtime_args, select_runtime_command};

pub const PLUGIN_API_VERSION: u32 = 1;
pub const MAX_PLUGIN_ID_LEN: usize = 48;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginRuntimeMode {
    #[default]
    Oneshot,
    ExternalWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRuntimeConfig {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux_args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_args: Option<Vec<String>>,
    #[serde(default)]
    pub mode: PluginRuntimeMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCapabilities {
    #[serde(default)]
    pub search: bool,
    #[serde(default)]
    pub page: bool,
    #[serde(default = "default_tile_capability")]
    pub tile: bool,
    #[serde(default)]
    pub action: bool,
    #[serde(default)]
    pub keep_open_on_blur: bool,
}

fn default_tile_capability() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginTrigger {
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub global_search: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debounce_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPermissions {
    #[serde(default)]
    pub clipboard_read: bool,
    #[serde(default)]
    pub clipboard_write: bool,
    #[serde(default)]
    pub open_path: bool,
    #[serde(default)]
    pub launch_exec: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSettingKind {
    #[default]
    String,
    Secret,
    Bool,
    Int,
    Select,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    String(String),
}

impl SettingValue {
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Bool(v) => serde_json::Value::Bool(*v),
            Self::Int(v) => serde_json::Value::Number((*v).into()),
            Self::String(v) => serde_json::Value::String(v.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSettingField {
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kind: PluginSettingKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<SettingValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub runtime: PluginRuntimeConfig,
    #[serde(default)]
    pub capabilities: PluginCapabilities,
    #[serde(default)]
    pub trigger: PluginTrigger,
    #[serde(default)]
    pub permissions: PluginPermissions,
    #[serde(default)]
    pub settings: Vec<PluginSettingField>,
}

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}

fn default_version() -> String {
    "0.1.0".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub root_dir: PathBuf,
    pub resolved_icon: Option<String>,
    pub enabled: bool,
    pub pinned: bool,
}

pub fn validate_plugin_id(id: &str) -> Result<()> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        bail!("插件 ID 不能为空");
    }
    if trimmed.len() > MAX_PLUGIN_ID_LEN {
        bail!("插件 ID 长度不能超过 {MAX_PLUGIN_ID_LEN} 个字符");
    }
    if trimmed != id {
        bail!("插件 ID 不能包含首尾空白");
    }
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        bail!("插件 ID 不能为空");
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        bail!("插件 ID 必须以小写字母或数字开头");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        bail!("插件 ID 只能包含小写字母、数字、下划线和连字符");
    }
    Ok(())
}

impl PluginManifest {
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let raw =
            fs::read_to_string(path).with_context(|| format!("读取插件清单 {}", path.display()))?;
        Self::parse_and_validate(&raw).with_context(|| format!("解析插件清单 {}", path.display()))
    }

    pub fn parse_and_validate(raw: &str) -> Result<Self> {
        let mut manifest: Self = toml::from_str(raw).context("TOML 格式错误")?;
        manifest.normalize_and_validate()?;
        Ok(manifest)
    }

    pub fn normalize_and_validate(&mut self) -> Result<()> {
        if self.api_version != PLUGIN_API_VERSION {
            bail!(
                "不支持的插件 API 版本 {}（当前支持版本 {}）",
                self.api_version,
                PLUGIN_API_VERSION
            );
        }

        validate_plugin_id(&self.id)?;

        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            bail!("插件名称不能为空");
        }
        self.version = self.version.trim().to_string();
        if self.version.is_empty() {
            self.version = default_version();
        }
        self.author = self.author.trim().to_string();
        self.description = self.description.trim().to_string();

        let has_command = !self.runtime.command.trim().is_empty()
            || self
                .runtime
                .linux_command
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            || self
                .runtime
                .windows_command
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty());
        if !has_command {
            bail!("runtime.command 不能为空");
        }

        let mut normalized_keywords = Vec::new();
        let mut seen_keywords = HashSet::new();
        for kw in &self.trigger.keywords {
            let clean = kw.trim().to_lowercase();
            if clean.is_empty() {
                continue;
            }
            if clean.chars().any(char::is_whitespace) {
                bail!("触发关键词 '{clean}' 不能包含空白字符");
            }
            if seen_keywords.insert(clean.clone()) {
                normalized_keywords.push(clean);
            }
        }
        self.trigger.keywords = normalized_keywords;

        let mut seen_keys = HashSet::new();
        for field in &mut self.settings {
            field.key = field.key.trim().to_string();
            if field.key.is_empty() {
                bail!("配置项 key 不能为空");
            }
            if !seen_keys.insert(field.key.clone()) {
                bail!("配置项 key '{}' 重复", field.key);
            }
            field.label = field.label.trim().to_string();
            if field.label.is_empty() {
                field.label = field.key.clone();
            }
            if field.kind == PluginSettingKind::Select && field.options.is_empty() {
                bail!("下拉配置项 '{}' 至少需要一个 options 选项", field.key);
            }
        }

        Ok(())
    }

    pub fn capability_labels(&self) -> Vec<&'static str> {
        let mut labels = Vec::new();
        if self.capabilities.search {
            labels.push("搜索");
        }
        if self.capabilities.page {
            labels.push("交互页");
        }
        if self.capabilities.action {
            labels.push("动作");
        }
        if self.runtime.mode == PluginRuntimeMode::ExternalWindow {
            labels.push("独立窗口");
        }
        labels
    }
}

impl LoadedPlugin {
    pub fn from_manifest(
        manifest: PluginManifest,
        root_dir: PathBuf,
        enabled: bool,
        pinned: bool,
    ) -> Self {
        let resolved_icon = resolve_manifest_icon(&root_dir, manifest.icon.as_deref());
        Self {
            manifest,
            root_dir,
            resolved_icon,
            enabled,
            pinned,
        }
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    pub fn effective_command_and_args(&self) -> Result<(String, Vec<String>)> {
        let command = select_runtime_command(
            &self.manifest.runtime.command,
            self.manifest.runtime.linux_command.as_deref(),
            self.manifest.runtime.windows_command.as_deref(),
        )
        .trim();
        if command.is_empty() {
            bail!("插件 {} 未配置当前平台可执行命令", self.manifest.id);
        }
        let args = select_runtime_args(
            &self.manifest.runtime.args,
            self.manifest.runtime.linux_args.as_deref(),
            self.manifest.runtime.windows_args.as_deref(),
        );
        Ok((command.to_string(), args.to_vec()))
    }

    pub fn effective_timeout_ms(&self, default_timeout_ms: u64) -> u64 {
        self.manifest
            .runtime
            .timeout_ms
            .unwrap_or(default_timeout_ms)
            .clamp(500, 120_000)
    }

    pub fn primary_keyword(&self) -> Option<&str> {
        self.manifest.trigger.keywords.first().map(String::as_str)
    }

    /// 匹配形如 `<kw> <query>`、`<kw> ` 或单符号触发词（如 `=1+2`）。
    pub fn match_keyword_query(&self, raw_query: &str) -> Option<(String, String)> {
        if !self.enabled || !self.manifest.capabilities.search {
            return None;
        }
        let trimmed_start = raw_query.trim_start();
        if trimmed_start.is_empty() {
            return None;
        }
        let lower = trimmed_start.to_lowercase();

        for kw in &self.manifest.trigger.keywords {
            if !lower.starts_with(kw) {
                continue;
            }
            let rest = &trimmed_start[kw.len()..];
            if rest.is_empty() {
                continue;
            }
            let first_rest = rest.chars().next()?;
            if first_rest.is_whitespace() {
                return Some((kw.clone(), rest.trim().to_string()));
            }
            let is_symbol_prefix =
                kw.chars().count() == 1 && kw.chars().all(|c| !c.is_alphanumeric());
            if is_symbol_prefix {
                return Some((kw.clone(), rest.trim().to_string()));
            }
        }
        None
    }

    pub fn matches_search_term(&self, term_lower: &str) -> bool {
        if !self.enabled || term_lower.is_empty() {
            return false;
        }
        self.manifest.name.to_lowercase().contains(term_lower)
            || self.manifest.id.to_lowercase().contains(term_lower)
            || self
                .manifest
                .description
                .to_lowercase()
                .contains(term_lower)
            || self
                .manifest
                .trigger
                .keywords
                .iter()
                .any(|kw| kw.contains(term_lower))
    }
}

fn resolve_manifest_icon(root_dir: &Path, icon: Option<&str>) -> Option<String> {
    let icon = icon?.trim();
    if icon.is_empty() {
        return None;
    }
    let path = Path::new(icon);
    if path.is_absolute() {
        return Some(icon.to_string());
    }
    let local_candidate = root_dir.join(path);
    if local_candidate.is_file() {
        return Some(local_candidate.display().to_string());
    }
    Some(icon.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_MANIFEST: &str = r#"
api_version = 1
id = "quick_calc"
name = "计算器"
version = "1.0.0"
author = "Larj"
description = "快速数学计算"

[runtime]
command = "python3"
args = ["main.py"]
timeout_ms = 3000

[capabilities]
search = true
page = true
tile = true

[trigger]
keywords = ["=", "calc"]

[[settings]]
key = "precision"
label = "小数位数"
kind = "int"
default = 4
min = 0
max = 12
"#;

    #[test]
    fn parses_valid_manifest_and_matches_keywords() {
        let manifest = PluginManifest::parse_and_validate(SAMPLE_MANIFEST).unwrap();
        let plugin = LoadedPlugin::from_manifest(manifest, PathBuf::from("/tmp/demo"), true, false);

        assert_eq!(
            plugin.match_keyword_query("calc 1+2"),
            Some(("calc".to_string(), "1+2".to_string()))
        );
        assert_eq!(
            plugin.match_keyword_query("CALC "),
            Some(("calc".to_string(), String::new()))
        );
        assert_eq!(plugin.match_keyword_query("calculator"), None);
        assert_eq!(
            plugin.match_keyword_query("=2*3"),
            Some(("=".to_string(), "2*3".to_string()))
        );
        assert_eq!(
            plugin.match_keyword_query("= 2*3"),
            Some(("=".to_string(), "2*3".to_string()))
        );
    }

    #[test]
    fn rejects_invalid_plugin_ids_and_unsupported_api_versions() {
        assert!(validate_plugin_id("../evil").is_err());
        assert!(validate_plugin_id("UpperCase").is_err());
        assert!(validate_plugin_id("bad space").is_err());
        assert!(validate_plugin_id("valid_plugin-1").is_ok());

        let bad_version = SAMPLE_MANIFEST.replace("api_version = 1", "api_version = 99");
        assert!(PluginManifest::parse_and_validate(&bad_version).is_err());
    }
}
