use std::fs;
#[cfg(windows)]
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};
#[cfg(windows)]
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use anyhow::bail;
use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, DRIVE_FIXED},
};

use crate::config::{SearchProviderPreference, SearchSettings};
use crate::search::{backend_candidate_limit, filter_search_paths, SearchIndexState, SearchResult};

const INDEX_PATH: &str = "config/search_index.sqlite";
const TRIGRAM_SCHEMA_VERSION: i64 = 2;

#[cfg(windows)]
static INDEX_STATE: OnceLock<Mutex<SearchIndexState>> = OnceLock::new();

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

#[derive(Debug, Clone, PartialEq)]
pub struct EfuRow {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub ext: Option<String>,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub boost: f64,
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
    provider: &SearchProvider,
    query: &str,
    settings: &SearchSettings,
) -> Result<Vec<SearchResult>> {
    search_cancellable(provider, query, settings, || false)
}

pub fn search_cancellable(
    _provider: &SearchProvider,
    query: &str,
    settings: &SearchSettings,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<SearchResult>> {
    if cancelled() {
        return Ok(Vec::new());
    }
    let index = default_index_path();
    if !index.exists() {
        #[cfg(windows)]
        request_index_rebuild()?;
        return Ok(Vec::new());
    }

    let limit = backend_candidate_limit(settings.max_results, settings);
    let paths = search_index(&index, query, limit)?
        .into_iter()
        .map(|result| result.path)
        .collect();
    if cancelled() {
        return Ok(Vec::new());
    }
    Ok(
        filter_search_paths(paths, query, settings.max_results, settings, &[])
            .into_iter()
            .map(|path| SearchResult { path })
            .collect(),
    )
}

pub fn index_state() -> SearchIndexState {
    index_state_impl()
}

#[cfg(windows)]
fn index_state_impl() -> SearchIndexState {
    let current = index_state_cell()
        .lock()
        .expect("lock Windows search index state")
        .clone();
    match current {
        SearchIndexState::Idle => {
            let index = default_index_path();
            if index.exists() {
                let ready = ready_state(&index);
                *index_state_cell()
                    .lock()
                    .expect("lock Windows search index state") = ready.clone();
                ready
            } else {
                let _ = start_background_rebuild(false);
                index_state_cell()
                    .lock()
                    .expect("lock Windows search index state")
                    .clone()
            }
        }
        state => state,
    }
}

#[cfg(not(windows))]
fn index_state_impl() -> SearchIndexState {
    let index = default_index_path();
    if index.exists() {
        ready_state(&index)
    } else {
        SearchIndexState::Idle
    }
}

pub fn request_index_rebuild() -> Result<()> {
    request_index_rebuild_impl()
}

#[cfg(windows)]
fn request_index_rebuild_impl() -> Result<()> {
    start_background_rebuild(true)
}

#[cfg(not(windows))]
fn request_index_rebuild_impl() -> Result<()> {
    Err(anyhow!(
        "Windows search index rebuild is only available on Windows"
    ))
}

pub fn fixed_drives() -> Result<Vec<char>> {
    fixed_drives_impl()
}

#[cfg(windows)]
fn fixed_drives_impl() -> Result<Vec<char>> {
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        bail!("GetLogicalDrives returned no drives");
    }

    let mut drives = Vec::new();
    for index in 0..26 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let drive = (b'A' + index as u8) as char;
        let root = utf16_null(&format!("{drive}:\\"));
        let drive_type = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
        if drive_type == DRIVE_FIXED {
            drives.push(drive);
        }
    }
    Ok(drives)
}

#[cfg(not(windows))]
fn fixed_drives_impl() -> Result<Vec<char>> {
    Err(anyhow!(
        "fixed drive discovery is only available on Windows"
    ))
}

pub fn run_everything_export(drive: char) -> Result<PathBuf> {
    run_everything_export_impl(drive)
}

