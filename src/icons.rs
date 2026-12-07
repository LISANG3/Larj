use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const ICON_EXTENSIONS: [&str; 3] = ["png", "svg", "ico"];
const ICON_CONTEXTS: [&str; 4] = ["apps", "applications", "places", "actions"];
const SCALABLE_ICON_SCORE: u32 = 128;

static DEFAULT_ICON_INDEX: OnceLock<IconSearchIndex> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct IconSearchIndex {
    scored_dirs: Vec<(u32, PathBuf)>,
}

impl IconSearchIndex {
    /// Scan icon roots once and sort candidate directories from highest
    /// resolution score to lowest so icon lookups can short-circuit on the
    /// first hit without re-walking `/usr/share/icons` on every icon.
    /// Supports both `<theme>/<size>/<context>` (Papirus, hicolor) and
    /// `<theme>/<context>/<size>` (Breeze) icon theme layouts.
    pub fn build(dirs: &[PathBuf]) -> Self {
        let mut scored_dirs = Vec::new();
        for base in dirs {
            if base.is_dir() {
                scored_dirs.push((0, base.clone()));
            }
            for theme in child_dirs(base) {
                for sub in child_dirs(&theme) {
                    let sub_name = sub
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("");
                    if ICON_CONTEXTS.contains(&sub_name) {
                        for size in child_dirs(&sub) {
                            let score = icon_size_score(&size);
                            if score > 0 {
                                scored_dirs.push((score, size));
                            }
                        }
                        continue;
                    }

                    let score = icon_size_score(&sub);
                    if score == 0 {
                        continue;
                    }
                    for context in ICON_CONTEXTS {
                        let context_dir = sub.join(context);
                        if context_dir.is_dir() {
                            scored_dirs.push((score, context_dir));
                        }
                    }
                }
            }
        }
        scored_dirs.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        Self { scored_dirs }
    }

    pub fn resolve(&self, icon: &str) -> Option<PathBuf> {
        let icon = icon.trim();
        let icon_path = Path::new(icon);
        if icon_path.is_absolute() && supported_icon_file(icon_path) {
            return Some(icon_path.to_path_buf());
        }

        let names = icon_candidate_names(icon);
        if names.is_empty() {
            return None;
        }

        for (_, dir) in &self.scored_dirs {
            for name in &names {
                let candidate = dir.join(name);
                if supported_icon_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }
}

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
    let icon = icon.trim();
    let icon_path = Path::new(icon);
    if icon_path.is_absolute() && supported_icon_file(icon_path) {
        return Some(icon_path.to_path_buf());
    }

    let index = DEFAULT_ICON_INDEX.get_or_init(|| IconSearchIndex::build(&icon_search_dirs()));
    index.resolve(icon)
}

pub fn resolve_icon_path_in_dirs(icon: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    IconSearchIndex::build(dirs).resolve(icon)
}

pub fn is_svg_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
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
            .map(|name| {
                let lower = name.to_ascii_lowercase();
                if lower != name {
                    vec![name.to_string(), lower]
                } else {
                    vec![name.to_string()]
                }
            })
            .unwrap_or_default();
    }

    let mut names: Vec<String> = ICON_EXTENSIONS
        .iter()
        .map(|extension| format!("{icon}.{extension}"))
        .collect();
    let lower = icon.to_ascii_lowercase();
    if lower != icon {
        names.extend(
            ICON_EXTENSIONS
                .iter()
                .map(|extension| format!("{lower}.{extension}")),
        );
    }
    names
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

fn icon_size_score(size_dir: &Path) -> u32 {
    let Some(name) = size_dir.file_name().and_then(|name| name.to_str()) else {
        return 0;
    };
    if name.eq_ignore_ascii_case("scalable") {
        return SCALABLE_ICON_SCORE;
    }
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

    #[test]
    fn icon_search_index_resolves_multiple_icons_by_highest_score() {
        let dir = tempdir().unwrap();
        let low_dir = dir.path().join("Papirus/24x24/apps");
        let high_dir = dir.path().join("Papirus/128x128/apps");
        std::fs::create_dir_all(&low_dir).unwrap();
        std::fs::create_dir_all(&high_dir).unwrap();
        let low_a = low_dir.join("alpha.png");
        let high_a = high_dir.join("alpha.png");
        let low_b = low_dir.join("beta.png");
        std::fs::write(&low_a, b"low").unwrap();
        std::fs::write(&high_a, b"high").unwrap();
        std::fs::write(&low_b, b"beta").unwrap();

        let index = IconSearchIndex::build(&[dir.path().to_path_buf()]);

        assert_eq!(index.resolve("alpha").as_deref(), Some(high_a.as_path()));
        assert_eq!(index.resolve("beta").as_deref(), Some(low_b.as_path()));
        assert_eq!(index.resolve("missing"), None);
    }

    #[test]
    fn resolves_svg_in_scalable_and_breeze_context_first_layout() {
        let dir = tempdir().unwrap();
        let scalable_dir = dir.path().join("hicolor/scalable/apps");
        let small_png_dir = dir.path().join("hicolor/32x32/apps");
        let breeze_actions = dir.path().join("breeze/actions/24");
        std::fs::create_dir_all(&scalable_dir).unwrap();
        std::fs::create_dir_all(&small_png_dir).unwrap();
        std::fs::create_dir_all(&breeze_actions).unwrap();

        let svg_icon = scalable_dir.join("zed.svg");
        let small_png = small_png_dir.join("zed.png");
        let paste_svg = breeze_actions.join("edit-paste.svg");
        std::fs::write(&svg_icon, b"<svg/>").unwrap();
        std::fs::write(&small_png, b"png").unwrap();
        std::fs::write(&paste_svg, b"<svg/>").unwrap();

        let index = IconSearchIndex::build(&[dir.path().to_path_buf()]);
        assert_eq!(index.resolve("zed").as_deref(), Some(svg_icon.as_path()));
        assert_eq!(
            index.resolve("edit-paste").as_deref(),
            Some(paste_svg.as_path())
        );
        assert!(is_svg_path(&svg_icon));
    }

    #[test]
    fn resolves_uppercase_icon_name_via_lowercase_fallback() {
        let dir = tempdir().unwrap();
        let icon_path = dir.path().join("v2rayn.png");
        std::fs::write(&icon_path, b"png").unwrap();

        let resolved = resolve_icon_path_in_dirs("v2rayN", &[dir.path().to_path_buf()]);
        assert_eq!(resolved.as_deref(), Some(icon_path.as_path()));
    }
}
