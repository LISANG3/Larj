use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::config::{SearchProviderPreference, SearchSettings};
use crate::search::{
    backend_candidate_limit, filter_search_paths_unlimited, rank_search_paths, SearchIndexState,
    SearchResult,
};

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
        "--".into(),
        query.to_string(),
    ]
}

pub fn build_fd_args(query: &str, limit: usize, roots: &[String]) -> Vec<String> {
    // 不加 --follow：跟随符号链接会让扫描范围无上限（实测曾出现单次
    // 查询数小时打满 CPU 的孤儿扫描），实时搜索下代价不可接受。
    let mut args = vec![
        "--absolute-path".into(),
        "--color".into(),
        "never".into(),
        "--hidden".into(),
        "--fixed-strings".into(),
        "--ignore-case".into(),
        "--max-results".into(),
        limit.to_string(),
        "--".into(),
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
    search_cancellable(provider, query, settings, || false)
}

pub fn search_cancellable(
    provider: &SearchProvider,
    query: &str,
    settings: &SearchSettings,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<SearchResult>> {
    let query = query.trim();
    let limit = settings.max_results;
    if query.is_empty() || limit == 0 || cancelled() {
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
                    PLOCATE_NO_MATCH_EXIT_CODES,
                    &cancelled,
                ) {
                    Ok(results) => results,
                    Err(plocate_err) => {
                        if cancelled() {
                            return Ok(Vec::new());
                        }
                        if let Some(fd_bin) = fd {
                            match run_provider(
                                fd_bin,
                                &build_fd_args(query, backend_limit, &roots),
                                backend_limit,
                                &[],
                                &cancelled,
                            ) {
                                Ok(results) => results,
                                Err(fd_err) => {
                                    if cancelled() {
                                        return Ok(Vec::new());
                                    }
                                    if let Some(find_bin) = find {
                                        run_provider(
                                            find_bin,
                                            &build_find_args(query, &roots),
                                            backend_limit,
                                            &[],
                                            &cancelled,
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
                            run_provider(
                                find_bin,
                                &build_find_args(query, &roots),
                                backend_limit,
                                &[],
                                &cancelled,
                            )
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
                    &[],
                    &cancelled,
                ) {
                    Ok(results) => results,
                    Err(fd_err) => {
                        if cancelled() {
                            return Ok(Vec::new());
                        }
                        if let Some(find_bin) = find {
                            run_provider(
                                find_bin,
                                &build_find_args(query, &roots),
                                backend_limit,
                                &[],
                                &cancelled,
                            )
                            .with_context(|| {
                                format!("fd fallback failed ({fd_err}); find fallback failed")
                            })?
                        } else {
                            return Err(fd_err);
                        }
                    }
                }
            } else if let Some(find_bin) = find {
                run_provider(
                    find_bin,
                    &build_find_args(query, &roots),
                    backend_limit,
                    &[],
                    &cancelled,
                )?
            } else {
                bail!("Neither plocate, fd/fdfind, nor find is available");
            }
        }
        SearchProvider::Plocate { bin } => run_provider(
            bin,
            &build_plocate_args(query, backend_limit),
            backend_limit,
            PLOCATE_NO_MATCH_EXIT_CODES,
            &cancelled,
        )?,
        SearchProvider::Fd { bin } => run_provider(
            bin,
            &build_fd_args(query, backend_limit, &roots),
            backend_limit,
            &[],
            &cancelled,
        )?,
        SearchProvider::Find { bin } => run_provider(
            bin,
            &build_find_args(query, &roots),
            backend_limit,
            &[],
            &cancelled,
        )?,
        SearchProvider::None => bail!("Neither plocate, fd/fdfind, nor find is available"),
    };

    if cancelled() {
        return Ok(Vec::new());
    }

    let mut filtered = filter_search_paths_unlimited(paths, query, settings, &roots);
    let home = env::var("HOME").ok();
    rank_search_paths(&mut filtered, query, home.as_deref());
    filtered.truncate(limit);

    Ok(filtered
        .into_iter()
        .map(|path| SearchResult { path })
        .collect())
}

pub fn index_state() -> SearchIndexState {
    SearchIndexState::Idle
}

pub fn request_index_rebuild() -> Result<()> {
    Ok(())
}

/// Exit codes that mean "the backend ran fine but found nothing".
/// plocate exits 1 when the database has no match; treating that as a
/// provider failure would needlessly trigger the slower fallback scan.
const PLOCATE_NO_MATCH_EXIT_CODES: &[i32] = &[1];

fn run_provider(
    bin: &str,
    args: &[String],
    limit: usize,
    no_match_exit_codes: &[i32],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<String>> {
    if limit == 0 || cancelled() {
        return Ok(Vec::new());
    }

    // 面板进程可能在搜索进行中被关闭（Esc / 失焦 / 二次触发），
    // PR_SET_PDEATHSIG 确保子进程随之终止，不留下打满 CPU 的孤儿扫描。
    let mut command = Command::new(bin);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }

    let mut child = command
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
    let mut stdout_closed = false;
    loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            return Ok(Vec::new());
        }

        drain_stdout(&rx, &mut results, limit, &mut stdout_error, &mut stdout_closed);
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
            drain_stdout(&rx, &mut results, limit, &mut stdout_error, &mut stdout_closed);

            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                pipe.read_to_string(&mut stderr)
                    .with_context(|| format!("read stderr from {bin}"))?;
            }

            if let Some(err) = stdout_error {
                bail!("read stdout from {bin}: {err}");
            }

            if !status.success() && results.is_empty() {
                if status
                    .code()
                    .is_some_and(|code| no_match_exit_codes.contains(&code))
                    && stderr.trim().is_empty()
                {
                    return Ok(results);
                }
                bail!("search provider failed: {}", stderr.trim());
            }
            return Ok(results);
        }

        let remaining = SEARCH_TIMEOUT.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            drain_stdout(&rx, &mut results, limit, &mut stdout_error, &mut stdout_closed);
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

        if stdout_closed {
            thread::sleep(remaining.min(Duration::from_millis(5)));
            continue;
        }

        match rx.recv_timeout(remaining.min(Duration::from_millis(10))) {
            Ok(Ok(line)) => {
                let path = line.trim();
                if !path.is_empty() {
                    results.push(path.to_string());
                }
            }
            Ok(Err(err)) => {
                if stdout_error.is_none() {
                    stdout_error = Some(err);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                stdout_closed = true;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn drain_stdout(
    rx: &mpsc::Receiver<std::io::Result<String>>,
    results: &mut Vec<String>,
    limit: usize,
    stdout_error: &mut Option<std::io::Error>,
    stdout_closed: &mut bool,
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
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                *stdout_closed = true;
                break;
            }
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

        let results = run_provider("sh", &args, 1, &[], &|| false).unwrap();

        assert_eq!(results, vec!["/tmp/larj-hit"]);
    }

    #[test]
    fn cancelled_provider_terminates_promptly() {
        let started = Instant::now();
        let args = vec!["-c".to_string(), "sleep 5".to_string()];
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = cancelled.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        });

        let results = run_provider("sh", &args, 10, &[], &|| {
            cancelled.load(std::sync::atomic::Ordering::Relaxed)
        })
        .unwrap();

        assert!(results.is_empty());
        assert!(started.elapsed() < Duration::from_millis(500));
    }
}
