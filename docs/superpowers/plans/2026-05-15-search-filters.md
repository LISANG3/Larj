# Search Filters Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add common search filters and file type filters to the Chinese settings page while keeping `plocate`、`fd/fdfind`、`find` behavior consistent.

**Architecture:** Extend `SearchSettings` as the persisted source of truth, then pass the whole search settings object into `src/search.rs`. Search providers still produce candidate paths; a shared Rust post-filter applies type, hidden, directory, extension, and filename/path matching consistently across providers.

**Tech Stack:** Rust, serde/toml, eframe/egui, existing Linux search providers (`plocate`, `fd/fdfind`, `find`), existing Cargo test suite.

---

## File Structure

- Modify `src/config.rs`: add `SearchKind`, new `SearchSettings` fields, defaults, and config compatibility tests.
- Modify `config/settings.toml`: add default search filter fields inside `[search]`.
- Modify `src/search.rs`: change `search` to accept `&SearchSettings`, add candidate over-fetching and shared path filtering helpers.
- Modify `tests/search_provider.rs`: update search call sites and add integration-style tests for filter behavior.
- Modify `src/ui.rs`: add UI text state for list filters, normalize save/load behavior, add settings controls and UI tests.

Current `/home/lis/Larj/Larj-rust` is not a git repository. Do not run `git commit` in this workspace; each task ends with changed file review and verification instead.

---

### Task 1: Persist Search Filter Settings

**Files:**
- Modify: `src/config.rs`
- Modify: `config/settings.toml`

- [ ] **Step 1: Write failing config tests**

Add these assertions and tests in `src/config.rs` under the existing `#[cfg(test)] mod tests`:

```rust
assert_eq!(settings.search.kind, SearchKind::All);
assert!(settings.search.include_hidden);
assert!(!settings.search.match_file_name_only);
assert_eq!(
    settings.search.exclude_dirs,
    vec!["node_modules".to_string(), "target".to_string(), ".git".to_string()]
);
assert!(settings.search.include_extensions.is_empty());
assert!(settings.search.exclude_extensions.is_empty());
```

Add a missing-fields compatibility test:

```rust
#[test]
fn missing_search_filter_fields_default_for_existing_configs() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        r#"
[window]
width = 600
height = 400
placement = "auto"
compositor_integration = "auto"

[search]
max_results = 50
provider_preference = "auto"
fd_roots = ["~"]

[hotkey]
trigger = "Ctrl+Space"
"#,
    )
    .unwrap();

    let loaded = load_settings(&path).unwrap();

    assert_eq!(loaded.search.kind, SearchKind::All);
    assert!(loaded.search.include_hidden);
    assert!(!loaded.search.match_file_name_only);
    assert_eq!(loaded.search.exclude_dirs, vec!["node_modules", "target", ".git"]);
    assert!(loaded.search.include_extensions.is_empty());
    assert!(loaded.search.exclude_extensions.is_empty());
}
```

Extend `save_then_load_round_trips_settings`:

```rust
settings.search.kind = SearchKind::Files;
settings.search.include_hidden = false;
settings.search.match_file_name_only = true;
settings.search.exclude_dirs = vec!["target".to_string(), ".git".to_string()];
settings.search.include_extensions = vec!["rs".to_string(), "md".to_string()];
settings.search.exclude_extensions = vec!["lock".to_string()];
```

Then assert the loaded values match.

- [ ] **Step 2: Run test to verify it fails**

Run:

```bash
cargo test config::tests::missing_search_filter_fields_default_for_existing_configs
```

Expected: compile failure because `SearchKind` and the new `SearchSettings` fields do not exist.

- [ ] **Step 3: Add config types and defaults**

In `src/config.rs`, add:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    All,
    Files,
    Folders,
}