#[cfg(windows)]
fn run_everything_export_impl(drive: char) -> Result<PathBuf> {
    let drive = drive.to_ascii_uppercase();
    if !drive.is_ascii_alphabetic() {
        bail!("invalid drive letter {drive}");
    }

    let out_dir = Path::new("config").join("everything");
    fs::create_dir_all(&out_dir)
        .with_context(|| format!("create Everything export dir {}", out_dir.display()))?;
    let out_path = out_dir.join(format!("{drive}.efu"));
    let status = Command::new("everything/Everything.exe")
        .arg("-create-filelist")
        .arg(&out_path)
        .arg(format!("{drive}:\\"))
        .status()
        .context("run Everything file list export")?;

    if !status.success() {
        bail!("Everything export failed for drive {drive} with status {status}");
    }
    Ok(out_path)
}

#[cfg(not(windows))]
fn run_everything_export_impl(_drive: char) -> Result<PathBuf> {
    Err(anyhow!("Everything export is only available on Windows"))
}

pub fn parse_efu(reader: impl Read) -> Result<Vec<EfuRow>> {
    let mut lines = BufReader::new(reader).lines();
    let Some(header) = lines.next().transpose()? else {
        return Ok(Vec::new());
    };
    let headers = parse_csv_line(&header);
    let filename_index = headers
        .iter()
        .position(|value| value.eq_ignore_ascii_case("Filename"))
        .unwrap_or(0);
    let size_index = headers
        .iter()
        .position(|value| value.eq_ignore_ascii_case("Size"));
    let attributes_index = headers
        .iter()
        .position(|value| value.eq_ignore_ascii_case("Attributes"));

    let mut rows = Vec::new();
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let fields = parse_csv_line(&line);
        let Some(path) = fields.get(filename_index).map(String::as_str) else {
            continue;
        };
        if path.trim().is_empty() {
            continue;
        }
        let size = size_index
            .and_then(|index| fields.get(index))
            .and_then(|value| value.parse().ok());
        let attributes = attributes_index
            .and_then(|index| fields.get(index))
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0);
        rows.push(row_from_path(path, size, attributes & 0x10 != 0));
    }

    Ok(rows)
}

pub fn rebuild_index(rows: impl IntoIterator<Item = EfuRow>) -> Result<PathBuf> {
    rebuild_index_at(rows, &default_index_path())
}

pub fn rebuild_index_at(rows: impl IntoIterator<Item = EfuRow>, path: &Path) -> Result<PathBuf> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create index dir {}", parent.display()))?;
    }
    let new_path = path.with_extension("sqlite.new");
    if new_path.exists() {
        fs::remove_file(&new_path)
            .with_context(|| format!("remove old temp index {}", new_path.display()))?;
    }

    {
        let mut connection = Connection::open(&new_path)
            .with_context(|| format!("open index {}", new_path.display()))?;
        // Temporary `.sqlite.new` file is atomically renamed on completion,
        // so disabling journal/sync during bulk insert is safe and much faster.
        connection.execute_batch(
            "PRAGMA journal_mode = OFF;
             PRAGMA synchronous = OFF;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -32000;",
        )?;
        create_schema(&connection)?;
        let tx = connection
            .transaction()
            .context("start index transaction")?;
        {
            let mut insert_file = tx.prepare(
                "INSERT INTO files(path, name, parent, ext, is_dir, size, boost)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for row in rows {
                insert_file.execute(params![
                    row.path, row.name, row.parent, row.ext, row.is_dir, row.size, row.boost
                ])?;
            }
        }
        tx.commit().context("commit search index")?;
    }

    fs::rename(&new_path, path).with_context(|| format!("replace index {}", path.display()))?;
    Ok(path.to_path_buf())
}

