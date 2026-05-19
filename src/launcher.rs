use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};

use crate::config::CustomApp;
use crate::desktop_entry::DesktopEntry;
use crate::platform::activate::activate_existing;

pub use crate::platform::launcher::{
    discover_apps, discover_in_dirs, launch_exec, launch_exec_with_args, open_path,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub exec: String,
    pub icon: Option<String>,
    pub args: Option<String>,
    pub is_folder: bool,
    pub prefer_activate_existing: bool,
    pub custom_index: Option<usize>,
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
            prefer_activate_existing: app.prefer_activate_existing,
            custom_index: Some(index),
        });
    }
    apps
}

pub fn launch_app_entry(app: &AppEntry) -> Result<()> {
    launch_app_entry_with_handlers(app, activate_existing, open_path, launch_exec_with_args)
}

fn launch_app_entry_with_handlers(
    app: &AppEntry,
    mut activate: impl FnMut(&str) -> Result<bool>,
    mut open: impl FnMut(&str) -> Result<()>,
    mut launch: impl FnMut(&str, Option<&str>) -> Result<()>,
) -> Result<()> {
    if app.prefer_activate_existing && activate(&app.name)? {
        return Ok(());
    }

    if app.is_folder {
        open(&app.exec)
    } else {
        launch(&app.exec, app.args.as_deref())
    }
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
            prefer_activate_existing: false,
        }];

        let apps = configured_apps(&discovered, &custom);

        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "项目终端");
        assert_eq!(apps[0].exec, "kitty --working-directory ~/Projects");
        assert_eq!(apps[0].args.as_deref(), Some("--class larj"));
        assert!(!apps[0].is_folder);
        assert!(!apps[0].prefer_activate_existing);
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
            prefer_activate_existing: false,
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
            prefer_activate_existing: false,
        }];

        let apps = configured_apps(&discovered, &custom);

        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].icon.as_deref(), Some("kitty"));
    }

    #[test]
    fn configured_apps_preserve_activation_preference() {
        let custom = vec![CustomApp {
            name: "Weixin".to_string(),
            exec: "D:/APP/Weixin/Weixin.exe".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: true,
        }];

        let apps = configured_apps(&[], &custom);

        assert!(apps[0].prefer_activate_existing);
    }

    #[test]
    fn preferred_activation_skips_launch_when_window_is_found() {
        let app = AppEntry {
            name: "Weixin".to_string(),
            exec: "D:/APP/Weixin/Weixin.exe".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: true,
            custom_index: Some(0),
        };
        let launched = std::cell::Cell::new(false);

        launch_app_entry_with_handlers(
            &app,
            |_| Ok(true),
            |_| {
                launched.set(true);
                Ok(())
            },
            |_, _| {
                launched.set(true);
                Ok(())
            },
        )
        .unwrap();

        assert!(!launched.get());
    }

    #[test]
    fn preferred_activation_falls_back_to_launch_when_window_is_missing() {
        let app = AppEntry {
            name: "Weixin".to_string(),
            exec: "D:/APP/Weixin/Weixin.exe".to_string(),
            icon: None,
            args: Some("--quiet".to_string()),
            is_folder: false,
            prefer_activate_existing: true,
            custom_index: Some(0),
        };
        let launched = std::cell::RefCell::new(None);

        launch_app_entry_with_handlers(
            &app,
            |_| Ok(false),
            |_| Ok(()),
            |exec, args| {
                *launched.borrow_mut() = Some((exec.to_string(), args.map(ToOwned::to_owned)));
                Ok(())
            },
        )
        .unwrap();

        assert_eq!(
            *launched.borrow(),
            Some((
                "D:/APP/Weixin/Weixin.exe".to_string(),
                Some("--quiet".to_string())
            ))
        );
    }
}
