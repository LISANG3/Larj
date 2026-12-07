use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub fn default_secrets_dir() -> PathBuf {
    PathBuf::from("config/plugins/.secrets")
}

pub fn load_plugin_secrets(
    secrets_dir: &Path,
    plugin_id: &str,
) -> Result<BTreeMap<String, String>> {
    let path = secret_file_path(secrets_dir, plugin_id);
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let raw = fs::read_to_string(&path)
        .with_context(|| format!("read plugin secrets from {}", path.display()))?;
    serde_json::from_str(&raw)
        .with_context(|| format!("parse plugin secrets from {}", path.display()))
}

pub fn save_plugin_secrets(
    secrets_dir: &Path,
    plugin_id: &str,
    secrets: &BTreeMap<String, String>,
) -> Result<()> {
    let path = secret_file_path(secrets_dir, plugin_id);
    if secrets.is_empty() {
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        return Ok(());
    }

    fs::create_dir_all(secrets_dir)
        .with_context(|| format!("create plugin secrets dir {}", secrets_dir.display()))?;

    let tmp_path = path.with_extension("json.tmp");
    let raw = serde_json::to_string_pretty(secrets).context("serialize plugin secrets")?;
    {
        let mut file = fs::File::create(&tmp_path)
            .with_context(|| format!("create temp plugin secrets {}", tmp_path.display()))?;
        file.write_all(raw.as_bytes())
            .context("write plugin secrets temp file")?;
        file.sync_all().context("sync plugin secrets temp file")?;
    }
    fs::rename(&tmp_path, &path)
        .with_context(|| format!("replace plugin secrets {}", path.display()))?;
    Ok(())
}

pub fn delete_plugin_secrets(secrets_dir: &Path, plugin_id: &str) -> Result<()> {
    let path = secret_file_path(secrets_dir, plugin_id);
    if path.exists() {
        fs::remove_file(&path)
            .with_context(|| format!("delete plugin secrets {}", path.display()))?;
    }
    Ok(())
}

fn secret_file_path(secrets_dir: &Path, plugin_id: &str) -> PathBuf {
    secrets_dir.join(format!("{plugin_id}.json"))
}
