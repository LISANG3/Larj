use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::config::{SearchKind, SearchProviderPreference, SearchSettings};

pub const SEARCH_TIMEOUT: Duration = Duration::from_secs(3);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub path: String,
}

pub fn detect_provider() -> SearchProvider {
    let plocate = find_in_path("plocate").map(|path| path.display().to_string());
    let fd = find_in_path("fd")
        .or_else(|| find_in_path("fdfind"))
        .map(|path| path.display().to_string());
    let find = find_in_path("find").map(|path| path.display().to_string());

    select_provider(SearchProviderPreference::Auto, plocate, fd, find)
}

pub fn detect_provider_with_preference(preference: SearchProviderPreference) -> SearchProvider {
    let plocate = find_in_path("plocate").map(|path| path.display().to_string());
    let fd = find_in_path("fd")
        .or_else(|| find_in_path("fdfind"))
        .map(|path| path.display().to_string());
    let find = find_in_path("find").map(|path| path.display().to_string());

    select_provider(preference, plocate, fd, find)
}

pub fn select_provider(
    preference: SearchProviderPreference,
    plocate: Option<String>,
    fd: Option<String>,
    find: Option<String>,
) -> SearchProvider {
    match preference {
        SearchProviderPreference::Auto => auto_provider(plocate, fd, find),
        SearchProviderPreference::Plocate => plocate
            .map(|bin| SearchProvider::Plocate { bin })
            .unwrap_or(SearchProvider::None),
        SearchProviderPreference::Fd => fd
            .map(|bin| SearchProvider::Fd { bin })
            .unwrap_or(SearchProvider::None),
    }
}

fn auto_provider(
    plocate: Option<String>,
    fd: Option<String>,
    find: Option<String>,
) -> SearchProvider {
    match (plocate, fd, find) {
        (None, None, None) => SearchProvider::None,
        (plocate, fd, find) => SearchProvider::Auto { plocate, fd, find },
    }
}

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 && is_executable(candidate) {
        return Some(candidate.to_path_buf());
    }

    let path_var = env::var_os("PATH")?;
    env::split_paths(&path_var)
        .map(|dir| dir.join(program))
        .find(|path| is_executable(path))
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }

    #[cfg(not(unix))]
    {
        true
    }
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

pub fn parse_search_output(stdout: &str, limit: usize) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(limit)
        .map(ToOwned::to_owned)
        .collect()
}

