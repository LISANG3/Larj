use std::env;
use std::path::{Path, PathBuf};

const ICON_EXTENSIONS: [&str; 2] = ["png", "ico"];
const ICON_CONTEXTS: [&str; 3] = ["apps", "applications", "places"];

pub fn icon_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(xdg_data_home) = env::var("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(xdg_data_home).join("icons"));
    }
    if let Ok(home) = env::var("HOME") {
        dirs.push(PathBuf::from(&home).join(".local/share/icons"));
        dirs.push(PathBuf::from(home).join(".icons"));
    }
    dirs.extend([
        PathBuf::from("/usr/share/pixmaps"),
        PathBuf::from("/usr/local/share/pixmaps"),
        PathBuf::from("/usr/share/icons"),
        PathBuf::from("/usr/local/share/icons"),
    ]);
    dirs
}

pub fn resolve_icon_path(icon: &str) -> Option<PathBuf> {
    resolve_icon_path_in_dirs(icon, &icon_search_dirs())
}

pub fn resolve_icon_path_in_dirs(icon: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let icon = icon.trim();
    let icon_path = Path::new(icon);
    if icon_path.is_absolute() && supported_icon_file(icon_path) {
        return Some(icon_path.to_path_buf());
    }

    let names = icon_candidate_names(icon);
    if names.is_empty() {
        return None;
    }

    let mut candidates = Vec::new();
    for dir in dirs {
        for name in &names {
            let candidate = dir.join(name);
            if supported_icon_file(&candidate) {
                candidates.push((0, candidate));
            }
        }
    }
    candidates.extend(resolve_icon_theme_candidates(&names, dirs));

    candidates
        .into_iter()
        .max_by_key(|(score, _)| *score)
        .map(|(_, path)| path)
}

fn icon_candidate_names(icon: &str) -> Vec<String> {
    let icon = icon.trim();
    if icon.is_empty() {
        return Vec::new();
    }

    let path = Path::new(icon);
    if path.extension().is_some() {
        return path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| vec![name.to_string()])
            .unwrap_or_default();
    }

    ICON_EXTENSIONS
        .iter()
        .map(|extension| format!("{icon}.{extension}"))
        .collect()
}

fn supported_icon_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ICON_EXTENSIONS
                    .iter()
                    .any(|supported| extension.eq_ignore_ascii_case(supported))
            })
}

fn resolve_icon_theme_candidates(names: &[String], dirs: &[PathBuf]) -> Vec<(u32, PathBuf)> {
    let mut candidates = Vec::new();
    for base in dirs {
        for theme in child_dirs(base) {
            for size in child_dirs(&theme) {
                let score = icon_size_score(&size);
                for context in ICON_CONTEXTS {
                    for name in names {
                        let candidate = size.join(context).join(name);
                        if supported_icon_file(&candidate) {
                            candidates.push((score, candidate));
                        }
                    }
                }
            }
        }
    }
    candidates
}

fn icon_size_score(size_dir: &Path) -> u32 {
    let Some(name) = size_dir.file_name().and_then(|name| name.to_str()) else {
        return 0;
    };
    let without_scale = name
        .split_once('@')
        .map(|(number, _)| number)
        .unwrap_or(name);
    let number = without_scale
        .split_once('x')
        .map(|(number, _)| number)
        .unwrap_or(without_scale);
    number.parse().unwrap_or(0)
}

fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn resolves_icon_name_inside_theme_apps_directory() {
        let dir = tempdir().unwrap();
        let icon_dir = dir.path().join("Papirus/64x64/apps");
        std::fs::create_dir_all(&icon_dir).unwrap();
        let icon_path = icon_dir.join("kitty.png");
        std::fs::write(&icon_path, b"png").unwrap();

        let resolved = resolve_icon_path_in_dirs("kitty", &[dir.path().to_path_buf()]);

        assert_eq!(resolved.as_deref(), Some(icon_path.as_path()));
    }

    #[test]
    fn resolves_folder_icon_inside_theme_places_directory() {
        let dir = tempdir().unwrap();
        let icon_dir = dir.path().join("Papirus/64x64/places");
        std::fs::create_dir_all(&icon_dir).unwrap();
        let icon_path = icon_dir.join("folder.png");
        std::fs::write(&icon_path, b"png").unwrap();

        let resolved = resolve_icon_path_in_dirs("folder", &[dir.path().to_path_buf()]);

        assert_eq!(resolved.as_deref(), Some(icon_path.as_path()));
    }

    #[test]
    fn resolves_larger_theme_icon_before_small_theme_icon() {
        let dir = tempdir().unwrap();
        let small_dir = dir.path().join("Papirus/16x16/apps");
        let large_dir = dir.path().join("Papirus/64x64/apps");
        std::fs::create_dir_all(&small_dir).unwrap();
        std::fs::create_dir_all(&large_dir).unwrap();
        let small_icon = small_dir.join("kitty.png");
        let large_icon = large_dir.join("kitty.png");
        std::fs::write(&small_icon, b"small").unwrap();
        std::fs::write(&large_icon, b"large").unwrap();

        let resolved = resolve_icon_path_in_dirs("kitty", &[dir.path().to_path_buf()]);

        assert_eq!(resolved.as_deref(), Some(large_icon.as_path()));
    }

    #[test]
    fn resolves_theme_icon_before_unscored_top_level_icon() {
        let dir = tempdir().unwrap();
        let theme_dir = dir.path().join("Papirus/64x64/apps");
        std::fs::create_dir_all(&theme_dir).unwrap();
        let top_level_icon = dir.path().join("kitty.png");
        let theme_icon = theme_dir.join("kitty.png");
        std::fs::write(&top_level_icon, b"top").unwrap();
        std::fs::write(&theme_icon, b"theme").unwrap();

        let resolved = resolve_icon_path_in_dirs("kitty", &[dir.path().to_path_buf()]);

        assert_eq!(resolved.as_deref(), Some(theme_icon.as_path()));
    }

    #[test]
    fn resolves_absolute_icon_path() {
        let dir = tempdir().unwrap();
        let icon_path = dir.path().join("custom.png");
        std::fs::write(&icon_path, b"png").unwrap();

        let resolved = resolve_icon_path_in_dirs(&icon_path.display().to_string(), &[]);

        assert_eq!(resolved.as_deref(), Some(icon_path.as_path()));
    }

    #[test]
    fn does_not_recursively_scan_arbitrary_deep_icon_trees() {
        let dir = tempdir().unwrap();
        let deep_dir = dir.path().join("theme/a/b/c/d/e");
        std::fs::create_dir_all(&deep_dir).unwrap();
        std::fs::write(deep_dir.join("kitty.png"), b"png").unwrap();

        let resolved = resolve_icon_path_in_dirs("kitty", &[dir.path().to_path_buf()]);

        assert!(resolved.is_none());
    }
}