impl Default for SearchKind {
    fn default() -> Self {
        Self::All
    }
}
```

Change `SearchSettings`:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSettings {
    pub max_results: usize,
    pub provider_preference: SearchProviderPreference,
    pub fd_roots: Vec<String>,
    #[serde(default)]
    pub kind: SearchKind,
    #[serde(default = "default_include_hidden")]
    pub include_hidden: bool,
    #[serde(default)]
    pub match_file_name_only: bool,
    #[serde(default = "default_exclude_dirs")]
    pub exclude_dirs: Vec<String>,
    #[serde(default)]
    pub include_extensions: Vec<String>,
    #[serde(default)]
    pub exclude_extensions: Vec<String>,
}

fn default_include_hidden() -> bool {
    true
}

fn default_exclude_dirs() -> Vec<String> {
    vec![
        "node_modules".to_string(),
        "target".to_string(),
        ".git".to_string(),
    ]
}
```

Extend `Settings::default().search` with the same field values.

- [ ] **Step 4: Update repo default TOML**

In `config/settings.toml` under `[search]`, add:

```toml
kind = "all"
include_hidden = true
match_file_name_only = false
exclude_dirs = ["node_modules", "target", ".git"]
include_extensions = []
exclude_extensions = []
```

- [ ] **Step 5: Verify config tests**

Run:

```bash
cargo test config::tests
```

Expected: all config tests pass.

---

### Task 2: Add Shared Search Filtering

**Files:**
- Modify: `src/search.rs`
- Modify: `tests/search_provider.rs`
- Modify: `src/ui.rs`

- [ ] **Step 1: Write failing search filter tests**

Update imports in `tests/search_provider.rs`:

```rust
use larj_rust::config::{SearchKind, SearchProviderPreference, SearchSettings};
```

Add a helper:

```rust
fn test_settings(root: &std::path::Path) -> SearchSettings {
    SearchSettings {
        max_results: 10,
        provider_preference: SearchProviderPreference::Auto,
        fd_roots: vec![root.display().to_string()],
        kind: SearchKind::All,
        include_hidden: true,
        match_file_name_only: false,
        exclude_dirs: Vec::new(),
        include_extensions: Vec::new(),
        exclude_extensions: Vec::new(),
    }
}
```

Update existing `search` call:

```rust
let mut settings = test_settings(dir.path());
settings.max_results = 10;
let results = search(&provider, "中文-search", &settings).unwrap();
```

Add filter tests:

```rust
#[test]
fn search_filters_by_file_or_folder_kind() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("needle.txt");
    let folder_path = dir.path().join("needle-folder");
    std::fs::write(&file_path, "hit").unwrap();
    std::fs::create_dir(&folder_path).unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.kind = SearchKind::Files;
    let files = search(&provider, "needle", &settings).unwrap();
    assert_eq!(files, vec![larj_rust::search::SearchResult {
        path: file_path.display().to_string()
    }]);

    settings.kind = SearchKind::Folders;
    let folders = search(&provider, "needle", &settings).unwrap();
    assert_eq!(folders, vec![larj_rust::search::SearchResult {
        path: folder_path.display().to_string()
    }]);
}

#[test]
fn search_filters_hidden_excluded_dirs_and_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let visible = dir.path().join("needle.rs");
    let hidden = dir.path().join(".needle.rs");
    let excluded_dir = dir.path().join("target");
    let excluded_file = excluded_dir.join("needle.rs");
    let lock_file = dir.path().join("needle.lock");
    std::fs::write(&visible, "hit").unwrap();
    std::fs::write(&hidden, "hit").unwrap();
    std::fs::create_dir(&excluded_dir).unwrap();
    std::fs::write(&excluded_file, "hit").unwrap();
    std::fs::write(&lock_file, "hit").unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.include_hidden = false;
    settings.exclude_dirs = vec!["target".to_string()];
    settings.include_extensions = vec!["rs".to_string()];
    settings.exclude_extensions = vec!["lock".to_string()];

    let results = search(&provider, "needle", &settings).unwrap();
    assert_eq!(results, vec![larj_rust::search::SearchResult {
        path: visible.display().to_string()
    }]);
}

#[test]
fn search_can_match_only_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("needle-parent");
    let file = folder.join("plain.txt");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(&file, "hit").unwrap();
    let find_bin = find_in_path("find").unwrap();
    let provider = SearchProvider::Find {
        bin: find_bin.display().to_string(),
    };

    let mut settings = test_settings(dir.path());
    settings.match_file_name_only = true;

    let results = search(&provider, "needle", &settings).unwrap();
    assert!(results.is_empty());
}
```