pub fn search_index(path: &Path, query: &str, max_results: usize) -> Result<Vec<SearchResult>> {
    let query = query.trim().to_lowercase();
    if query.is_empty() || max_results == 0 {
        return Ok(Vec::new());
    }
    let connection =
        Connection::open(path).with_context(|| format!("open index {}", path.display()))?;
    let exact = query.clone();
    let prefix = format!("{query}%");
    let contains = format!("%{query}%");

    let schema_version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap_or(0);

    if schema_version >= TRIGRAM_SCHEMA_VERSION {
        if let Some(trigram_query) = fts_trigram_query(&query) {
            return search_index_trigram(
                &connection,
                &trigram_query,
                &exact,
                &prefix,
                &contains,
                max_results,
            );
        }
    } else if let Some(fts_query) = fts_prefix_query(&query) {
        return search_index_legacy_fts(
            &connection,
            &fts_query,
            &exact,
            &prefix,
            &contains,
            max_results,
        );
    }

    search_index_like_only(&connection, &exact, &prefix, &contains, max_results)
}

fn search_index_trigram(
    connection: &Connection,
    fts_query: &str,
    exact: &str,
    prefix: &str,
    contains: &str,
    max_results: usize,
) -> Result<Vec<SearchResult>> {
    let mut statement = connection.prepare(
        "SELECT files.path
         FROM files_fts
         JOIN files ON files.rowid = files_fts.rowid
         WHERE files_fts MATCH ?1
         ORDER BY
           CASE
             WHEN lower(files.name) = ?2 THEN 3.0
             WHEN lower(files.name) LIKE ?3 THEN 1.5
             WHEN lower(files.path) LIKE ?4 THEN 0.5
             ELSE 0.0
           END + files.boost DESC,
           files.is_dir ASC,
           files.path ASC,
           bm25(files_fts) ASC
         LIMIT ?5",
    )?;
    let rows = statement.query_map(
        params![fts_query, exact, prefix, contains, max_results],
        |row| Ok(SearchResult { path: row.get(0)? }),
    )?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .context("query trigram search index")
}

fn search_index_legacy_fts(
    connection: &Connection,
    fts_query: &str,
    exact: &str,
    prefix: &str,
    contains: &str,
    max_results: usize,
) -> Result<Vec<SearchResult>> {
    let mut statement = connection.prepare(
        "WITH candidates(rowid, rank) AS (
           SELECT rowid, bm25(files_fts) AS rank
           FROM files_fts
           WHERE files_fts MATCH ?1
           UNION ALL
           SELECT rowid, 0.0 AS rank
           FROM files
           WHERE lower(path) LIKE ?4
         ),
         ranked(rowid, rank) AS (
           SELECT rowid, MIN(rank)
           FROM candidates
           GROUP BY rowid
         )
         SELECT files.path
         FROM files
         JOIN ranked ON ranked.rowid = files.rowid
         ORDER BY
           CASE
             WHEN lower(files.name) = ?2 THEN 3.0
             WHEN lower(files.name) LIKE ?3 THEN 1.5
             WHEN lower(files.path) LIKE ?4 THEN 0.5
             ELSE 0.0
           END + files.boost DESC,
           files.is_dir ASC,
           files.path ASC,
           ranked.rank ASC
         LIMIT ?5",
    )?;
    let rows = statement.query_map(
        params![fts_query, exact, prefix, contains, max_results],
        |row| Ok(SearchResult { path: row.get(0)? }),
    )?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .context("query search index")
}

#[cfg(windows)]
fn start_background_rebuild(force: bool) -> Result<()> {
    let index = default_index_path();
    {
        let mut state = index_state_cell()
            .lock()
            .expect("lock Windows search index state");
        if matches!(*state, SearchIndexState::Building { .. }) {
            return Ok(());
        }
        if !force && index.exists() {
            *state = ready_state(&index);
            return Ok(());
        }
        *state = SearchIndexState::Building {
            started_at: timestamp_now(),
        };
    }

    thread::spawn(|| {
        let next_state = match rebuild_from_everything() {
            Ok(path) => ready_state(&path),
            Err(err) => SearchIndexState::Error {
                msg: err.to_string(),
            },
        };
        *index_state_cell()
            .lock()
            .expect("lock Windows search index state") = next_state;
    });
    Ok(())
}

