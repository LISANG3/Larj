use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::platform::secret::{delete_plugin_secrets, load_plugin_secrets, save_plugin_secrets};
use crate::plugin::manifest::{PluginManifest, PluginSettingKind, SettingValue};

pub fn default_plugin_config_dir() -> PathBuf {
    PathBuf::from("config/plugins")
}

pub fn default_plugin_data_dir(plugin_id: &str) -> PathBuf {
    PathBuf::from("config/plugin_data").join(plugin_id)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredPlainConfig {
    #[serde(flatten)]
    values: BTreeMap<String, SettingValue>,
}

pub fn load_plugin_settings_map(
    manifest: &PluginManifest,
    config_dir: &Path,
    secrets_dir: &Path,
) -> Result<HashMap<String, serde_json::Value>> {
    let mut resolved = HashMap::new();
    for field in &manifest.settings {
        let default_json = match &field.default {
            Some(value) => value.to_json(),
            None => match field.kind {
                PluginSettingKind::Bool => serde_json::Value::Bool(false),
                PluginSettingKind::Int => serde_json::Value::Number(0.into()),
                PluginSettingKind::Select => {
                    serde_json::Value::String(field.options.first().cloned().unwrap_or_default())
                }
                PluginSettingKind::String | PluginSettingKind::Secret => {
                    serde_json::Value::String(String::new())
                }
            },
        };
        resolved.insert(field.key.clone(), default_json);
    }

    let plain_path = plain_config_path(config_dir, &manifest.id);
    if plain_path.exists() {
        let raw = fs::read_to_string(&plain_path)
            .with_context(|| format!("读取插件配置 {}", plain_path.display()))?;
        let stored: StoredPlainConfig = toml::from_str(&raw)
            .with_context(|| format!("解析插件配置 {}", plain_path.display()))?;
        for (key, value) in stored.values {
            resolved.insert(key, value.to_json());
        }
    }

    let has_secrets = manifest
        .settings
        .iter()
        .any(|field| field.kind == PluginSettingKind::Secret);
    if has_secrets {
        let secrets = load_plugin_secrets(secrets_dir, &manifest.id)?;
        for (key, value) in secrets {
            resolved.insert(key, serde_json::Value::String(value));
        }
    }

    Ok(resolved)
}

pub fn save_plugin_settings_map(
    manifest: &PluginManifest,
    values: &HashMap<String, serde_json::Value>,
    config_dir: &Path,
    secrets_dir: &Path,
) -> Result<()> {
    let mut plain = BTreeMap::new();
    let mut secrets = BTreeMap::new();

    for field in &manifest.settings {
        let Some(raw) = values.get(&field.key) else {
            continue;
        };
        match field.kind {
            PluginSettingKind::Secret => {
                let text = raw.as_str().unwrap_or_default().to_string();
                if !text.is_empty() {
                    secrets.insert(field.key.clone(), text);
                }
            }
            PluginSettingKind::Bool => {
                plain.insert(
                    field.key.clone(),
                    SettingValue::Bool(raw.as_bool().unwrap_or(false)),
                );
            }
            PluginSettingKind::Int => {
                let mut number = raw
                    .as_i64()
                    .or_else(|| raw.as_str().and_then(|s| s.trim().parse().ok()))
                    .unwrap_or(0);
                if let Some(min) = field.min {
                    number = number.max(min);
                }
                if let Some(max) = field.max {
                    number = number.min(max);
                }
                plain.insert(field.key.clone(), SettingValue::Int(number));
            }
            PluginSettingKind::String | PluginSettingKind::Select => {
                plain.insert(
                    field.key.clone(),
                    SettingValue::String(raw.as_str().unwrap_or_default().to_string()),
                );
            }
        }
    }

    let plain_path = plain_config_path(config_dir, &manifest.id);
    if plain.is_empty() {
        if plain_path.exists() {
            let _ = fs::remove_file(&plain_path);
        }
    } else {
        fs::create_dir_all(config_dir)
            .with_context(|| format!("创建插件配置目录 {}", config_dir.display()))?;
        let tmp_path = plain_path.with_extension("toml.tmp");
        let serialized = toml::to_string_pretty(&StoredPlainConfig { values: plain })
            .context("序列化插件配置")?;
        {
            let mut file = fs::File::create(&tmp_path)
                .with_context(|| format!("创建临时插件配置 {}", tmp_path.display()))?;
            file.write_all(serialized.as_bytes())
                .context("写入临时插件配置")?;
            file.sync_all().context("刷新临时插件配置")?;
        }
        fs::rename(&tmp_path, &plain_path)
            .with_context(|| format!("替换插件配置 {}", plain_path.display()))?;
    }

    let has_secret_fields = manifest
        .settings
        .iter()
        .any(|field| field.kind == PluginSettingKind::Secret);
    if has_secret_fields {
        save_plugin_secrets(secrets_dir, &manifest.id, &secrets)?;
    }

    Ok(())
}

pub fn delete_plugin_config_and_secrets(
    plugin_id: &str,
    config_dir: &Path,
    secrets_dir: &Path,
) -> Result<()> {
    let plain_path = plain_config_path(config_dir, plugin_id);
    if plain_path.exists() {
        fs::remove_file(&plain_path)
            .with_context(|| format!("删除插件配置 {}", plain_path.display()))?;
    }
    delete_plugin_secrets(secrets_dir, plugin_id)?;
    Ok(())
}

pub fn missing_required_settings(
    manifest: &PluginManifest,
    values: &HashMap<String, serde_json::Value>,
) -> Vec<String> {
    manifest
        .settings
        .iter()
        .filter(|field| field.required)
        .filter(|field| match values.get(&field.key) {
            None | Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(text)) => text.trim().is_empty(),
            _ => false,
        })
        .map(|field| field.label.clone())
        .collect()
}