In `src/ui.rs`, update the existing `run_search` call to the new signature after Task 2 implementation:

```rust
match search(&self.provider, &self.query, &self.settings.search) {
```

- [ ] **Step 2: Run test to verify it fails**

Run:

```bash
cargo test --test search_provider
```

Expected: compile failure because `search` still takes `(provider, query, limit, roots)` and filtering helpers do not exist.

- [ ] **Step 3: Change search signature and backend limits**

In `src/search.rs`, change imports:

```rust
use crate::config::{SearchKind, SearchProviderPreference, SearchSettings};
```

Change signature:

```rust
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
    // use backend_limit for build_*_args and run_provider calls
    // after collecting paths, call filter_search_paths(paths, query, limit, settings)
}
```

Add:

```rust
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
```

- [ ] **Step 4: Implement post-filter helpers**

Add these helpers in `src/search.rs`:

```rust
fn filter_search_paths(
    paths: Vec<String>,
    query: &str,
    limit: usize,
    settings: &SearchSettings,
) -> Vec<String> {
    let include_extensions = normalize_extensions(&settings.include_extensions);
    let exclude_extensions = normalize_extensions(&settings.exclude_extensions);
    paths
        .into_iter()
        .filter(|path| path_matches_query_scope(path, query, settings.match_file_name_only))
        .filter(|path| settings.include_hidden || !path_has_hidden_segment(Path::new(path)))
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

fn path_has_hidden_segment(path: &Path) -> bool {
    path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|part| part.starts_with('.') && part != "." && part != "..")
    })
}

fn path_has_excluded_dir(path: &Path, excluded: &[String]) -> bool {
    path.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            component
                .as_os_str()
                .to_str()
                .is_some_and(|part| excluded.iter().any(|item| item == part))
        })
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
```

- [ ] **Step 5: Wire existing provider branches**

Inside `search`, use:

```rust
let paths = match provider {
    SearchProvider::Auto { plocate, fd, find } => {
        // existing fallback structure, but call build_*_args(query, backend_limit, &roots)
    }
    SearchProvider::Plocate { bin } => {
        run_provider(bin, &build_plocate_args(query, backend_limit), backend_limit)?
    }
    SearchProvider::Fd { bin } => {
        run_provider(bin, &build_fd_args(query, backend_limit, &roots), backend_limit)?
    }
    SearchProvider::Find { bin } => {
        run_provider(bin, &build_find_args(query, &roots), backend_limit)?
    }
    SearchProvider::None => bail!("Neither plocate, fd/fdfind, nor find is available"),
};

Ok(filter_search_paths(paths, query, limit, settings)
    .into_iter()
    .map(|path| SearchResult { path })
    .collect())
```

- [ ] **Step 6: Verify search tests**

Run:

```bash
cargo test --test search_provider
```

Expected: all search provider tests pass.

---

### Task 3: Add Settings UI State and Normalization

**Files:**
- Modify: `src/ui.rs`

- [ ] **Step 1: Write failing UI normalization test**

Add fields to the test expectation in `save_settings_page_writes_normalized_config`:

```rust
app.search_exclude_dirs = " target, .git\nnode_modules ".to_string();
app.search_include_extensions = " .rs, md,,PY ".to_string();
app.search_exclude_extensions = " lock\n tmp ".to_string();
app.settings.search.kind = SearchKind::Files;
app.settings.search.include_hidden = false;
app.settings.search.match_file_name_only = true;
```

Then assert:

```rust
assert_eq!(loaded.search.kind, SearchKind::Files);
assert!(!loaded.search.include_hidden);
assert!(loaded.search.match_file_name_only);
assert_eq!(loaded.search.exclude_dirs, vec!["target", ".git", "node_modules"]);
assert_eq!(loaded.search.include_extensions, vec!["rs", "md", "py"]);
assert_eq!(loaded.search.exclude_extensions, vec!["lock", "tmp"]);
```

