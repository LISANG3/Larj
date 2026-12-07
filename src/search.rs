use std::path::Path;

use crate::config::{SearchKind, SearchSettings};

pub use crate::platform::search::{
    build_fd_args, build_find_args, build_plocate_args, detect_provider,
    detect_provider_with_preference, find_in_path, index_state, request_index_rebuild, search,
    search_cancellable, select_provider, SearchProvider,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchIndexState {
    Idle,
    Building { started_at: String },
    Ready { last_built_at: String },
    Error { msg: String },
}

pub fn parse_search_output(stdout: &str, limit: usize) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(limit)
        .map(ToOwned::to_owned)
        .collect()
}

pub fn backend_candidate_limit(limit: usize, settings: &SearchSettings) -> usize {
    if search_filters_are_default(settings) {
        limit
    } else {
        limit.saturating_mul(5).clamp(limit, 1000)
    }
}

fn search_filters_are_default(settings: &SearchSettings) -> bool {
    settings.kind == SearchKind::All
        && settings.include_hidden
        && !settings.match_file_name_only
        && settings.exclude_dirs.is_empty()
        && settings.include_extensions.is_empty()
        && settings.exclude_extensions.is_empty()
}

pub fn filter_search_paths(
    paths: Vec<String>,
    query: &str,
    limit: usize,
    settings: &SearchSettings,
    roots: &[String],
) -> Vec<String> {
    filter_search_paths_unlimited(paths, query, settings, roots)
        .into_iter()
        .take(limit)
        .collect()
}

pub fn filter_search_paths_unlimited(
    paths: Vec<String>,
    query: &str,
    settings: &SearchSettings,
    roots: &[String],
) -> Vec<String> {
    let query_lower = query.to_lowercase();
    let include_extensions = normalize_extensions(&settings.include_extensions);
    let exclude_extensions = normalize_extensions(&settings.exclude_extensions);
    paths
        .into_iter()
        .filter(|path| {
            path_matches_query_scope(path, &query_lower, settings.match_file_name_only)
        })
        .filter(|path| settings.include_hidden || !path_has_hidden_segment(Path::new(path), roots))
        .filter(|path| !path_has_excluded_dir(Path::new(path), &settings.exclude_dirs))
        .filter(|path| path_matches_kind(Path::new(path), settings.kind))
        .filter(|path| {
            path_matches_extensions(Path::new(path), &include_extensions, &exclude_extensions)
        })
        .collect()
}

pub fn rank_search_paths(paths: &mut [String], query: &str, home: Option<&str>) {
    let query_lower = query.trim().to_lowercase();
    if query_lower.is_empty() || paths.len() <= 1 {
        return;
    }

    paths.sort_by(|left, right| {
        let right_score = path_relevance_score(right, &query_lower, home);
        let left_score = path_relevance_score(left, &query_lower, home);
        right_score
            .cmp(&left_score)
            .then_with(|| left.len().cmp(&right.len()))
            .then_with(|| left.cmp(right))
    });
}

fn path_relevance_score(path: &str, query_lower: &str, home: Option<&str>) -> i32 {
    let p = Path::new(path);
    let file_name = p
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_lowercase();
    let stem = p
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_lowercase();

    let mut score = if file_name == query_lower {
        320
    } else if stem == query_lower {
        260
    } else if file_name.starts_with(query_lower) {
        190
    } else if file_name.contains(query_lower) {
        110
    } else {
        20
    };

    if let Some(home) = home.filter(|h| !h.is_empty()) {
        if path.starts_with(home) {
            score += 45;
        }
    }

    let path_lower = path.to_lowercase();
    for noisy in ["/.cache/", "/cache/", "/build/", "/dist/"] {
        if path_lower.contains(noisy) {
            score -= 60;
        }
    }

    let depth = p.components().count().min(32) as i32;
    score - depth * 3
}

fn path_matches_query_scope(path: &str, query_lower: &str, file_name_only: bool) -> bool {
    let target = if file_name_only {
        Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("")
    } else {
        path
    };
    target.to_lowercase().contains(query_lower)
}

fn path_matches_kind(path: &Path, kind: SearchKind) -> bool {
    match kind {
        SearchKind::All => true,
        SearchKind::Files => path.is_file(),
        SearchKind::Folders => path.is_dir(),
    }
}

fn path_has_hidden_segment(path: &Path, roots: &[String]) -> bool {
    let relative = roots
        .iter()
        .filter_map(|root| path.strip_prefix(root).ok())
        .min_by_key(|relative| relative.components().count())
        .unwrap_or(path);

    relative.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|part| part.starts_with('.') && part != "." && part != "..")
    })
}

fn path_has_excluded_dir(path: &Path, excluded: &[String]) -> bool {
    if excluded.is_empty() {
        return false;
    }

    path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|part| excluded.iter().any(|item| !item.is_empty() && item == part))
    })
}

fn normalize_extensions(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim().trim_start_matches('.').to_lowercase())
        .filter(|value| !value.is_empty())
        .collect()
}

fn path_matches_extensions(path: &Path, include: &[String], exclude: &[String]) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_lowercase());
    if !include.is_empty()
        && !extension
            .as_ref()
            .is_some_and(|extension| include.iter().any(|item| item == extension))
    {
        return false;
    }
    !extension
        .as_ref()
        .is_some_and(|extension| exclude.iter().any(|item| item == extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_search_paths_prioritizes_exact_prefix_and_home_files() {
        let mut paths = vec![
            "/etc/deep/nested/larj/readme.txt".to_string(),
            "/var/cache/other/larj-config.toml".to_string(),
            "/home/lis/Projects/larj-config.toml".to_string(),
            "/home/lis/larj".to_string(),
        ];

        rank_search_paths(&mut paths, "larj", Some("/home/lis"));

        assert_eq!(paths[0], "/home/lis/larj");
        assert_eq!(paths[1], "/home/lis/Projects/larj-config.toml");
        assert_eq!(paths[2], "/var/cache/other/larj-config.toml");
        assert_eq!(paths[3], "/etc/deep/nested/larj/readme.txt");
    }
}
