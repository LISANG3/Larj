use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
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
    let _ = fs::set_permissions(secrets_dir, fs::Permissions::from_mode(0o700));

    let tmp_path = path.with_extension("json.tmp");
    let raw = serde_json::to_string_pretty(secrets).context("serialize plugin secrets")?;
    {
        let mut file = fs::File::create(&tmp_path)
            .with_context(|| format!("create temp plugin secrets {}", tmp_path.display()))?;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        file.write_all(raw.as_bytes())
            .context("write plugin secrets temp file")?;
        file.sync_all().context("sync plugin secrets temp file")?;
    }
    fs::rename(&tmp_path, &path)
        .with_context(|| format!("replace plugin secrets {}", path.display()))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn stores_and_loads_secrets_with_owner_only_permissions() {
        let dir = tempdir().unwrap();
        let mut values = BTreeMap::new();
        values.insert("api_key".to_string(), "super-secret".to_string());

        save_plugin_secrets(dir.path(), "demo", &values).unwrap();

        let file_path = dir.path().join("demo.json");
        let mode = fs::metadata(&file_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let loaded = load_plugin_secrets(dir.path(), "demo").unwrap();
        assert_eq!(
            loaded.get("api_key").map(String::as_str),
            Some("super-secret")
        );

        delete_plugin_secrets(dir.path(), "demo").unwrap();
        assert!(!file_path.exists());
    }
}