Add a list parser test:

```rust
#[test]
fn parse_search_list_text_normalizes_commas_newlines_and_extensions() {
    assert_eq!(
        parse_search_list_text(" .rs, md\nPY ", true),
        vec!["rs", "md", "py"]
    );
    assert_eq!(
        parse_search_list_text(" target, .git\nnode_modules ", false),
        vec!["target", ".git", "node_modules"]
    );
}
```

- [ ] **Step 2: Run test to verify it fails**

Run:

```bash
cargo test ui::tests::parse_search_list_text_normalizes_commas_newlines_and_extensions
```

Expected: compile failure because UI state fields and parser do not exist.

- [ ] **Step 3: Add UI state fields**

Extend `LarjApp`:

```rust
search_exclude_dirs: String,
search_include_extensions: String,
search_exclude_extensions: String,
```

In `LarjApp::new`, initialize:

```rust
let search_exclude_dirs = search_list_text(&settings.search.exclude_dirs);
let search_include_extensions = search_list_text(&settings.search.include_extensions);
let search_exclude_extensions = search_list_text(&settings.search.exclude_extensions);
```

Then assign these fields in the struct initializer.

- [ ] **Step 4: Sync settings open/save**

In `open_settings`, add:

```rust
self.search_exclude_dirs = search_list_text(&self.settings.search.exclude_dirs);
self.search_include_extensions = search_list_text(&self.settings.search.include_extensions);
self.search_exclude_extensions = search_list_text(&self.settings.search.exclude_extensions);
```

In `save_settings_to`, before `save_settings(path, &self.settings)`:

```rust
self.settings.search.exclude_dirs = parse_search_list_text(&self.search_exclude_dirs, false);
self.settings.search.include_extensions = parse_search_list_text(&self.search_include_extensions, true);
self.settings.search.exclude_extensions = parse_search_list_text(&self.search_exclude_extensions, true);
```

After successful save, normalize displayed text:

```rust
self.search_exclude_dirs = search_list_text(&self.settings.search.exclude_dirs);
self.search_include_extensions = search_list_text(&self.settings.search.include_extensions);
self.search_exclude_extensions = search_list_text(&self.settings.search.exclude_extensions);
```

- [ ] **Step 5: Add parser helpers**

Near `parse_roots_text`, add:

```rust
fn search_list_text(values: &[String]) -> String {
    values.join(", ")
}

fn parse_search_list_text(raw: &str, extension_mode: bool) -> Vec<String> {
    raw.split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| {
            if extension_mode {
                item.trim_start_matches('.').to_lowercase()
            } else {
                item.to_string()
            }
        })
        .filter(|item| !item.is_empty())
        .collect()
}
```

- [ ] **Step 6: Verify UI normalization tests**

Run:

```bash
cargo test ui::tests::parse_search_list_text_normalizes_commas_newlines_and_extensions ui::tests::save_settings_page_writes_normalized_config
```

Cargo accepts one test filter at a time, so run as:

```bash
cargo test parse_search_list_text_normalizes_commas_newlines_and_extensions
cargo test save_settings_page_writes_normalized_config
```

Expected: both tests pass.

---

### Task 4: Add Settings Controls

**Files:**
- Modify: `src/ui.rs`

- [ ] **Step 1: Write failing UI label/helper tests**

Add:

```rust
#[test]
fn search_kind_labels_are_chinese() {
    assert_eq!(search_kind_label(SearchKind::All), "全部");
    assert_eq!(search_kind_label(SearchKind::Files), "只文件");
    assert_eq!(search_kind_label(SearchKind::Folders), "只文件夹");
}
```

Run:

```bash
cargo test search_kind_labels_are_chinese
```

Expected: compile failure because `search_kind_label` does not exist.

- [ ] **Step 2: Import SearchKind in UI**

Change the config import at the top of `src/ui.rs`:

