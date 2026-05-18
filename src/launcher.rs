use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::config::CustomApp;
use crate::desktop_entry::{parse_desktop_entry, DesktopEntry};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub exec: String,
    pub icon: Option<String>,
    pub args: Option<String>,
    pub is_folder: bool,
    pub custom_index: Option<usize>,
}

pub fn desktop_entry_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
    ];
    if let Ok(home) = env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs
}

pub fn discover_apps() -> Result<Vec<DesktopEntry>> {
    discover_in_dirs(&desktop_entry_dirs())
}

pub fn configured_apps(discovered: &[DesktopEntry], custom: &[CustomApp]) -> Vec<AppEntry> {
    let desktop_icons = desktop_icons_by_program(discovered);
    let mut apps = Vec::with_capacity(custom.len());
    for (index, app) in custom.iter().enumerate() {
        let name = app.name.trim();
        let exec = app.exec.trim();
        if name.is_empty() || exec.is_empty() {
            continue;
        }
        apps.push(AppEntry {
            name: name.to_string(),
            exec: exec.to_string(),
            icon: app
                .icon
                .as_deref()
                .map(str::trim)
                .filter(|icon| !icon.is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| {
                    if app.is_folder {
                        Some("folder".to_string())
                    } else {
                        command_program_key(exec)
                            .and_then(|key| desktop_icons.get(&key).cloned().or(Some(key)))
                    }
                }),
            args: app
                .args
                .as_deref()
                .map(str::trim)
                .filter(|args| !args.is_empty())
                .map(ToOwned::to_owned),
            is_folder: app.is_folder,
            custom_index: Some(index),
        });
    }
    apps
}

pub fn addable_desktop_apps(
    discovered: &[DesktopEntry],
    custom: &[CustomApp],
) -> Vec<DesktopEntry> {
    let configured_execs = custom
        .iter()
        .map(|app| app.exec.trim())
        .filter(|exec| !exec.is_empty())
        .collect::<std::collections::HashSet<_>>();

    discovered
        .iter()
        .filter(|entry| !configured_execs.contains(entry.exec.trim()))
        .cloned()
        .collect()
}

fn desktop_icons_by_program(discovered: &[DesktopEntry]) -> HashMap<String, String> {
    discovered
        .iter()
        .filter_map(|entry| {
            let icon = entry.icon.as_deref()?.trim();
            if icon.is_empty() {
                return None;
            }
            command_program_key(&entry.exec).map(|key| (key, icon.to_string()))
        })
        .collect()
}

fn command_program_key(exec: &str) -> Option<String> {
    let parts = split_exec(exec).ok()?;
    let program = parts.first()?.trim();
    if program.is_empty() {
        return None;
    }
    let name = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    Some(name.to_lowercase())
}