pub fn search(
    provider: &SearchProvider,
    query: &str,
    settings: &SearchSettings,
) -> Result<Vec<SearchResult>> {
    let query = query.trim();
    let limit = settings.max_results;
    if query.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let backend_limit = backend_candidate_limit(limit, settings);
    let roots = expand_roots(&settings.fd_roots);

    let paths = match provider {
        SearchProvider::Auto { plocate, fd, find } => {
            if let Some(bin) = plocate {
                match run_provider(
                    bin,
                    &build_plocate_args(query, backend_limit),
                    backend_limit,
                ) {
                    Ok(results) => results,
                    Err(plocate_err) => {
                        if let Some(fd_bin) = fd {
                            match run_provider(
                                fd_bin,
                                &build_fd_args(query, backend_limit, &roots),
                                backend_limit,
                            ) {
                                Ok(results) => results,
                                Err(fd_err) => {
                                    if let Some(find_bin) = find {
                                        run_provider(
                                            find_bin,
                                            &build_find_args(query, &roots),
                                            backend_limit,
                                        )
                                        .with_context(|| {
                                            format!(
                                                "plocate failed ({plocate_err}); fd fallback failed ({fd_err}); find fallback failed"
                                            )
                                        })?
                                    } else {
                                        return Err(fd_err).with_context(|| {
                                            format!("plocate failed ({plocate_err}); fd fallback failed")
                                        });
                                    }
                                }
                            }
                        } else if let Some(find_bin) = find {
                            run_provider(find_bin, &build_find_args(query, &roots), backend_limit)
                                .with_context(|| {
                                format!("plocate failed ({plocate_err}); find fallback failed")
                            })?
                        } else {
                            return Err(plocate_err);
                        }
                    }
                }
            } else if let Some(fd_bin) = fd {
                match run_provider(
                    fd_bin,
                    &build_fd_args(query, backend_limit, &roots),
                    backend_limit,
                ) {
                    Ok(results) => results,
                    Err(fd_err) => {
                        if let Some(find_bin) = find {
                            run_provider(find_bin, &build_find_args(query, &roots), backend_limit)
                                .with_context(|| {
                                format!("fd fallback failed ({fd_err}); find fallback failed")
                            })?
                        } else {
                            return Err(fd_err);
                        }
                    }
                }
            } else if let Some(find_bin) = find {
                run_provider(find_bin, &build_find_args(query, &roots), backend_limit)?
            } else {
                bail!("Neither plocate, fd/fdfind, nor find is available");
            }
        }
        SearchProvider::Plocate { bin } => run_provider(
            bin,
            &build_plocate_args(query, backend_limit),
            backend_limit,
        )?,
        SearchProvider::Fd { bin } => run_provider(
            bin,
            &build_fd_args(query, backend_limit, &roots),
            backend_limit,
        )?,
        SearchProvider::Find { bin } => {
            run_provider(bin, &build_find_args(query, &roots), backend_limit)?
        }
        SearchProvider::None => bail!("Neither plocate, fd/fdfind, nor find is available"),
    };

    Ok(filter_search_paths(paths, query, limit, settings, &roots)
        .into_iter()
        .map(|path| SearchResult { path })
        .collect())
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

fn filter_search_paths(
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

fn run_provider(bin: &str, args: &[String], limit: usize) -> Result<Vec<String>> {
    if limit == 0 {
        return Ok(Vec::new());
    }

    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("run search provider {bin}"))?;

    let stdout = child
        .stdout
        .take()
        .context("search provider stdout was not captured")?;
    let (tx, rx) = mpsc::channel();
    let stdout_reader = thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let started = Instant::now();
    let mut results = Vec::new();
    let mut stdout_error = None;
    loop {
        drain_stdout(&rx, &mut results, limit, &mut stdout_error);
        if results.len() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            return Ok(results);
        }

        if let Some(status) = child
            .try_wait()
            .with_context(|| format!("poll search provider {bin}"))?
        {
            let _ = stdout_reader.join();
            drain_stdout(&rx, &mut results, limit, &mut stdout_error);

            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                pipe.read_to_string(&mut stderr)
                    .with_context(|| format!("read stderr from {bin}"))?;
            }

            if let Some(err) = stdout_error {
                bail!("read stdout from {bin}: {err}");
            }

            if !status.success() && results.is_empty() {
                bail!("search provider failed: {}", stderr.trim());
            }
            return Ok(results);
        }

        if started.elapsed() >= SEARCH_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            drain_stdout(&rx, &mut results, limit, &mut stdout_error);
            if !results.is_empty() {
                return Ok(results);
            }
            if let Some(err) = stdout_error {
                bail!("read stdout from {bin}: {err}");
            }
            bail!(
                "search provider timed out after {}s",
                SEARCH_TIMEOUT.as_secs()
            );
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn drain_stdout(
    rx: &mpsc::Receiver<std::io::Result<String>>,
    results: &mut Vec<String>,
    limit: usize,
    stdout_error: &mut Option<std::io::Error>,
) {
    while results.len() < limit {
        match rx.try_recv() {
            Ok(Ok(line)) => {
                let path = line.trim();
                if !path.is_empty() {
                    results.push(path.to_string());
                }
            }
            Ok(Err(err)) => {
                if stdout_error.is_none() {
                    *stdout_error = Some(err);
                }
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
}

fn expand_roots(roots: &[String]) -> Vec<String> {
    let home = env::var("HOME").ok();
    roots
        .iter()
        .map(|root| {
            if root == "~" {
                home.clone().unwrap_or_else(|| root.clone())
            } else if let Some(stripped) = root.strip_prefix("~/") {
                home.as_ref()
                    .map(|home| format!("{home}/{stripped}"))
                    .unwrap_or_else(|| root.clone())
            } else {
                root.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_returns_after_collecting_limit_without_waiting_for_exit() {
        let args = vec![
            "-c".to_string(),
            "printf '/tmp/larj-hit\\n'; sleep 5".to_string(),
        ];

        let results = run_provider("sh", &args, 1).unwrap();

        assert_eq!(results, vec!["/tmp/larj-hit"]);
    }
}