#[cfg(windows)]
fn rebuild_from_everything() -> Result<PathBuf> {
    let mut rows = Vec::new();
    for drive in fixed_drives()? {
        let efu_path = run_everything_export(drive)?;
        let file =
            File::open(&efu_path).with_context(|| format!("open EFU {}", efu_path.display()))?;
        rows.extend(parse_efu(file)?);
    }
    rebuild_index(rows)
}

fn search_index_like_only(
    connection: &Connection,
    exact: &str,
    prefix: &str,
    contains: &str,
    max_results: usize,
) -> Result<Vec<SearchResult>> {
    let mut statement = connection.prepare(
        "SELECT path
         FROM files
         WHERE lower(path) LIKE ?3
         ORDER BY
           CASE
             WHEN lower(name) = ?1 THEN 3.0
             WHEN lower(name) LIKE ?2 THEN 1.5
             WHEN lower(path) LIKE ?3 THEN 0.5
             ELSE 0.0
           END + boost DESC,
           is_dir ASC,
           path ASC
         LIMIT ?4",
    )?;
    let rows = statement.query_map(params![exact, prefix, contains, max_results], |row| {
        Ok(SearchResult { path: row.get(0)? })
    })?;

    rows.collect::<rusqlite::Result<Vec<_>>>()
        .context("query search index")
}

fn create_schema(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "
        CREATE TABLE files (
          rowid    INTEGER PRIMARY KEY,
          path     TEXT NOT NULL,
          name     TEXT NOT NULL,
          parent   TEXT NOT NULL,
          ext      TEXT,
          is_dir   INTEGER NOT NULL,
          size     INTEGER,
          boost    REAL NOT NULL DEFAULT 0
        );

        CREATE VIRTUAL TABLE files_fts USING fts5(
          name,
          path,
          content='files',
          content_rowid='rowid',
          tokenize='trigram'
        );

        PRAGMA user_version = 2;

        CREATE TRIGGER files_ai AFTER INSERT ON files BEGIN
          INSERT INTO files_fts(rowid, name, path) VALUES (new.rowid, new.name, new.path);
        END;

        CREATE TRIGGER files_ad AFTER DELETE ON files BEGIN
          INSERT INTO files_fts(files_fts, rowid, name, path)
          VALUES('delete', old.rowid, old.name, old.path);
        END;

        CREATE TRIGGER files_au AFTER UPDATE ON files BEGIN
          INSERT INTO files_fts(files_fts, rowid, name, path)
          VALUES('delete', old.rowid, old.name, old.path);
          INSERT INTO files_fts(rowid, name, path) VALUES (new.rowid, new.name, new.path);
        END;
        ",
    )?;
    Ok(())
}

fn row_from_path(path: &str, size: Option<u64>, is_dir: bool) -> EfuRow {
    let (parent, name) = split_parent_name(path);
    let ext = (!is_dir).then(|| extension(&name)).flatten();
    let boost = base_boost(path, ext.as_deref());
    EfuRow {
        path: path.to_string(),
        name,
        parent,
        ext,
        is_dir,
        size,
        boost,
    }
}

fn split_parent_name(path: &str) -> (String, String) {
    let slash = path.rfind('/');
    let backslash = path.rfind('\\');
    let split = match (slash, backslash) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(index), None) | (None, Some(index)) => Some(index),
        (None, None) => None,
    };
    match split {
        Some(index) => (path[..index].to_string(), path[index + 1..].to_string()),
        None => (String::new(), path.to_string()),
    }
}

fn extension(name: &str) -> Option<String> {
    name.rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| !ext.is_empty())
        .map(|ext| ext.to_ascii_lowercase())
}