```rust
use crate::config::{
    default_settings_path, load_settings, save_settings, CompositorIntegration, SearchKind,
    SearchProviderPreference, Settings, WindowPlacement,
};
```

- [ ] **Step 3: Add combo helper**

Near `provider_combo`, add:

```rust
fn search_kind_combo(ui: &mut egui::Ui, value: &mut SearchKind) {
    egui::ComboBox::from_id_source("search-kind-combo")
        .selected_text(search_kind_label(*value))
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, SearchKind::All, search_kind_label(SearchKind::All));
            ui.selectable_value(value, SearchKind::Files, search_kind_label(SearchKind::Files));
            ui.selectable_value(value, SearchKind::Folders, search_kind_label(SearchKind::Folders));
        });
}

fn search_kind_label(value: SearchKind) -> &'static str {
    match value {
        SearchKind::All => "全部",
        SearchKind::Files => "只文件",
        SearchKind::Folders => "只文件夹",
    }
}
```

- [ ] **Step 4: Add settings rows**

In `render_settings_page`, inside `settings_group(ui, "搜索", |ui| { ... })`, after `搜索根目录`, add:

```rust
setting_row(ui, "搜索类型", |ui| {
    search_kind_combo(ui, &mut self.settings.search.kind);
});
setting_row(ui, "包含隐藏项", |ui| {
    ui.checkbox(&mut self.settings.search.include_hidden, "");
});
setting_row(ui, "只匹配文件名", |ui| {
    ui.checkbox(&mut self.settings.search.match_file_name_only, "");
});
setting_row(ui, "排除目录", |ui| {
    ui.add_sized(
        [ui.available_width(), 32.0],
        input_text_edit(&mut self.search_exclude_dirs),
    );
});
setting_row(ui, "包含扩展名", |ui| {
    ui.add_sized(
        [ui.available_width(), 32.0],
        input_text_edit(&mut self.search_include_extensions),
    );
});
setting_row(ui, "排除扩展名", |ui| {
    ui.add_sized(
        [ui.available_width(), 32.0],
        input_text_edit(&mut self.search_exclude_extensions),
    );
});
```

- [ ] **Step 5: Verify UI helper and compile**

Run:

```bash
cargo test search_kind_labels_are_chinese
cargo build
```

Expected: test passes and build succeeds.

---

### Task 5: Full Verification and Regression Check

**Files:**
- Review: `src/config.rs`
- Review: `src/search.rs`
- Review: `src/ui.rs`
- Review: `config/settings.toml`
- Review: `tests/search_provider.rs`

- [ ] **Step 1: Format check**

Run:

```bash
cargo fmt -- --check
```

Expected: no output and exit code 0.

- [ ] **Step 2: Full test suite**

Run:

```bash
cargo test
```

Expected: all unit tests, integration tests, and doc tests pass.

- [ ] **Step 3: Build**

Run:

```bash
cargo build
```

Expected: `Finished dev profile` with exit code 0.

- [ ] **Step 4: Manual smoke check**

Run the app:

```bash
timeout 12s target/debug/larj-rust
```

Expected: app starts without panic. If the local display sandbox prevents launching, record the exact error and rely on `cargo test` and `cargo build` for this pass.

- [ ] **Step 5: Review touched files**

Run:

```bash
rg -n "kind =|include_hidden|match_file_name_only|exclude_dirs|include_extensions|exclude_extensions|SearchKind|backend_candidate_limit|filter_search_paths|search_kind_combo" src config tests
```

Expected: matches appear only in `src/config.rs`, `src/search.rs`, `src/ui.rs`, `config/settings.toml`, and `tests/search_provider.rs`.

---

## Self-Review Notes

- Spec coverage: Task 1 covers persisted defaults and compatibility; Task 2 covers shared filtering and provider consistency; Task 3 covers normalized settings save/load; Task 4 covers Chinese settings UI; Task 5 covers final verification.
- Scope check: file size, modification time, regex, and content search are intentionally excluded.
- Current workspace is not a git repository, so commit steps are intentionally replaced with verification and touched-file review.
