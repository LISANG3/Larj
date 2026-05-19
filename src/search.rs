use std::path::Path;

use crate::config::{SearchKind, SearchSettings};

pub use crate::platform::search::{
    build_fd_args, build_find_args, build_plocate_args, detect_provider,
    detect_provider_with_preference, find_in_path, index_state, request_index_rebuild, search,
    select_provider, SearchProvider,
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
    let include_extensions = normalize_extensions(&settings.include_extensions);
    let exclude_extensions = normalize_extensions(&settings.exclude_extensions);
    paths
        .into_iter()
        .filter(|path| path_matches_query_scope(path, query, settings.match_file_name_only))
        .filter(|path| settings.include_hidden || !path_has_hidden_segment(Path::new(path), roots))
        .filter(|path| !path_has_excluded_dir(Path::new(path), &settings.exclude_dirs))
        .filter(|path| path_matches_kind(Path::new(path), settings.kind))
        .filter(|path| {
            path_matches_extensions(Path::new(path), &include_extensions, &exclude_extensions)
        })
        .take(limit)
        .collect()
}

fn path_matches_query_scope(path: &str, query: &str, file_name_only: bool) -> bool {
    let target = if file_name_only {
        Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("")
    } else {
        path
    };
    target.to_lowercase().contains(&query.to_lowercase())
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