fn base_boost(path: &str, ext: Option<&str>) -> f64 {
    let mut boost = 0.0;
    if ext.is_some_and(|ext| matches!(ext, "exe" | "lnk" | "app")) {
        boost += 1.0;
    }
    let normalized = path.replace('\\', "/").to_lowercase();
    for segment in ["/build/", "/cache/", "/node_modules/", "/windows/system32/"] {
        if normalized.contains(segment) {
            boost -= 1.0;
        }
    }
    boost
}

fn fts_trigram_query(query: &str) -> Option<String> {
    let tokens = query
        .split_whitespace()
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .collect::<Vec<_>>();
    if tokens.is_empty() || tokens.iter().any(|token| token.chars().count() < 3) {
        return None;
    }
    let quoted = tokens
        .into_iter()
        .map(|token| format!("\"{}\"", token.replace('"', "\"\"")))
        .collect::<Vec<_>>();
    Some(quoted.join(" AND "))
}

fn fts_prefix_query(query: &str) -> Option<String> {
    let tokens = query
        .split(|ch: char| !ch.is_alphanumeric())
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| format!("{token}*"))
        .collect::<Vec<_>>();
    (!tokens.is_empty()).then(|| tokens.join(" AND "))
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(std::mem::take(&mut field));
            }
            ch => field.push(ch),
        }
    }
    fields.push(field);
    fields
}

fn default_index_path() -> PathBuf {
    PathBuf::from(INDEX_PATH)
}

fn ready_state(path: &Path) -> SearchIndexState {
    SearchIndexState::Ready {
        last_built_at: fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .map(system_time_string)
            .unwrap_or_else(|_| String::new()),
    }
}

#[cfg(windows)]
fn timestamp_now() -> String {
    system_time_string(SystemTime::now())
}

fn system_time_string(value: SystemTime) -> String {
    value
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().to_string())
        .unwrap_or_default()
}

#[cfg(windows)]
fn index_state_cell() -> &'static Mutex<SearchIndexState> {
    INDEX_STATE.get_or_init(|| Mutex::new(SearchIndexState::Idle))
}

#[cfg(windows)]
fn utf16_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_parser_handles_quoted_commas_and_escaped_quotes() {
        assert_eq!(
            parse_csv_line(r#""C:\A, B\app.exe","a ""quoted"" value""#),
            vec![r"C:\A, B\app.exe", r#"a "quoted" value"#]
        );
    }

    #[test]
    fn trigram_query_requires_three_char_tokens() {
        assert_eq!(fts_trigram_query("larj"), Some("\"larj\"".to_string()));
        assert_eq!(
            fts_trigram_query("larj help"),
            Some("\"larj\" AND \"help\"".to_string())
        );
        assert_eq!(fts_trigram_query("ab"), None);
        assert_eq!(fts_trigram_query("larj a"), None);
    }

    #[test]
    fn trigram_search_uses_fts_virtual_index_without_full_files_scan() {
        let dir = tempfile::tempdir().unwrap();
        let index = dir.path().join("search_index.sqlite");
        let rows = parse_efu(
            br#""Filename","Size","Date Modified","Date Created","Attributes"
"C:\Apps\Larj.exe","100","","","32"
"C:\Apps\OtherLarj.md","100","","","32"
"# as &[u8],
        )
        .unwrap();
        rebuild_index_at(rows, &index).unwrap();

        let connection = Connection::open(&index).unwrap();
        let mut stmt = connection
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT files.path
                 FROM files_fts
                 JOIN files ON files.rowid = files_fts.rowid
                 WHERE files_fts MATCH '\"larj\"'",
            )
            .unwrap();
        let details = stmt
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();

        assert!(
            details
                .iter()
                .any(|line| line.contains("files_fts VIRTUAL TABLE INDEX")),
            "expected FTS5 virtual table lookup, got: {details:?}"
        );
        assert!(
            details
                .iter()
                .any(|line| line.contains("SEARCH files USING INTEGER PRIMARY KEY")),
            "expected primary-key join on files, got: {details:?}"
        );
        assert!(
            !details.iter().any(|line| line == "SCAN files"),
            "unexpected full scan of files table: {details:?}"
        );
    }
}