fn plain_config_path(config_dir: &Path, plugin_id: &str) -> PathBuf {
    config_dir.join(format!("{plugin_id}.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn separates_plain_settings_from_secrets_on_save_and_load() {
        let dir = tempdir().unwrap();
        let config_dir = dir.path().join("plugins");
        let secrets_dir = config_dir.join(".secrets");
        let manifest = PluginManifest::parse_and_validate(
            r#"
api_version = 1
id = "secret_demo"
name = "密钥测试"

[runtime]
command = "python3"
args = ["main.py"]

[[settings]]
key = "endpoint"
label = "接口地址"
kind = "string"
default = "https://example.com"

[[settings]]
key = "api_token"
label = "令牌"
kind = "secret"
required = true

[[settings]]
key = "retries"
label = "重试次数"
kind = "int"
default = 2
min = 1
max = 5
"#,
        )
        .unwrap();

        let mut values = HashMap::new();
        values.insert(
            "endpoint".to_string(),
            serde_json::json!("https://api.test"),
        );
        values.insert("api_token".to_string(), serde_json::json!("tok_123456"));
        values.insert("retries".to_string(), serde_json::json!(99));

        save_plugin_settings_map(&manifest, &values, &config_dir, &secrets_dir).unwrap();

        let plain_raw = fs::read_to_string(config_dir.join("secret_demo.toml")).unwrap();
        assert!(plain_raw.contains("https://api.test"));
        assert!(!plain_raw.contains("tok_123456"));

        let loaded = load_plugin_settings_map(&manifest, &config_dir, &secrets_dir).unwrap();
        assert_eq!(
            loaded.get("endpoint"),
            Some(&serde_json::json!("https://api.test"))
        );
        assert_eq!(
            loaded.get("api_token"),
            Some(&serde_json::json!("tok_123456"))
        );
        assert_eq!(loaded.get("retries"), Some(&serde_json::json!(5)));
        assert!(missing_required_settings(&manifest, &loaded).is_empty());
    }
}
