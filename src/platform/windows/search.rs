use std::path::PathBuf;

use anyhow::{anyhow, Result};

use crate::config::{SearchProviderPreference, SearchSettings};
use crate::search::SearchResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchProvider {
    Auto {
        plocate: Option<String>,
        fd: Option<String>,
        find: Option<String>,
    },
    Plocate {
        bin: String,
    },
    Fd {
        bin: String,
    },
    Find {
        bin: String,
    },
    None,
}

pub fn detect_provider() -> SearchProvider {
    SearchProvider::None
}

pub fn detect_provider_with_preference(_preference: SearchProviderPreference) -> SearchProvider {
    SearchProvider::None
}

pub fn select_provider(
    preference: SearchProviderPreference,
    plocate: Option<String>,
    fd: Option<String>,
    find: Option<String>,
) -> SearchProvider {
    match preference {
        SearchProviderPreference::Auto => match (plocate, fd, find) {
            (None, None, None) => SearchProvider::None,
            (plocate, fd, find) => SearchProvider::Auto { plocate, fd, find },
        },
        SearchProviderPreference::Plocate => plocate
            .map(|bin| SearchProvider::Plocate { bin })
            .unwrap_or(SearchProvider::None),
        SearchProviderPreference::Fd => fd
            .map(|bin| SearchProvider::Fd { bin })
            .unwrap_or(SearchProvider::None),
    }
}

pub fn find_in_path(_program: &str) -> Option<PathBuf> {
    None
}

pub fn build_plocate_args(query: &str, limit: usize) -> Vec<String> {
    vec![
        "-i".into(),
        "-l".into(),
        limit.to_string(),
        query.to_string(),
    ]
}

pub fn build_fd_args(query: &str, limit: usize, roots: &[String]) -> Vec<String> {
    let mut args = vec![
        "--absolute-path".into(),
        "--color".into(),
        "never".into(),
        "--hidden".into(),
        "--follow".into(),
        "--max-results".into(),
        limit.to_string(),
        query.to_string(),
    ];
    args.extend(roots.iter().cloned());
    args
}

pub fn build_find_args(query: &str, roots: &[String]) -> Vec<String> {
    let mut args = if roots.is_empty() {
        vec![".".to_string()]
    } else {
        roots.to_vec()
    };
    args.extend([
        "-iname".to_string(),
        format!("*{query}*"),
        "-print".to_string(),
    ]);
    args
}

pub fn search(
    _provider: &SearchProvider,
    _query: &str,
    _settings: &SearchSettings,
) -> Result<Vec<SearchResult>> {
    Err(anyhow!("Windows search: not implemented yet"))
}