pub fn discover_in_dirs(dirs: &[PathBuf]) -> Result<Vec<DesktopEntry>> {
    let mut apps = Vec::new();
    for dir in dirs {
        if !dir.exists() {
            continue;
        }
        for item in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let path = item?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let raw = match fs::read_to_string(&path) {
                Ok(raw) => raw,
                Err(err) => {
                    tracing::warn!(
                        "skipping unreadable desktop entry {}: {err}",
                        path.display()
                    );
                    continue;
                }
            };
            match parse_desktop_entry(&raw) {
                Ok(Some(entry)) => apps.push(entry),
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!("skipping invalid desktop entry {}: {err}", path.display());
                }
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(apps)
}

pub fn split_exec(exec: &str) -> Result<Vec<String>> {
    shell_words::split(exec).context("parse desktop Exec command")
}

pub fn split_exec_with_args(exec: &str, args: Option<&str>) -> Result<Vec<String>> {
    let mut parts = split_exec(exec)?;
    if let Some(args) = args.map(str::trim).filter(|args| !args.is_empty()) {
        parts.extend(shell_words::split(args).context("parse application arguments")?);
    }
    Ok(parts)
}

pub fn launch_exec(exec: &str) -> Result<()> {
    launch_exec_with_args(exec, None)
}

pub fn launch_exec_with_args(exec: &str, args: Option<&str>) -> Result<()> {
    let parts = split_exec_with_args(exec, args)?;
    let Some((program, args)) = parts.split_first() else {
        bail!("empty launch command");
    };
    Command::new(program)
        .args(args)
        .spawn()
        .with_context(|| format!("launch {program}"))?;
    Ok(())
}

pub fn launch_app_entry(app: &AppEntry) -> Result<()> {
    if app.is_folder {
        open_path(&app.exec)
    } else {
        launch_exec_with_args(&app.exec, app.args.as_deref())
    }
}

pub fn open_path(path: &str) -> Result<()> {
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .with_context(|| format!("open {path}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn discovers_desktop_entries_from_directory() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("files.desktop"),
            "[Desktop Entry]\nType=Application\nName=Files\nExec=nautilus %U\n",
        )
        .unwrap();

        let apps = discover_in_dirs(&[dir.path().to_path_buf()]).unwrap();

        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "Files");
        assert_eq!(apps[0].exec, "nautilus");
    }

    #[test]
    fn split_exec_preserves_quoted_arguments() {
        let parts = split_exec("app --title 'Hello World'").unwrap();
        assert_eq!(parts, vec!["app", "--title", "Hello World"]);
    }

    #[test]
    fn split_exec_with_args_appends_extra_arguments() {
        let parts = split_exec_with_args("kitty", Some("--class 'Larj Panel'")).unwrap();

        assert_eq!(parts, vec!["kitty", "--class", "Larj Panel"]);
    }

    #[test]
    fn panel_apps_only_include_configured_shortcuts() {
        let discovered = vec![DesktopEntry {
            name: "Files".to_string(),
            exec: "nautilus".to_string(),
            icon: Some("org.gnome.Nautilus".to_string()),
        }];
        let custom = vec![CustomApp {
            name: "项目终端".to_string(),
            exec: "kitty --working-directory ~/Projects".to_string(),
            icon: Some("kitty".to_string()),
            args: Some("--class larj".to_string()),
            is_folder: false,
        }];

        let apps = configured_apps(&discovered, &custom);

        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "项目终端");
        assert_eq!(apps[0].exec, "kitty --working-directory ~/Projects");
        assert_eq!(apps[0].args.as_deref(), Some("--class larj"));
        assert!(!apps[0].is_folder);
        assert_eq!(apps[0].custom_index, Some(0));
    }

    #[test]
    fn empty_configured_shortcuts_do_not_fall_back_to_discovered_apps() {
        let discovered = vec![DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: Some("kitty".to_string()),
        }];
        let custom = Vec::new();

        let apps = configured_apps(&discovered, &custom);

        assert!(apps.is_empty());
    }

    #[test]
    fn desktop_entries_are_add_suggestions_without_becoming_panel_apps() {
        let discovered = vec![DesktopEntry {
            name: "Files".to_string(),
            exec: "nautilus".to_string(),
            icon: Some("org.gnome.Nautilus".to_string()),
        }];
        let custom = Vec::new();

        let apps = configured_apps(&discovered, &custom);
        let suggestions = addable_desktop_apps(&discovered, &custom);

        assert!(apps.is_empty());
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].name, "Files");
    }

    #[test]
    fn desktop_add_suggestions_skip_exact_configured_execs() {
        let discovered = vec![
            DesktopEntry {
                name: "Kitty".to_string(),
                exec: "kitty".to_string(),
                icon: Some("kitty".to_string()),
            },
            DesktopEntry {
                name: "Files".to_string(),
                exec: "nautilus".to_string(),
                icon: Some("org.gnome.Nautilus".to_string()),
            },
        ];
        let custom = vec![CustomApp {
            name: "终端".to_string(),
            exec: "kitty".to_string(),
            icon: None,
            args: None,
            is_folder: false,
        }];

        let suggestions = addable_desktop_apps(&discovered, &custom);

        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].name, "Files");
    }

    #[test]
    fn configured_shortcut_can_use_matching_desktop_icon() {
        let discovered = vec![DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: Some("kitty".to_string()),
        }];
        let custom = vec![CustomApp {
            name: "终端".to_string(),
            exec: "kitty --single-instance".to_string(),
            icon: None,
            args: None,
            is_folder: false,
        }];

        let apps = configured_apps(&discovered, &custom);

        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].icon.as_deref(), Some("kitty"));
    }
}
