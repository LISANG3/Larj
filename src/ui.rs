#![allow(clippy::items_after_test_module)]

use std::{
    collections::{HashMap, HashSet},
    env,
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{bail, Result};
use eframe::egui;

use crate::config::{
    default_settings_path, load_settings, save_settings, CompositorIntegration, LauncherSettings,
    SearchKind, SearchProviderPreference, Settings, WindowPlacement,
};
use crate::fonts::{cjk_font_candidates, first_existing_font, font_face_index};
use crate::icons::resolve_icon_path;
use crate::launcher::{addable_desktop_apps, configured_apps, launch_app_entry, AppEntry};
use crate::layout::{
    launcher_window_dimensions, normalized_launcher_columns, normalized_launcher_rows,
    LAUNCHER_CARD_HEIGHT, LAUNCHER_HORIZONTAL_SPACING, LAUNCHER_VERTICAL_SPACING,
    MAX_LAUNCHER_COLUMNS, MAX_LAUNCHER_ROWS, MIN_LAUNCHER_COLUMNS, MIN_LAUNCHER_ROWS,
};
use crate::panel_state::{app_button_id, file_result_id, PanelMode};
use crate::platform::autostart;
use crate::platform::clipboard::{
    load_history_list, load_image_preview, restore_item, ClipboardImagePreview, ClipboardItem,
    ClipboardItemKind,
};
use crate::platform::compositor::{
    panel_is_active_window, read_startup_cursor_pos, try_apply_live_layout,
    try_apply_startup_placement, CursorPos,
};
use crate::platform::external_click::ExternalClickDetector;
use crate::platform::launcher::{discover_apps, open_path};
use crate::platform::search::{detect_provider_with_preference, search, SearchProvider};
use crate::search::{index_state, request_index_rebuild, SearchIndexState, SearchResult};

pub fn run() -> Result<()> {
    ensure_display_available()?;
    configure_winit_backend_for_hyprland();

    let settings = load_settings(&default_settings_path())?;
    let startup_cursor = startup_cursor_for_launch(
        env::var_os("LARJ_SKIP_STARTUP_PLACEMENT"),
        read_startup_cursor_pos,
    );
    let dimensions = launcher_window_dimensions(&settings.launcher);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([dimensions.width as f32, dimensions.height as f32])
            .with_title("Larj Rust")
            .with_app_id("larj-rust")
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top(),
        ..Default::default()
    };

    eframe::run_native(
        "Larj Rust",
        options,
        Box::new(move |cc| {
            install_cjk_font(&cc.egui_ctx);
            Box::new(LarjApp::with_startup_cursor(settings, startup_cursor))
        }),
    )
    .map_err(|err| anyhow::anyhow!(err.to_string()))
}

fn ensure_display_available() -> Result<()> {
    if display_env_available(env::var_os("WAYLAND_DISPLAY"), env::var_os("DISPLAY")) {
        Ok(())
    } else {
        bail!("no Linux display detected; set WAYLAND_DISPLAY or DISPLAY before starting Larj Rust")
    }
}

fn display_env_available(
    wayland_display: Option<std::ffi::OsString>,
    display: Option<std::ffi::OsString>,
) -> bool {
    wayland_display.is_some_and(|value| !value.is_empty())
        || display.is_some_and(|value| !value.is_empty())
}

fn configure_winit_backend_for_hyprland() {
    if should_prefer_x11_backend_for_hyprland(
        env::var_os("WINIT_UNIX_BACKEND"),
        env::var_os("XDG_CURRENT_DESKTOP"),
        env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
        env::var_os("DISPLAY"),
    ) {
        env::set_var("WINIT_UNIX_BACKEND", "x11");
    }
}

fn should_prefer_x11_backend_for_hyprland(
    existing_backend: Option<std::ffi::OsString>,
    current_desktop: Option<std::ffi::OsString>,
    hyprland_signature: Option<std::ffi::OsString>,
    display: Option<std::ffi::OsString>,
) -> bool {
    let backend_unset = existing_backend.is_none_or(|value| value.is_empty());
    let x11_available = display.is_some_and(|value| !value.is_empty());
    let hyprland_session = hyprland_signature.is_some_and(|value| !value.is_empty())
        || current_desktop
            .and_then(|value| value.into_string().ok())
            .is_some_and(|value| value.split(':').any(|item| item == "Hyprland"));

    backend_unset && x11_available && hyprland_session
}

fn should_hide_on_escape(escape_pressed: bool) -> bool {
    escape_pressed
}

fn should_submit_search_from_input(enter_pressed: bool, has_focus: bool, lost_focus: bool) -> bool {
    enter_pressed && (has_focus || lost_focus)
}

fn should_hide_on_external_click(
    had_focus: bool,
    currently_focused: bool,
    close_on_focus_loss: bool,
    external_mouse_down: bool,
    focus_loss_armed: bool,
) -> bool {
    focus_loss_armed
        && had_focus
        && !currently_focused
        && (close_on_focus_loss || external_mouse_down)
}

fn close_on_focus_loss_enabled(value: Option<std::ffi::OsString>) -> bool {
    !value.is_some_and(|value| value == "0" || value == "false")
}

fn startup_placement_enabled(skip_value: Option<std::ffi::OsString>) -> bool {
    !skip_value.is_some_and(|value| value == "1" || value == "true")
}

fn startup_cursor_for_launch(
    skip_value: Option<std::ffi::OsString>,
    read_cursor: impl FnOnce() -> Option<CursorPos>,
) -> Option<CursorPos> {
    if startup_placement_enabled(skip_value) {
        read_cursor()
    } else {
        None
    }
}

fn panel_background_fill() -> egui::Color32 {
    egui::Color32::from_rgb(255, 255, 255)
}

#[derive(Debug, Clone, Copy)]
struct LauncherCardMetrics {
    columns: usize,
    horizontal_spacing: f32,
    vertical_spacing: f32,
    card_height: f32,
    icon_box_size: f32,
}

fn launcher_card_metrics(columns: usize) -> LauncherCardMetrics {
    LauncherCardMetrics {
        columns: normalized_launcher_columns(columns),
        horizontal_spacing: LAUNCHER_HORIZONTAL_SPACING as f32,
        vertical_spacing: LAUNCHER_VERTICAL_SPACING as f32,
        card_height: LAUNCHER_CARD_HEIGHT as f32,
        icon_box_size: 42.0,
    }
}

fn launcher_grid_max_height(
    item_count: usize,
    metrics: LauncherCardMetrics,
    visible_rows: usize,
) -> f32 {
    let max_rows = normalized_launcher_rows(visible_rows);
    let rows = item_count
        .max(1)
        .div_ceil(metrics.columns)
        .clamp(1, max_rows);
    rows as f32 * metrics.card_height + rows.saturating_sub(1) as f32 * metrics.vertical_spacing
}

#[derive(Debug, Clone, Copy)]
struct SettingsRowStyle {
    min_height: f32,
    label_width: f32,
    control_width: f32,
    input_rounding: f32,
    value_background: Option<egui::Color32>,
}

fn settings_row_style() -> SettingsRowStyle {
    SettingsRowStyle {
        min_height: 38.0,
        label_width: 120.0,
        control_width: 220.0,
        input_rounding: 8.0,
        value_background: None,
    }
}

fn input_text_margin() -> egui::Margin {
    egui::Margin::symmetric(8.0, 4.0)
}

#[derive(Debug, Clone, Copy)]
struct SearchInputLayout {
    height: f32,
    text_height: f32,
    horizontal_padding: f32,
}

fn input_text_edit<'a>(value: &'a mut String) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(value)
        .font(egui::TextStyle::Body)
        .vertical_align(egui::Align::Center)
        .margin(input_text_margin())
}

fn search_input_layout() -> SearchInputLayout {
    SearchInputLayout {
        height: 38.0,
        text_height: 22.0,
        horizontal_padding: 8.0,
    }
}

const SEARCH_INPUT_HINT: &str = "搜索文件或文件夹";

#[derive(Debug, Clone, Copy)]
struct AppEditorLayout {
    base_height: f32,
    suggestion_max_height: f32,
    action_row_height: f32,
}

fn app_editor_layout() -> AppEditorLayout {
    AppEditorLayout {
        base_height: 316.0,
        suggestion_max_height: 148.0,
        action_row_height: 32.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppView {
    Launcher,
    Settings,
    AppEditor,
    Clipboard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppEditorMode {
    New,
    Existing(usize),
}

const FOCUS_LOSS_STARTUP_GRACE: Duration = Duration::from_millis(1000);
const CLIPBOARD_TEXTURE_CACHE_LIMIT: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppEditor {
    mode: AppEditorMode,
    name: String,
    exec: String,
    icon: String,
    args: String,
    is_folder: bool,
    prefer_activate_existing: bool,
}

#[derive(Debug)]
struct SearchJobMessage {
    id: u64,
    query: String,
    result: std::result::Result<Vec<SearchResult>, String>,
}

#[derive(Debug)]
struct ClipboardListMessage {
    result: std::result::Result<Vec<ClipboardItem>, String>,
}

#[derive(Debug)]
struct ClipboardPreviewMessage {
    raw_line: String,
    result: std::result::Result<Option<ClipboardImagePreview>, String>,
}

pub struct LarjApp {
    settings: Settings,
    provider: SearchProvider,
    query: String,
    results: Vec<SearchResult>,
    apps: Vec<AppEntry>,
    icon_cache: IconCache,
    status: String,
    mode: PanelMode,
    placement_applied: bool,
    startup_cursor: Option<CursorPos>,
    window_focus_seen: bool,
    focus_loss_armed_at: Instant,
    external_click_detector: ExternalClickDetector,
    close_on_focus_loss: bool,
    view: AppView,
    settings_roots: String,
    search_exclude_dirs: String,
    search_include_extensions: String,
    search_exclude_extensions: String,
    app_editor: Option<AppEditor>,
    desktop_suggestions: Vec<crate::desktop_entry::DesktopEntry>,
    clipboard_items: Vec<ClipboardItem>,
    clipboard_texture_cache: HashMap<String, egui::TextureHandle>,
    next_search_id: u64,
    pending_search_id: Option<u64>,
    search_tx: mpsc::Sender<SearchJobMessage>,
    search_rx: mpsc::Receiver<SearchJobMessage>,
    clipboard_list_tx: mpsc::Sender<ClipboardListMessage>,
    clipboard_list_rx: mpsc::Receiver<ClipboardListMessage>,
    clipboard_preview_tx: mpsc::Sender<ClipboardPreviewMessage>,
    clipboard_preview_rx: mpsc::Receiver<ClipboardPreviewMessage>,
    pending_clipboard_list: bool,
    pending_clipboard_previews: HashSet<String>,
}

#[derive(Default)]
struct IconCache {
    textures: HashMap<String, Option<egui::TextureHandle>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn display_env_accepts_wayland_or_x11() {
        assert!(display_env_available(
            Some(OsString::from("wayland-0")),
            None
        ));
        assert!(display_env_available(None, Some(OsString::from(":0"))));
    }

    #[test]
    fn display_env_rejects_missing_values() {
        assert!(!display_env_available(None, None));
        assert!(!display_env_available(Some(OsString::new()), None));
    }

    #[test]
    fn hyprland_prefers_x11_backend_when_backend_is_unset() {
        assert!(should_prefer_x11_backend_for_hyprland(
            None,
            Some(OsString::from("Hyprland")),
            None,
            Some(OsString::from(":1")),
        ));
        assert!(should_prefer_x11_backend_for_hyprland(
            None,
            None,
            Some(OsString::from("instance")),
            Some(OsString::from(":1")),
        ));
    }

    #[test]
    fn hyprland_backend_preference_respects_existing_or_missing_x11() {
        assert!(!should_prefer_x11_backend_for_hyprland(
            Some(OsString::from("wayland")),
            Some(OsString::from("Hyprland")),
            None,
            Some(OsString::from(":1")),
        ));
        assert!(!should_prefer_x11_backend_for_hyprland(
            None,
            Some(OsString::from("Hyprland")),
            None,
            None,
        ));
    }

    #[test]
    fn escape_requests_window_hide() {
        assert!(should_hide_on_escape(true));
        assert!(!should_hide_on_escape(false));
    }

    #[test]
    fn enter_submits_search_while_input_is_focused_or_committed() {
        assert!(should_submit_search_from_input(true, true, false));
        assert!(should_submit_search_from_input(true, false, true));
        assert!(!should_submit_search_from_input(false, true, false));
        assert!(!should_submit_search_from_input(true, false, false));
    }

    #[test]
    fn focus_loss_without_external_click_does_not_hide_panel() {
        assert!(!should_hide_on_external_click(
            false, false, false, false, true
        ));
        assert!(!should_hide_on_external_click(
            false, true, false, false, true
        ));
        assert!(!should_hide_on_external_click(
            true, true, false, false, true
        ));
        assert!(!should_hide_on_external_click(
            true, false, false, false, true
        ));
    }

    #[test]
    fn startup_mouse_state_before_first_focus_does_not_hide_panel() {
        assert!(!should_hide_on_external_click(
            false, false, false, true, true
        ));
        assert!(should_hide_on_external_click(
            true, false, false, true, true
        ));
    }

    #[test]
    fn startup_focus_jitter_does_not_hide_panel_before_guard_is_armed() {
        assert!(!should_hide_on_external_click(
            true, false, true, false, false
        ));
        assert!(should_hide_on_external_click(
            true, false, true, false, true
        ));
    }

    #[test]
    fn focus_loss_guard_allows_hypr_click_to_close_panel() {
        assert!(should_hide_on_external_click(
            true, false, true, false, true
        ));
    }

    #[test]
    fn close_on_focus_loss_env_defaults_on_and_accepts_disabled_values() {
        assert!(close_on_focus_loss_enabled(None));
        assert!(close_on_focus_loss_enabled(Some(OsString::from("1"))));
        assert!(close_on_focus_loss_enabled(Some(OsString::from("true"))));
        assert!(!close_on_focus_loss_enabled(Some(OsString::from("0"))));
        assert!(!close_on_focus_loss_enabled(Some(OsString::from("false"))));
    }

    #[test]
    fn startup_placement_can_be_disabled_for_prepositioned_launches() {
        assert!(!startup_placement_enabled(Some(OsString::from("1"))));
        assert!(!startup_placement_enabled(Some(OsString::from("true"))));
        assert!(startup_placement_enabled(None));
    }

    #[test]
    fn skipped_startup_placement_does_not_read_cursor() {
        let mut read = false;

        let cursor = startup_cursor_for_launch(Some(OsString::from("1")), || {
            read = true;
            Some(CursorPos { x: 100, y: 200 })
        });

        assert_eq!(cursor, None);
        assert!(!read);
    }

    #[test]
    fn startup_placement_reads_cursor_when_enabled() {
        let cursor = startup_cursor_for_launch(None, || Some(CursorPos { x: 100, y: 200 }));

        assert_eq!(cursor, Some(CursorPos { x: 100, y: 200 }));
    }

    #[test]
    fn app_opens_settings_page() {
        let mut app = LarjApp::new(Settings::default());

        app.open_settings();

        assert_eq!(app.view, AppView::Settings);
    }

    #[test]
    fn default_launcher_counts_clipboard_tile_before_add_tile() {
        let app = LarjApp::new(Settings::default());

        assert_eq!(app.launcher_item_count(), app.apps.len() + 2);
    }

    #[test]
    fn app_editor_opens_as_main_panel_view() {
        let mut app = LarjApp::new(Settings::default());

        app.open_new_app_editor();

        assert_eq!(app.view, AppView::AppEditor);
        assert!(app.app_editor.is_some());
    }

    #[test]
    fn app_editor_cancel_returns_to_launcher() {
        let mut app = LarjApp::new(Settings::default());
        app.open_new_app_editor();

        app.cancel_app_editor();

        assert_eq!(app.view, AppView::Launcher);
        assert!(app.app_editor.is_none());
        assert_eq!(app.status, "就绪");
    }

    #[test]
    fn app_requests_hide_after_external_click_while_unfocused() {
        let mut app = LarjApp::new(Settings::default());
        app.close_on_focus_loss = false;

        assert!(!app.observe_window_focus(false, false, true));
        assert!(!app.window_focus_seen);
        assert!(!app.observe_window_focus(true, false, true));
        assert!(app.window_focus_seen);
        assert!(!app.observe_window_focus(false, false, true));
        assert!(app.observe_window_focus(false, true, true));
    }

    #[test]
    fn app_requests_hide_after_focus_loss_when_guard_enabled() {
        let mut app = LarjApp::new(Settings::default());
        app.close_on_focus_loss = true;

        assert!(!app.observe_window_focus(true, false, true));
        assert!(app.observe_window_focus(false, false, true));
    }

    #[test]
    fn app_ignores_focus_loss_until_startup_guard_is_armed() {
        let mut app = LarjApp::new(Settings::default());
        app.close_on_focus_loss = true;

        assert!(!app.observe_window_focus(true, false, false));
        assert!(!app.observe_window_focus(false, false, false));
        assert!(app.observe_window_focus(false, false, true));
    }

    #[test]
    fn roots_text_trims_empty_items_and_keeps_default_when_empty() {
        assert_eq!(
            parse_roots_text(" ~/Downloads, , /tmp\n~/Projects "),
            vec!["~/Downloads", "/tmp", "~/Projects"]
        );
        assert_eq!(parse_roots_text(" , \n "), vec!["~"]);
    }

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

    #[test]
    fn search_kind_labels_are_chinese() {
        assert_eq!(search_kind_label(SearchKind::All), "全部");
        assert_eq!(search_kind_label(SearchKind::Files), "只文件");
        assert_eq!(search_kind_label(SearchKind::Folders), "只文件夹");
    }

    #[test]
    fn save_settings_page_writes_normalized_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut app = LarjApp::new(Settings::default());
        app.settings.launcher.columns = 6;
        app.settings.launcher.rows = 4;
        app.settings.search.max_results = 25;
        app.settings_roots = " /tmp, ~/Projects ".to_string();
        app.search_exclude_dirs = " target, .git\nnode_modules ".to_string();
        app.search_include_extensions = " .rs, md,,PY ".to_string();
        app.search_exclude_extensions = " lock\n tmp ".to_string();
        app.settings.search.kind = crate::config::SearchKind::Files;
        app.settings.search.include_hidden = false;
        app.settings.search.match_file_name_only = true;

        app.save_settings_to(&path);
        let loaded = load_settings(&path).unwrap();

        assert_eq!(loaded.launcher.columns, 6);
        assert_eq!(loaded.launcher.rows, 4);
        assert_eq!(loaded.search.max_results, 25);
        assert_eq!(loaded.search.fd_roots, vec!["/tmp", "~/Projects"]);
        assert_eq!(loaded.search.kind, crate::config::SearchKind::Files);
        assert!(!loaded.search.include_hidden);
        assert!(loaded.search.match_file_name_only);
        assert_eq!(
            loaded.search.exclude_dirs,
            vec!["target", ".git", "node_modules"]
        );
        assert_eq!(loaded.search.include_extensions, vec!["rs", "md", "py"]);
        assert_eq!(loaded.search.exclude_extensions, vec!["lock", "tmp"]);
        assert_eq!(app.status, "设置已保存");
    }

    #[test]
    fn launcher_uses_minimal_icon_grid_metrics() {
        let metrics = launcher_card_metrics(5);

        assert_eq!(metrics.columns, 5);
        assert_eq!(metrics.horizontal_spacing, 4.0);
        assert_eq!(metrics.vertical_spacing, 6.0);
        assert_eq!(metrics.card_height, 76.0);
        assert_eq!(metrics.icon_box_size, 42.0);
    }

    #[test]
    fn launcher_grid_height_matches_visible_rows() {
        let metrics = launcher_card_metrics(5);

        assert_eq!(launcher_grid_max_height(1, metrics, 3), 76.0);
        assert_eq!(launcher_grid_max_height(5, metrics, 3), 76.0);
        assert_eq!(launcher_grid_max_height(6, metrics, 3), 158.0);
        assert_eq!(launcher_grid_max_height(12, metrics, 3), 240.0);
        assert_eq!(launcher_grid_max_height(20, metrics, 3), 240.0);
    }

    #[test]
    fn launcher_grid_height_respects_configured_rows_and_columns() {
        let metrics = launcher_card_metrics(4);

        assert_eq!(metrics.columns, 4);
        assert_eq!(launcher_grid_max_height(8, metrics, 2), 158.0);
        assert_eq!(launcher_grid_max_height(12, metrics, 2), 158.0);
    }

    #[test]
    fn settings_rows_use_plain_values_not_decorative_bubbles() {
        let style = settings_row_style();

        assert_eq!(style.min_height, 38.0);
        assert_eq!(style.value_background, None);
        assert!(style.input_rounding <= 8.0);
    }

    #[test]
    fn text_inputs_use_centering_margin() {
        let margin = input_text_margin();

        assert_eq!(margin.left, 8.0);
        assert_eq!(margin.right, 8.0);
        assert_eq!(margin.top, 4.0);
        assert_eq!(margin.bottom, 4.0);
    }

    #[test]
    fn search_input_uses_centered_text_rect() {
        let layout = search_input_layout();

        assert_eq!(layout.height, 38.0);
        assert_eq!(layout.text_height, 22.0);
        assert_eq!(layout.horizontal_padding, 8.0);
        assert!(layout.text_height < layout.height);
    }

    #[test]
    fn search_hint_does_not_advertise_command_execution() {
        assert_eq!(SEARCH_INPUT_HINT, "搜索文件或文件夹");
        assert!(!SEARCH_INPUT_HINT.contains("命令"));
    }

    #[test]
    fn panel_background_is_white_when_content_is_short() {
        assert_eq!(
            panel_background_fill(),
            egui::Color32::from_rgb(255, 255, 255)
        );
    }

    #[test]
    fn editor_rejects_entry_without_panel_config_index() {
        let mut app = LarjApp::new(Settings::default());
        let source = AppEntry {
            name: "项目终端".to_string(),
            exec: "kitty --working-directory ~/Projects".to_string(),
            icon: Some("kitty".to_string()),
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
            custom_index: None,
        };

        app.open_app_editor(&source);

        assert!(app.app_editor.is_none());
        assert_eq!(app.status, "应用不在面板配置中");
    }

    #[test]
    fn editor_creates_shortcut_with_args_and_folder_flag() {
        let mut app = LarjApp::new(Settings::default());
        app.app_editor = Some(AppEditor {
            mode: AppEditorMode::New,
            name: "项目目录".to_string(),
            exec: "/tmp".to_string(),
            icon: "folder".to_string(),
            args: "--select".to_string(),
            is_folder: true,
            prefer_activate_existing: true,
        });

        assert!(app.save_app_editor());

        assert_eq!(app.settings.custom_apps.len(), 1);
        assert_eq!(app.settings.custom_apps[0].name, "项目目录");
        assert_eq!(app.settings.custom_apps[0].exec, "/tmp");
        assert_eq!(app.settings.custom_apps[0].icon.as_deref(), Some("folder"));
        assert_eq!(
            app.settings.custom_apps[0].args.as_deref(),
            Some("--select")
        );
        assert!(app.settings.custom_apps[0].is_folder);
        assert!(app.settings.custom_apps[0].prefer_activate_existing);
        assert_eq!(app.status, "已添加应用");
        assert_eq!(app.view, AppView::Launcher);
    }

    #[test]
    fn editor_rejects_duplicate_exec() {
        let mut settings = Settings::default();
        settings.custom_apps.push(crate::config::CustomApp {
            name: "已有".to_string(),
            exec: "kitty".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        let mut app = LarjApp::new(settings);
        app.app_editor = Some(AppEditor {
            mode: AppEditorMode::New,
            name: "kitty".to_string(),
            exec: "kitty".to_string(),
            icon: "kitty".to_string(),
            args: String::new(),
            is_folder: false,
            prefer_activate_existing: false,
        });

        assert!(!app.save_app_editor());

        assert_eq!(app.settings.custom_apps.len(), 1);
        assert_eq!(app.status, "应用已存在");
    }

    #[test]
    fn editor_updates_existing_custom_app() {
        let mut settings = Settings::default();
        settings.custom_apps.push(crate::config::CustomApp {
            name: "旧名称".to_string(),
            exec: "kitty".to_string(),
            icon: None,
            args: Some("--old".to_string()),
            is_folder: false,
            prefer_activate_existing: false,
        });
        let mut app = LarjApp::new(settings);
        app.app_editor = Some(AppEditor {
            mode: AppEditorMode::Existing(0),
            name: "新名称".to_string(),
            exec: "kitty --class larj".to_string(),
            icon: "kitty".to_string(),
            args: "--single-instance".to_string(),
            is_folder: true,
            prefer_activate_existing: true,
        });

        assert!(app.save_app_editor());

        assert_eq!(app.settings.custom_apps[0].name, "新名称");
        assert_eq!(app.settings.custom_apps[0].exec, "kitty --class larj");
        assert_eq!(app.settings.custom_apps[0].icon.as_deref(), Some("kitty"));
        assert_eq!(
            app.settings.custom_apps[0].args.as_deref(),
            Some("--single-instance")
        );
        assert!(app.settings.custom_apps[0].is_folder);
        assert!(app.settings.custom_apps[0].prefer_activate_existing);
    }

    #[test]
    fn custom_app_can_move_up_and_down() {
        let mut settings = Settings::default();
        settings.custom_apps.push(crate::config::CustomApp {
            name: "A".to_string(),
            exec: "a".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        settings.custom_apps.push(crate::config::CustomApp {
            name: "B".to_string(),
            exec: "b".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        let mut app = LarjApp::new(settings);

        assert!(app.move_custom_app(1, -1));
        assert_eq!(app.settings.custom_apps[0].name, "B");
        assert!(app.move_custom_app(0, 1));
        assert_eq!(app.settings.custom_apps[1].name, "B");
    }

    #[test]
    fn custom_app_delete_removes_matching_entry() {
        let mut settings = Settings::default();
        settings.custom_apps.push(crate::config::CustomApp {
            name: "A".to_string(),
            exec: "a".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        settings.custom_apps.push(crate::config::CustomApp {
            name: "B".to_string(),
            exec: "b".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        let mut app = LarjApp::new(settings);

        assert!(app.delete_custom_app(0));

        assert_eq!(app.settings.custom_apps.len(), 1);
        assert_eq!(app.settings.custom_apps[0].name, "B");
        assert_eq!(app.status, "已删除应用");
    }

    #[test]
    fn desktop_suggestion_populates_add_editor_fields() {
        let mut editor = AppEditor {
            mode: AppEditorMode::New,
            name: String::new(),
            exec: String::new(),
            icon: String::new(),
            args: "old".to_string(),
            is_folder: true,
            prefer_activate_existing: true,
        };
        let suggestion = crate::desktop_entry::DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: Some("kitty".to_string()),
        };

        apply_desktop_suggestion(&mut editor, &suggestion);

        assert_eq!(editor.name, "Kitty");
        assert_eq!(editor.exec, "kitty");
        assert_eq!(editor.icon, "kitty");
        assert!(editor.args.is_empty());
        assert!(!editor.is_folder);
        assert!(!editor.prefer_activate_existing);
    }

    #[test]
    fn visible_desktop_suggestions_are_filtered_by_name_or_exec() {
        let editor = AppEditor {
            mode: AppEditorMode::New,
            name: "term".to_string(),
            exec: String::new(),
            icon: String::new(),
            args: String::new(),
            is_folder: false,
            prefer_activate_existing: false,
        };
        let suggestions = vec![
            crate::desktop_entry::DesktopEntry {
                name: "Kitty Terminal".to_string(),
                exec: "kitty".to_string(),
                icon: None,
            },
            crate::desktop_entry::DesktopEntry {
                name: "Dolphin".to_string(),
                exec: "dolphin".to_string(),
                icon: None,
            },
        ];

        let visible = visible_desktop_suggestions(&editor, &suggestions);

        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].name, "Kitty Terminal");
    }

    #[test]
    fn visible_desktop_suggestions_do_not_drop_unfiltered_apps() {
        let editor = AppEditor {
            mode: AppEditorMode::New,
            name: String::new(),
            exec: String::new(),
            icon: String::new(),
            args: String::new(),
            is_folder: false,
            prefer_activate_existing: false,
        };
        let suggestions = (0..12)
            .map(|index| crate::desktop_entry::DesktopEntry {
                name: format!("App {index}"),
                exec: format!("app-{index}"),
                icon: None,
            })
            .collect::<Vec<_>>();

        let visible = visible_desktop_suggestions(&editor, &suggestions);

        assert_eq!(visible.len(), 12);
    }

    #[test]
    fn app_editor_layout_keeps_actions_visible_with_suggestions() {
        let layout = app_editor_layout();

        assert!(layout.action_row_height >= 32.0);
        assert!(layout.suggestion_max_height >= 140.0);
    }

    #[test]
    fn loaded_icon_image_trims_transparent_padding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("padded.png");
        let mut image = image::RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0]));
        for y in 4..12 {
            for x in 4..12 {
                image.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        image.save(&path).unwrap();

        let loaded = load_icon_image(&path).unwrap();

        assert_eq!(loaded.size, [8, 8]);
    }

    #[test]
    fn stale_search_response_does_not_replace_current_results() {
        let mut app = LarjApp::new(Settings::default());
        app.query = "new".to_string();
        app.pending_search_id = Some(2);
        app.results = vec![SearchResult {
            path: "/tmp/current".to_string(),
        }];

        assert!(!app.apply_search_message(SearchJobMessage {
            id: 1,
            query: "old".to_string(),
            result: Ok(vec![SearchResult {
                path: "/tmp/stale".to_string(),
            }]),
        }));

        assert_eq!(app.results[0].path, "/tmp/current");
    }

    #[test]
    fn search_response_for_changed_input_is_ignored() {
        let mut app = LarjApp::new(Settings::default());
        app.query = "changed".to_string();
        app.pending_search_id = Some(1);

        assert!(!app.apply_search_message(SearchJobMessage {
            id: 1,
            query: "submitted".to_string(),
            result: Ok(vec![SearchResult {
                path: "/tmp/submitted".to_string(),
            }]),
        }));

        assert!(app.results.is_empty());
    }

    #[test]
    fn clipboard_texture_cache_capacity_tracks_current_history_limit() {
        let keys = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        assert_eq!(clipboard_texture_cache_capacity(2, &keys), 2);
        assert_eq!(clipboard_texture_cache_capacity(50, &keys), 3);
    }

    #[test]
    fn icon_cache_prune_keeps_only_icons_still_used_by_apps() {
        let mut cache = IconCache::default();
        cache.textures.insert("keep".to_string(), None);
        cache.textures.insert("drop".to_string(), None);
        let apps = vec![AppEntry {
            name: "Keep".to_string(),
            exec: "keep".to_string(),
            icon: Some("keep".to_string()),
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
            custom_index: None,
        }];

        cache.prune_for_apps(&apps, true);

        assert!(cache.textures.contains_key("keep"));
        assert!(!cache.textures.contains_key("drop"));
    }
}

impl LarjApp {
    pub fn new(settings: Settings) -> Self {
        Self::with_startup_cursor(settings, None)
    }

    fn with_startup_cursor(settings: Settings, startup_cursor: Option<CursorPos>) -> Self {
        let provider = detect_provider_with_preference(settings.search.provider_preference);
        let discovered = discover_apps().unwrap_or_default();
        let apps = configured_apps(&discovered, &settings.custom_apps);
        let desktop_suggestions = addable_desktop_apps(&discovered, &settings.custom_apps);
        let settings_roots = roots_text(&settings.search.fd_roots);
        let search_exclude_dirs = search_list_text(&settings.search.exclude_dirs);
        let search_include_extensions = search_list_text(&settings.search.include_extensions);
        let search_exclude_extensions = search_list_text(&settings.search.exclude_extensions);
        let (search_tx, search_rx) = mpsc::channel();
        let (clipboard_list_tx, clipboard_list_rx) = mpsc::channel();
        let (clipboard_preview_tx, clipboard_preview_rx) = mpsc::channel();
        Self {
            settings,
            provider,
            query: String::new(),
            results: Vec::new(),
            apps,
            icon_cache: IconCache::default(),
            status: "就绪".to_string(),
            mode: PanelMode::Idle,
            placement_applied: false,
            startup_cursor,
            window_focus_seen: false,
            focus_loss_armed_at: Instant::now() + FOCUS_LOSS_STARTUP_GRACE,
            external_click_detector: ExternalClickDetector::default(),
            close_on_focus_loss: close_on_focus_loss_enabled(env::var_os(
                "LARJ_CLOSE_ON_FOCUS_LOSS",
            )),
            view: AppView::Launcher,
            settings_roots,
            search_exclude_dirs,
            search_include_extensions,
            search_exclude_extensions,
            app_editor: None,
            desktop_suggestions,
            clipboard_items: Vec::new(),
            clipboard_texture_cache: HashMap::new(),
            next_search_id: 1,
            pending_search_id: None,
            search_tx,
            search_rx,
            clipboard_list_tx,
            clipboard_list_rx,
            clipboard_preview_tx,
            clipboard_preview_rx,
            pending_clipboard_list: false,
            pending_clipboard_previews: HashSet::new(),
        }
    }

    fn refresh_apps(&mut self) {
        let discovered = discover_apps().unwrap_or_default();
        self.apps = configured_apps(&discovered, &self.settings.custom_apps);
        self.desktop_suggestions = addable_desktop_apps(&discovered, &self.settings.custom_apps);
        self.icon_cache
            .prune_for_apps(&self.apps, self.settings.clipboard.enabled);
    }

    fn observe_window_focus(
        &mut self,
        currently_focused: bool,
        external_mouse_down: bool,
        focus_loss_armed: bool,
    ) -> bool {
        let should_hide = should_hide_on_external_click(
            self.window_focus_seen,
            currently_focused,
            self.close_on_focus_loss,
            external_mouse_down,
            focus_loss_armed,
        );
        if currently_focused {
            self.window_focus_seen = true;
        }
        should_hide
    }

    fn panel_has_focus(&self, egui_focused: bool) -> bool {
        egui_focused || self.close_on_focus_loss && panel_is_active_window()
    }

    fn open_new_app_editor(&mut self) {
        self.app_editor = Some(AppEditor {
            mode: AppEditorMode::New,
            name: String::new(),
            exec: String::new(),
            icon: String::new(),
            args: String::new(),
            is_folder: false,
            prefer_activate_existing: false,
        });
        self.view = AppView::AppEditor;
        self.status = "添加应用".to_string();
    }

    fn open_app_editor(&mut self, source: &AppEntry) {
        let Some(index) = source.custom_index else {
            self.app_editor = None;
            self.status = "应用不在面板配置中".to_string();
            return;
        };
        self.app_editor = Some(AppEditor {
            mode: AppEditorMode::Existing(index),
            name: source.name.clone(),
            exec: source.exec.clone(),
            icon: source.icon.clone().unwrap_or_default(),
            args: source.args.clone().unwrap_or_default(),
            is_folder: source.is_folder,
            prefer_activate_existing: source.prefer_activate_existing,
        });
        self.view = AppView::AppEditor;
        self.status = "编辑应用".to_string();
    }

    fn save_app_editor(&mut self) -> bool {
        let Some(editor) = self.app_editor.take() else {
            return false;
        };

        let name = editor.name.trim().to_string();
        let exec = editor.exec.trim().to_string();
        if name.is_empty() || exec.is_empty() {
            self.status = "名称和命令不能为空".to_string();
            self.app_editor = Some(editor);
            return false;
        }

        let icon = match editor.icon.trim() {
            "" => None,
            icon => Some(icon.to_string()),
        };
        let args = match editor.args.trim() {
            "" => None,
            args => Some(args.to_string()),
        };
        let is_folder = editor.is_folder;
        let prefer_activate_existing = editor.prefer_activate_existing;

        let editing_index = match editor.mode {
            AppEditorMode::Existing(index) => Some(index),
            AppEditorMode::New => None,
        };
        if self
            .settings
            .custom_apps
            .iter()
            .enumerate()
            .any(|(index, app)| {
                Some(index) != editing_index
                    && app.exec.trim() == exec
                    && app.args.as_deref().unwrap_or("").trim() == args.as_deref().unwrap_or("")
                    && app.is_folder == is_folder
            })
        {
            self.status = "应用已存在".to_string();
            self.app_editor = Some(editor);
            return false;
        }

        match editing_index {
            Some(index) if index < self.settings.custom_apps.len() => {
                self.settings.custom_apps[index].name = name;
                self.settings.custom_apps[index].exec = exec;
                self.settings.custom_apps[index].icon = icon;
                self.settings.custom_apps[index].args = args;
                self.settings.custom_apps[index].is_folder = is_folder;
                self.settings.custom_apps[index].prefer_activate_existing =
                    prefer_activate_existing;
                self.status = "已更新应用".to_string();
            }
            Some(_) => {
                self.status = "应用不存在".to_string();
                return false;
            }
            None => {
                self.settings.custom_apps.push(crate::config::CustomApp {
                    name,
                    exec,
                    icon,
                    args,
                    is_folder,
                    prefer_activate_existing,
                });
                self.status = "已添加应用".to_string();
            }
        }
        self.refresh_apps();
        self.view = AppView::Launcher;
        true
    }

    fn cancel_app_editor(&mut self) {
        self.app_editor = None;
        self.view = AppView::Launcher;
        self.status = "就绪".to_string();
    }

    fn delete_custom_app(&mut self, index: usize) -> bool {
        if index >= self.settings.custom_apps.len() {
            return false;
        }
        self.settings.custom_apps.remove(index);
        self.refresh_apps();
        self.status = "已删除应用".to_string();
        true
    }

    fn move_custom_app(&mut self, index: usize, direction: isize) -> bool {
        let Some(new_index) = index.checked_add_signed(direction) else {
            return false;
        };
        if index >= self.settings.custom_apps.len() || new_index >= self.settings.custom_apps.len()
        {
            return false;
        }
        self.settings.custom_apps.swap(index, new_index);
        self.refresh_apps();
        self.status = "已调整应用顺序".to_string();
        true
    }

    fn open_settings(&mut self) {
        self.settings_roots = roots_text(&self.settings.search.fd_roots);
        self.search_exclude_dirs = search_list_text(&self.settings.search.exclude_dirs);
        self.search_include_extensions = search_list_text(&self.settings.search.include_extensions);
        self.search_exclude_extensions = search_list_text(&self.settings.search.exclude_extensions);
        self.view = AppView::Settings;
        self.status = "设置".to_string();
    }

    fn close_settings(&mut self) {
        self.view = AppView::Launcher;
        self.status = "就绪".to_string();
    }

    fn launcher_item_count(&self) -> usize {
        self.apps.len() + 1 + usize::from(self.settings.clipboard.enabled)
    }

    fn open_clipboard(&mut self, ctx: &egui::Context) {
        if !self.settings.clipboard.enabled {
            self.status = "剪贴板未启用".to_string();
            return;
        }
        let max_items = self.settings.clipboard.max_items;
        let tx = self.clipboard_list_tx.clone();
        let ctx = ctx.clone();
        self.pending_clipboard_list = true;
        self.pending_clipboard_previews.clear();
        self.clipboard_items.clear();
        self.clipboard_texture_cache.clear();
        self.view = AppView::Clipboard;
        self.status = "正在读取剪贴板".to_string();
        thread::spawn(move || {
            let result = load_history_list(max_items).map_err(|err| err.to_string());
            let _ = tx.send(ClipboardListMessage { result });
            ctx.request_repaint();
        });
    }

    fn select_clipboard_item(&mut self, index: usize) -> bool {
        let Some(item) = self.clipboard_items.get(index) else {
            self.status = "剪贴板项目不存在".to_string();
            return false;
        };

        match restore_item(&item.raw_line, self.settings.clipboard.auto_paste) {
            Ok(()) => {
                self.status = if self.settings.clipboard.auto_paste {
                    "已粘贴剪贴板内容".to_string()
                } else {
                    "已复制到剪贴板".to_string()
                };
                true
            }
            Err(err) => {
                self.status = format!("剪贴板恢复失败：{err}");
                false
            }
        }
    }

    fn save_settings_to(&mut self, path: &Path) {
        self.settings.launcher.columns =
            normalized_launcher_columns(self.settings.launcher.columns);
        self.settings.launcher.rows = normalized_launcher_rows(self.settings.launcher.rows);
        self.settings.clipboard.max_items = self.settings.clipboard.max_items.clamp(1, 100);
        self.settings.search.fd_roots = parse_roots_text(&self.settings_roots);
        self.settings.search.exclude_dirs =
            parse_search_list_text(&self.search_exclude_dirs, false);
        self.settings.search.include_extensions =
            parse_search_list_text(&self.search_include_extensions, true);
        self.settings.search.exclude_extensions =
            parse_search_list_text(&self.search_exclude_extensions, true);
        match save_settings(path, &self.settings) {
            Ok(()) => {
                self.settings_roots = roots_text(&self.settings.search.fd_roots);
                self.search_exclude_dirs = search_list_text(&self.settings.search.exclude_dirs);
                self.search_include_extensions =
                    search_list_text(&self.settings.search.include_extensions);
                self.search_exclude_extensions =
                    search_list_text(&self.settings.search.exclude_extensions);
                self.provider =
                    detect_provider_with_preference(self.settings.search.provider_preference);
                self.refresh_apps();
                self.status = "设置已保存".to_string();
            }
            Err(err) => {
                self.status = format!("保存失败：{err}");
            }
        }
    }

    fn set_autostart_enabled(&mut self, enabled: bool) {
        let previous = self.settings.autostart.enabled;
        self.settings.autostart.enabled = enabled;
        self.save_settings_to(&default_settings_path());
        if self.status != "设置已保存" {
            self.settings.autostart.enabled = previous;
            return;
        }

        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.status = if enabled {
                    "已开启开机自启".to_string()
                } else {
                    "已关闭开机自启".to_string()
                };
            }
            Err(err) => {
                self.settings.autostart.enabled = previous;
                let _ = save_settings(&default_settings_path(), &self.settings);
                self.status = format!("开机自启设置失败：{err}");
            }
        }
    }

    fn run_search(&mut self, ctx: &egui::Context) {
        if self.query.trim().is_empty() {
            self.mode = PanelMode::Idle;
            self.results.clear();
            self.pending_search_id = None;
            self.status = "就绪".to_string();
            return;
        }

        let query = self.query.trim().to_string();
        let provider = self.provider.clone();
        let settings = self.settings.search.clone();
        let id = self.next_search_id;
        self.next_search_id = self.next_search_id.saturating_add(1);
        self.pending_search_id = Some(id);
        self.mode = PanelMode::after_submit(&self.query);
        self.status = "搜索中".to_string();
        let tx = self.search_tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = search(&provider, &query, &settings).map_err(|err| err.to_string());
            let _ = tx.send(SearchJobMessage { id, query, result });
            ctx.request_repaint();
        });
    }

    fn poll_background_messages(&mut self) {
        while let Ok(message) = self.search_rx.try_recv() {
            self.apply_search_message(message);
        }
        while let Ok(message) = self.clipboard_list_rx.try_recv() {
            self.apply_clipboard_list_message(message);
        }
        while let Ok(message) = self.clipboard_preview_rx.try_recv() {
            self.apply_clipboard_preview_message(message);
        }
    }

    fn apply_search_message(&mut self, message: SearchJobMessage) -> bool {
        let id_matches = self.pending_search_id == Some(message.id);
        if id_matches {
            self.pending_search_id = None;
        }
        if !id_matches || self.query.trim() != message.query {
            return false;
        }

        match message.result {
            Ok(results) => {
                self.status = format!("{} 个结果", results.len());
                self.results = results;
                self.mode = PanelMode::Search;
            }
            Err(err) => {
                self.status = format!("搜索失败：{err}");
                self.results.clear();
            }
        }
        true
    }

    fn apply_clipboard_list_message(&mut self, message: ClipboardListMessage) -> bool {
        self.pending_clipboard_list = false;
        match message.result {
            Ok(items) => {
                self.clipboard_items = items;
                self.prune_clipboard_texture_cache();
                self.status = "剪贴板".to_string();
                true
            }
            Err(err) => {
                self.clipboard_items.clear();
                self.clipboard_texture_cache.clear();
                self.pending_clipboard_previews.clear();
                self.status = format!("剪贴板不可用：{err}");
                false
            }
        }
    }

    fn apply_clipboard_preview_message(&mut self, message: ClipboardPreviewMessage) -> bool {
        self.pending_clipboard_previews.remove(&message.raw_line);
        let Some(item) = self
            .clipboard_items
            .iter_mut()
            .find(|item| item.raw_line == message.raw_line)
        else {
            return false;
        };
        if let Ok(preview) = message.result {
            item.image_preview = preview;
            return item.image_preview.is_some();
        }
        false
    }

    fn request_clipboard_preview(&mut self, raw_line: &str, ctx: &egui::Context) {
        if !self.pending_clipboard_previews.insert(raw_line.to_string()) {
            return;
        }
        let raw_line = raw_line.to_string();
        let tx = self.clipboard_preview_tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = load_image_preview(&raw_line).map_err(|err| err.to_string());
            let _ = tx.send(ClipboardPreviewMessage { raw_line, result });
            ctx.request_repaint();
        });
    }

    fn prune_clipboard_texture_cache(&mut self) {
        let keys = self
            .clipboard_items
            .iter()
            .map(|item| item.raw_line.clone())
            .collect::<Vec<_>>();
        let capacity = clipboard_texture_cache_capacity(self.settings.clipboard.max_items, &keys);
        let keep = keys.into_iter().take(capacity).collect::<HashSet<_>>();
        self.clipboard_texture_cache
            .retain(|raw_line, _| keep.contains(raw_line));
    }

    fn sync_mode_from_query(&mut self) {
        if self.query.trim().is_empty() {
            self.mode = PanelMode::Idle;
            self.results.clear();
            self.pending_search_id = None;
            if self.status.starts_with("搜索失败")
                || self.status.ends_with("个结果")
                || self.status == "搜索中"
            {
                self.status = "就绪".to_string();
            }
        }
    }
}

impl eframe::App for LarjApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let currently_focused = self.panel_has_focus(ctx.input(|input| input.focused));
        let external_mouse_down =
            !currently_focused && self.external_click_detector.mouse_button_down();
        let focus_loss_armed = Instant::now() >= self.focus_loss_armed_at;
        if self.observe_window_focus(currently_focused, external_mouse_down, focus_loss_armed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.window_focus_seen && !currently_focused {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        if should_hide_on_escape(ctx.input(|input| input.key_pressed(egui::Key::Escape))) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if !self.placement_applied {
            if startup_placement_enabled(env::var_os("LARJ_SKIP_STARTUP_PLACEMENT")) {
                try_apply_startup_placement(&self.settings, self.startup_cursor);
            }
            self.startup_cursor = None;
            self.placement_applied = true;
        }

        apply_style(ctx);
        self.poll_background_messages();
        self.sync_mode_from_query();

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(panel_background_fill()))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 184))
                    .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                    .show(ui, |ui| match self.view {
                        AppView::Launcher => self.render_launcher(ui, ctx),
                        AppView::Settings => self.render_settings_page(ui, ctx),
                        AppView::AppEditor => self.render_app_editor_page(ui),
                        AppView::Clipboard => self.render_clipboard_page(ui, ctx),
                    });
            });
    }
}

impl LarjApp {
    fn render_launcher(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_search_row(ui, ctx);
        self.render_search_index_status(ui);
        ui.add_space(8.0);
        thin_separator(ui);
        ui.add_space(8.0);

        match self.mode {
            PanelMode::Idle => self.render_idle_grid(ui, ctx),
            PanelMode::Search => self.render_search_results(ui),
        }
    }

    fn render_search_row(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let available_width = ui.available_width();
        let search_width = (available_width - 134.0).max(170.0);
        let search_layout = search_input_layout();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let response = search_input_field(
                ui,
                &mut self.query,
                search_width,
                search_layout,
                SEARCH_INPUT_HINT,
            );
            let enter_pressed = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if should_submit_search_from_input(
                enter_pressed,
                response.has_focus(),
                response.lost_focus(),
            ) {
                self.run_search(ctx);
            }

            ui.push_id("search-button", |ui| {
                if ui
                    .add_sized([52.0, 38.0], panel_button("搜索", true))
                    .clicked()
                {
                    self.run_search(ctx);
                }
            });

            ui.push_id("settings-button", |ui| {
                if ui
                    .add_sized([64.0, 38.0], panel_button("设置", false))
                    .clicked()
                {
                    self.open_settings();
                }
            });
        });
    }

    fn render_idle_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let metrics = launcher_card_metrics(self.settings.launcher.columns);
        egui::ScrollArea::vertical()
            .max_height(launcher_grid_max_height(
                self.launcher_item_count(),
                metrics,
                self.settings.launcher.rows,
            ))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let tile_width = ((ui.available_width()
                    - metrics.horizontal_spacing * (metrics.columns as f32 - 1.0))
                    / metrics.columns as f32)
                    .max(84.0);
                egui::Grid::new("app-grid")
                    .num_columns(metrics.columns)
                    .spacing([metrics.horizontal_spacing, metrics.vertical_spacing])
                    .show(ui, |ui| {
                        let mut grid_index = 0;
                        if self.settings.clipboard.enabled {
                            ui.push_id("clipboard-app", |ui| {
                                if app_tile(
                                    ui,
                                    "剪贴板",
                                    Some("edit-paste"),
                                    tile_width,
                                    &mut self.icon_cache,
                                )
                                .clicked()
                                {
                                    self.open_clipboard(ctx);
                                }
                            });
                            grid_index += 1;
                            if grid_index % metrics.columns == 0 {
                                ui.end_row();
                            }
                        }

                        let apps = self.apps.clone();
                        for (index, app) in apps.into_iter().enumerate() {
                            let id = app_button_id(index, &app.exec);
                            ui.push_id(id, |ui| {
                                let response = app_tile(
                                    ui,
                                    &app.name,
                                    app.icon.as_deref(),
                                    tile_width,
                                    &mut self.icon_cache,
                                );
                                if response.clicked() {
                                    if let Err(err) = launch_app_entry(&app) {
                                        self.status = format!("启动失败：{err}");
                                    }
                                }
                                response.context_menu(|ui| {
                                    ui.set_min_width(132.0);
                                    if let Some(custom_index) = app.custom_index {
                                        if ui.button("编辑").clicked() {
                                            self.open_app_editor(&app);
                                            ui.close_menu();
                                        }
                                        if ui.button("重命名").clicked() {
                                            self.open_app_editor(&app);
                                            ui.close_menu();
                                        }
                                        if ui.button("删除").clicked() {
                                            if self.delete_custom_app(custom_index) {
                                                self.save_settings_to(&default_settings_path());
                                            }
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if ui.button("上移").clicked() {
                                            if self.move_custom_app(custom_index, -1) {
                                                self.save_settings_to(&default_settings_path());
                                            }
                                            ui.close_menu();
                                        }
                                        if ui.button("下移").clicked() {
                                            if self.move_custom_app(custom_index, 1) {
                                                self.save_settings_to(&default_settings_path());
                                            }
                                            ui.close_menu();
                                        }
                                    }
                                });
                            });
                            grid_index += 1;
                            if grid_index % metrics.columns == 0 {
                                ui.end_row();
                            }
                        }
                        let add_index = self.apps.len();
                        ui.push_id(format!("app-add-{add_index}"), |ui| {
                            if add_tile(ui, tile_width).clicked() {
                                self.open_new_app_editor();
                            }
                        });
                    });
            });
    }

    fn render_search_index_status(&mut self, ui: &mut egui::Ui) {
        match index_state() {
            SearchIndexState::Idle | SearchIndexState::Ready { .. } => {}
            SearchIndexState::Building { .. } => {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("正在建立搜索索引")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(96, 112, 134)),
                );
            }
            SearchIndexState::Error { msg } => {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("搜索索引错误：{msg}"))
                            .size(12.0)
                            .color(egui::Color32::from_rgb(138, 63, 53)),
                    );
                    if ui.button("重试").clicked() {
                        match request_index_rebuild() {
                            Ok(()) => self.status = "已开始重建搜索索引".to_string(),
                            Err(err) => self.status = format!("重建索引失败：{err}"),
                        }
                    }
                });
            }
        }
    }

    fn render_search_results(&mut self, ui: &mut egui::Ui) {
        egui::Frame::none()
            .inner_margin(egui::Margin::same(0.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(262.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.results.is_empty() {
                            empty_state(ui, "没有结果");
                            return;
                        }

                        for (index, result) in self.results.iter().enumerate() {
                            let id = file_result_id(index, &result.path);
                            ui.push_id(id, |ui| {
                                if result_row(ui, &result.path).clicked() {
                                    if let Err(err) = open_path(&result.path) {
                                        self.status = format!("打开失败：{err}");
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
            });
    }

    fn render_clipboard_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add_sized([70.0, 36.0], panel_button("返回", false))
                .clicked()
            {
                self.view = AppView::Launcher;
                self.status = "就绪".to_string();
            }
            let title_width = (ui.available_width() - 148.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(title_width, 36.0),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.label(
                        egui::RichText::new("剪贴板")
                            .strong()
                            .size(18.0)
                            .color(egui::Color32::from_rgb(31, 42, 62)),
                    );
                },
            );
            if ui
                .add_sized([66.0, 36.0], panel_button("刷新", false))
                .clicked()
            {
                self.open_clipboard(ctx);
            }
        });

        ui.add_space(12.0);
        egui::ScrollArea::vertical()
            .max_height(ui.available_height().max(180.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.clipboard_items.is_empty() {
                    empty_state(ui, "没有剪贴板历史");
                    return;
                }

                let items = self.clipboard_items.clone();
                for (index, item) in items.iter().enumerate() {
                    let texture = self.clipboard_image_texture(ctx, item);
                    ui.push_id(format!("clipboard-{index}"), |ui| {
                        if clipboard_row(ui, item, texture.as_ref()).clicked()
                            && self.select_clipboard_item(index)
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.add_space(6.0);
                }
            });
    }

    fn clipboard_image_texture(
        &mut self,
        ctx: &egui::Context,
        item: &ClipboardItem,
    ) -> Option<egui::TextureHandle> {
        if !matches!(item.kind, ClipboardItemKind::Image { .. }) {
            return None;
        }
        if let Some(texture) = self.clipboard_texture_cache.get(&item.raw_line) {
            return Some(texture.clone());
        }
        let Some(preview) = item.image_preview.as_ref() else {
            self.request_clipboard_preview(&item.raw_line, ctx);
            return None;
        };

        let image = egui::ColorImage::from_rgba_unmultiplied(
            [preview.width, preview.height],
            &preview.rgba,
        );
        let texture = ctx.load_texture(
            format!("clipboard-image-{}", self.clipboard_texture_cache.len()),
            image,
            egui::TextureOptions::LINEAR,
        );
        self.clipboard_texture_cache
            .insert(item.raw_line.clone(), texture.clone());
        self.prune_clipboard_texture_cache();
        Some(texture)
    }

    fn render_settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add_sized([70.0, 36.0], panel_button("返回", false))
                .clicked()
            {
                self.close_settings();
            }
            let title_width = (ui.available_width() - 74.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(title_width, 36.0),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.label(
                        egui::RichText::new("设置")
                            .strong()
                            .size(18.0)
                            .color(egui::Color32::from_rgb(31, 42, 62)),
                    );
                },
            );
            if ui
                .add_sized([66.0, 36.0], panel_button("保存", true))
                .clicked()
            {
                self.save_settings_to(&default_settings_path());
                let dimensions = launcher_window_dimensions(&self.settings.launcher);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    dimensions.width as f32,
                    dimensions.height as f32,
                )));
                try_apply_live_layout(&self.settings);
            }
        });

        ui.add_space(12.0);
        let settings_scroll_height = ui.available_height().max(160.0);
        egui::ScrollArea::vertical()
            .max_height(settings_scroll_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                settings_group(ui, "窗口", |ui| {
                    setting_row(ui, "弹出位置", |ui| {
                        placement_combo(ui, &mut self.settings.window.placement);
                    });
                    setting_row(ui, "窗口集成", |ui| {
                        compositor_combo(ui, &mut self.settings.window.compositor_integration);
                    });
                });

                ui.add_space(10.0);
                settings_group(ui, "应用排列", |ui| {
                    setting_row(ui, "列数", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.launcher.columns)
                                .clamp_range(MIN_LAUNCHER_COLUMNS..=MAX_LAUNCHER_COLUMNS)
                                .speed(1.0),
                        );
                    });
                    setting_row(ui, "行数", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.launcher.rows)
                                .clamp_range(MIN_LAUNCHER_ROWS..=MAX_LAUNCHER_ROWS)
                                .speed(1.0),
                        );
                    });
                });

                ui.add_space(10.0);
                settings_group(ui, "系统", |ui| {
                    setting_row(ui, "开机自启", |ui| {
                        let mut enabled = self.settings.autostart.enabled;
                        if ui.checkbox(&mut enabled, "").changed() {
                            self.set_autostart_enabled(enabled);
                        }
                    });
                });

                ui.add_space(10.0);
                settings_group(ui, "剪贴板", |ui| {
                    setting_row(ui, "启用", |ui| {
                        ui.checkbox(&mut self.settings.clipboard.enabled, "");
                    });
                    setting_row(ui, "最大条数", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.clipboard.max_items)
                                .clamp_range(1..=100)
                                .speed(1.0),
                        );
                    });
                    setting_row(ui, "自动粘贴", |ui| {
                        ui.checkbox(&mut self.settings.clipboard.auto_paste, "");
                    });
                });

                ui.add_space(10.0);
                settings_group(ui, "搜索", |ui| {
                    setting_row(ui, "最大结果", |ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.settings.search.max_results)
                                .clamp_range(5..=200)
                                .speed(2.0),
                        );
                    });
                    setting_row(ui, "搜索工具", |ui| {
                        provider_combo(ui, &mut self.settings.search.provider_preference);
                    });
                    setting_row(ui, "搜索根目录", |ui| {
                        ui.add_sized(
                            [ui.available_width(), 32.0],
                            input_text_edit(&mut self.settings_roots),
                        );
                    });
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
                });
            });
    }

    fn render_app_editor_page(&mut self, ui: &mut egui::Ui) {
        if self.app_editor.is_none() {
            self.view = AppView::Launcher;
            return;
        }

        enum EditorAction {
            None,
            Save,
            Cancel,
        }

        let mut action = EditorAction::None;
        let title = match self.app_editor.as_ref().map(|editor| &editor.mode) {
            Some(AppEditorMode::Existing(_)) => "编辑应用",
            _ => "添加应用",
        };
        let layout = app_editor_layout();
        let add_suggestions = match self.app_editor.as_ref().map(|editor| &editor.mode) {
            Some(AppEditorMode::New) => self.desktop_suggestions.clone(),
            _ => Vec::new(),
        };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add_sized(
                    [68.0, layout.action_row_height],
                    panel_button("返回", false),
                )
                .clicked()
            {
                action = EditorAction::Cancel;
            }
            let title_width = (ui.available_width() - 78.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(title_width, layout.action_row_height),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .strong()
                            .size(18.0)
                            .color(egui::Color32::from_rgb(31, 42, 62)),
                    );
                },
            );
            if ui
                .add_sized([66.0, layout.action_row_height], panel_button("保存", true))
                .clicked()
            {
                action = EditorAction::Save;
            }
        });
        ui.add_space(8.0);
        thin_separator(ui);
        ui.add_space(8.0);

        let body_height = ui.available_height().max(160.0).min(layout.base_height);
        egui::ScrollArea::vertical()
            .max_height(body_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let Some(editor) = self.app_editor.as_mut() else {
                    return;
                };
                editor_text_row(ui, "名称", &mut editor.name);
                ui.add_space(8.0);
                editor_text_row(ui, "命令/路径", &mut editor.exec);
                ui.add_space(8.0);
                editor_text_row(ui, "参数", &mut editor.args);
                ui.add_space(8.0);
                editor_text_row(ui, "图标", &mut editor.icon);
                ui.add_space(8.0);
                ui.checkbox(&mut editor.is_folder, "作为文件夹打开");
                ui.add_space(6.0);
                ui.checkbox(&mut editor.prefer_activate_existing, "优先激活已有窗口");
                if matches!(editor.mode, AppEditorMode::New) && !add_suggestions.is_empty() {
                    ui.add_space(10.0);
                    thin_separator(ui);
                    ui.add_space(8.0);
                    render_desktop_suggestion_picker(
                        ui,
                        editor,
                        &add_suggestions,
                        layout.suggestion_max_height,
                    );
                }
            });

        match action {
            EditorAction::Save => {
                if self.save_app_editor() {
                    let editor_status = self.status.clone();
                    self.save_settings_to(&default_settings_path());
                    if self.status == "设置已保存" {
                        self.status = editor_status;
                    }
                }
            }
            EditorAction::Cancel => {
                self.cancel_app_editor();
            }
            EditorAction::None => {}
        }
    }
}

fn panel_button(label: &'static str, primary: bool) -> egui::Button<'static> {
    let (fill, stroke, color) = if primary {
        (
            egui::Color32::from_rgb(236, 242, 255),
            egui::Color32::from_rgb(165, 185, 255),
            egui::Color32::from_rgb(47, 85, 197),
        )
    } else {
        (
            egui::Color32::from_rgb(251, 253, 255),
            egui::Color32::from_rgb(222, 229, 239),
            egui::Color32::from_rgb(44, 62, 80),
        )
    };
    egui::Button::new(egui::RichText::new(label).strong().size(13.0).color(color))
        .rounding(egui::Rounding::same(10.0))
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
}

fn thin_separator(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.center().y),
                egui::pos2(rect.right(), rect.center().y),
            ],
            egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 231, 241)),
        );
    }
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 76.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            egui::Rounding::same(12.0),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 150),
            egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 231, 241)),
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(13.0),
            egui::Color32::from_rgb(96, 112, 134),
        );
    }
}

fn editor_text_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        ui.add_sized(
            [64.0, 32.0],
            egui::Label::new(
                egui::RichText::new(label)
                    .size(12.0)
                    .color(egui::Color32::from_rgb(96, 112, 134)),
            ),
        );
        ui.add_sized([ui.available_width(), 32.0], input_text_edit(value));
    });
}

fn search_input_field(
    ui: &mut egui::Ui,
    value: &mut String,
    width: f32,
    layout: SearchInputLayout,
    hint: &str,
) -> egui::Response {
    let id = ui.make_persistent_id("launcher-search-input");
    let (rect, background_response) =
        ui.allocate_exact_size(egui::vec2(width, layout.height), egui::Sense::click());
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    let stroke = if has_focus {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(145, 168, 255))
    } else {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(222, 229, 239))
    };

    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            egui::Rounding::same(10.0),
            egui::Color32::from_rgb(252, 254, 255),
            stroke,
        );
        if value.is_empty() {
            let hint_pos = egui::pos2(
                rect.left() + layout.horizontal_padding,
                rect.center().y - 0.5,
            );
            ui.painter().text(
                hint_pos,
                egui::Align2::LEFT_CENTER,
                hint,
                egui::FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            );
        }
    }

    let text_rect = egui::Rect::from_center_size(
        rect.center(),
        egui::vec2(
            (rect.width() - layout.horizontal_padding * 2.0).max(16.0),
            layout.text_height,
        ),
    );
    let response = ui.put(
        text_rect,
        egui::TextEdit::singleline(value)
            .id(id)
            .font(egui::TextStyle::Body)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .vertical_align(egui::Align::Center)
            .desired_width(text_rect.width())
            .clip_text(true),
    );
    if background_response.clicked() && !response.has_focus() {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    response.union(background_response)
}

fn apply_desktop_suggestion(
    editor: &mut AppEditor,
    suggestion: &crate::desktop_entry::DesktopEntry,
) {
    editor.name = suggestion.name.clone();
    editor.exec = suggestion.exec.clone();
    editor.icon = suggestion.icon.clone().unwrap_or_default();
    editor.args.clear();
    editor.is_folder = false;
    editor.prefer_activate_existing = false;
}

fn render_desktop_suggestion_picker(
    ui: &mut egui::Ui,
    editor: &mut AppEditor,
    suggestions: &[crate::desktop_entry::DesktopEntry],
    max_height: f32,
) {
    ui.label(
        egui::RichText::new("已安装应用")
            .size(12.0)
            .strong()
            .color(egui::Color32::from_rgb(74, 91, 121)),
    );
    ui.add_space(4.0);
    let visible = visible_desktop_suggestions(editor, suggestions);
    egui::ScrollArea::vertical()
        .max_height(max_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if visible.is_empty() {
                ui.label(
                    egui::RichText::new("无匹配应用")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(96, 112, 134)),
                );
                return;
            }

            for suggestion in visible {
                if desktop_suggestion_row(ui, suggestion).clicked() {
                    apply_desktop_suggestion(editor, suggestion);
                }
                ui.add_space(3.0);
            }
        });
}

fn visible_desktop_suggestions<'a>(
    editor: &AppEditor,
    suggestions: &'a [crate::desktop_entry::DesktopEntry],
) -> Vec<&'a crate::desktop_entry::DesktopEntry> {
    let term = editor.name.trim().to_lowercase();
    suggestions
        .iter()
        .filter(|entry| {
            term.is_empty()
                || entry.name.to_lowercase().contains(&term)
                || entry.exec.to_lowercase().contains(&term)
        })
        .collect()
}

fn desktop_suggestion_row(
    ui: &mut egui::Ui,
    suggestion: &crate::desktop_entry::DesktopEntry,
) -> egui::Response {
    let width = ui.available_width();
    let height = 34.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            egui::Color32::from_rgb(248, 251, 255)
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect(
            rect,
            egui::Rounding::same(8.0),
            fill,
            egui::Stroke::new(
                1.0,
                if response.hovered() {
                    egui::Color32::from_rgb(213, 223, 238)
                } else {
                    egui::Color32::TRANSPARENT
                },
            ),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            icon_letter(&suggestion.name),
            egui::FontId::proportional(13.0),
            accent_color(&suggestion.name),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 30.0, rect.top() + 12.0),
            egui::Align2::LEFT_CENTER,
            truncate_label(&suggestion.name, 24),
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(31, 42, 62),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 30.0, rect.top() + 26.0),
            egui::Align2::LEFT_CENTER,
            truncate_label(&suggestion.exec, 46),
            egui::FontId::proportional(10.0),
            egui::Color32::from_rgb(96, 112, 134),
        );
    }
    response
}

impl IconCache {
    fn texture_for(
        &mut self,
        ctx: &egui::Context,
        icon: Option<&str>,
    ) -> Option<&egui::TextureHandle> {
        let icon = icon?.trim();
        if icon.is_empty() {
            return None;
        }

        if !self.textures.contains_key(icon) {
            let texture = load_icon_texture(ctx, icon);
            self.textures.insert(icon.to_string(), texture);
        }

        self.textures.get(icon).and_then(Option::as_ref)
    }

    fn prune_for_apps(&mut self, apps: &[AppEntry], clipboard_enabled: bool) {
        let mut keep = apps
            .iter()
            .filter_map(|app| app.icon.as_deref())
            .map(str::trim)
            .filter(|icon| !icon.is_empty())
            .map(ToOwned::to_owned)
            .collect::<HashSet<_>>();
        if clipboard_enabled {
            keep.insert("edit-paste".to_string());
        }
        self.textures.retain(|icon, _| keep.contains(icon));
    }
}

fn clipboard_texture_cache_capacity(max_items: usize, current_keys: &[String]) -> usize {
    current_keys
        .len()
        .min(max_items)
        .min(CLIPBOARD_TEXTURE_CACHE_LIMIT)
}

fn load_icon_texture(ctx: &egui::Context, icon: &str) -> Option<egui::TextureHandle> {
    let path = resolve_icon_path(icon)?;
    let image = load_icon_image(&path)?;
    Some(ctx.load_texture(
        format!("larj-icon:{}", path.display()),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

fn load_icon_image(path: &Path) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let image = trim_transparent_padding(image);
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}

fn trim_transparent_padding(image: image::RgbaImage) -> image::RgbaImage {
    let (width, height) = image.dimensions();
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut found = false;

    for y in 0..height {
        for x in 0..width {
            if image.get_pixel(x, y).0[3] == 0 {
                continue;
            }
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }

    if !found {
        return image;
    }

    image::imageops::crop_imm(&image, min_x, min_y, max_x - min_x + 1, max_y - min_y + 1).to_image()
}

fn app_tile(
    ui: &mut egui::Ui,
    name: &str,
    icon: Option<&str>,
    width: f32,
    icon_cache: &mut IconCache,
) -> egui::Response {
    let metrics = launcher_card_metrics(LauncherSettings::default().columns);
    let height = metrics.card_height;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let accent = accent_color(name);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 28.0),
            egui::vec2(metrics.icon_box_size, metrics.icon_box_size),
        );

        if let Some(texture) = icon_cache.texture_for(ui.ctx(), icon) {
            ui.painter().image(
                texture.id(),
                icon_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            ui.painter().text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon_letter(name),
                egui::FontId::proportional(22.0),
                accent,
            );
        }
        ui.painter().text(
            egui::pos2(rect.center().x, rect.top() + 68.0),
            egui::Align2::CENTER_CENTER,
            truncate_label(name, 14),
            egui::FontId::proportional(11.5),
            if response.hovered() {
                egui::Color32::from_rgb(47, 85, 197)
            } else {
                egui::Color32::from_rgb(31, 42, 62)
            },
        );
    }
    response
}

fn add_tile(ui: &mut egui::Ui, width: f32) -> egui::Response {
    let metrics = launcher_card_metrics(LauncherSettings::default().columns);
    let height = metrics.card_height;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 28.0),
            egui::vec2(metrics.icon_box_size, metrics.icon_box_size),
        );
        ui.painter().text(
            icon_rect.center(),
            egui::Align2::CENTER_CENTER,
            "+",
            egui::FontId::proportional(26.0),
            if response.hovered() {
                egui::Color32::from_rgb(47, 85, 197)
            } else {
                egui::Color32::from_rgb(71, 85, 105)
            },
        );
        ui.painter().text(
            egui::pos2(rect.center().x, rect.top() + 68.0),
            egui::Align2::CENTER_CENTER,
            "添加",
            egui::FontId::proportional(11.5),
            if response.hovered() {
                egui::Color32::from_rgb(47, 85, 197)
            } else {
                egui::Color32::from_rgb(71, 85, 105)
            },
        );
    }
    response
}

fn result_row(ui: &mut egui::Ui, path: &str) -> egui::Response {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            egui::Color32::from_rgb(255, 255, 255)
        } else {
            egui::Color32::from_rgb(252, 254, 255)
        };
        ui.painter().rect(
            rect,
            egui::Rounding::same(12.0),
            fill,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 231, 241)),
        );

        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(34.0, 34.0),
        );
        ui.painter().rect(
            badge_rect,
            egui::Rounding::same(10.0),
            egui::Color32::from_rgb(238, 243, 255),
            egui::Stroke::NONE,
        );
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            file_badge(path),
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(47, 85, 197),
        );
        let name = Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(path);
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 17.0),
            egui::Align2::LEFT_CENTER,
            truncate_label(name, 38),
            egui::FontId::proportional(12.5),
            egui::Color32::from_rgb(30, 41, 59),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 33.0),
            egui::Align2::LEFT_CENTER,
            truncate_label(path, 78),
            egui::FontId::proportional(10.5),
            egui::Color32::from_rgb(96, 112, 134),
        );
    }
    response
}

fn clipboard_row(
    ui: &mut egui::Ui,
    item: &ClipboardItem,
    image: Option<&egui::TextureHandle>,
) -> egui::Response {
    let Some(image) = image else {
        return result_row(ui, &item.preview);
    };

    let width = ui.available_width();
    let height = 88.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            egui::Color32::from_rgb(255, 255, 255)
        } else {
            egui::Color32::from_rgb(252, 254, 255)
        };
        ui.painter().rect(
            rect,
            egui::Rounding::same(12.0),
            fill,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(224, 231, 241)),
        );

        let thumb_bounds = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.top() + 10.0),
            egui::vec2(92.0, 68.0),
        );
        ui.painter().rect(
            thumb_bounds,
            egui::Rounding::same(8.0),
            egui::Color32::from_rgb(238, 243, 255),
            egui::Stroke::NONE,
        );
        let image_rect = image_fit_rect(thumb_bounds.shrink(5.0), image.size_vec2());
        ui.painter().image(
            image.id(),
            image_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );

        ui.painter().text(
            egui::pos2(rect.left() + 116.0, rect.top() + 31.0),
            egui::Align2::LEFT_CENTER,
            "图片",
            egui::FontId::proportional(13.5),
            egui::Color32::from_rgb(30, 41, 59),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 116.0, rect.top() + 55.0),
            egui::Align2::LEFT_CENTER,
            truncate_label(&item.preview, 52),
            egui::FontId::proportional(11.5),
            egui::Color32::from_rgb(96, 112, 134),
        );
    }
    response
}

fn image_fit_rect(bounds: egui::Rect, image_size: egui::Vec2) -> egui::Rect {
    let scale = (bounds.width() / image_size.x)
        .min(bounds.height() / image_size.y)
        .min(1.0);
    egui::Rect::from_center_size(bounds.center(), image_size * scale)
}

fn settings_group(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(egui::Color32::from_rgb(252, 254, 255))
        .rounding(egui::Rounding::same(13.0))
        .stroke(egui::Stroke::new(
            1.0,
            egui::Color32::from_rgb(224, 231, 241),
        ))
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin {
                    left: 12.0,
                    right: 12.0,
                    top: 10.0,
                    bottom: 8.0,
                })
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(31, 42, 62)),
                    );
                });
            add_contents(ui);
        });
}

fn setting_row(ui: &mut egui::Ui, label: &str, add_control: impl FnOnce(&mut egui::Ui)) {
    let style = settings_row_style();
    let width = ui.available_width();
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(width, style.min_height), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 12.0, rect.top()),
                egui::pos2(rect.right() - 12.0, rect.top()),
            ],
            egui::Stroke::new(1.0, egui::Color32::from_rgb(236, 241, 247)),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(96, 112, 134),
        );
    }

    let control_rect = egui::Rect::from_min_max(
        egui::pos2(
            (rect.right() - 12.0 - style.control_width).max(rect.left() + 12.0 + style.label_width),
            rect.top() + 3.0,
        ),
        egui::pos2(rect.right() - 12.0, rect.bottom() - 3.0),
    );
    if let Some(fill) = style.value_background {
        ui.painter().rect_filled(
            control_rect,
            egui::Rounding::same(style.input_rounding),
            fill,
        );
    }
    let mut child = ui.child_ui(
        control_rect,
        egui::Layout::right_to_left(egui::Align::Center),
    );
    add_control(&mut child);
}

fn placement_combo(ui: &mut egui::Ui, value: &mut WindowPlacement) {
    egui::ComboBox::from_id_source("placement-combo")
        .selected_text(placement_label(*value))
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                value,
                WindowPlacement::Auto,
                placement_label(WindowPlacement::Auto),
            );
            ui.selectable_value(
                value,
                WindowPlacement::Center,
                placement_label(WindowPlacement::Center),
            );
            ui.selectable_value(
                value,
                WindowPlacement::Mouse,
                placement_label(WindowPlacement::Mouse),
            );
        });
}

fn compositor_combo(ui: &mut egui::Ui, value: &mut CompositorIntegration) {
    egui::ComboBox::from_id_source("compositor-combo")
        .selected_text(compositor_label(*value))
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                value,
                CompositorIntegration::Auto,
                compositor_label(CompositorIntegration::Auto),
            );
            ui.selectable_value(
                value,
                CompositorIntegration::None,
                compositor_label(CompositorIntegration::None),
            );
            ui.selectable_value(
                value,
                CompositorIntegration::Hyprland,
                compositor_label(CompositorIntegration::Hyprland),
            );
        });
}

fn provider_combo(ui: &mut egui::Ui, value: &mut SearchProviderPreference) {
    egui::ComboBox::from_id_source("provider-combo")
        .selected_text(provider_label(*value))
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                value,
                SearchProviderPreference::Auto,
                provider_label(SearchProviderPreference::Auto),
            );
            ui.selectable_value(
                value,
                SearchProviderPreference::Plocate,
                provider_label(SearchProviderPreference::Plocate),
            );
            ui.selectable_value(
                value,
                SearchProviderPreference::Fd,
                provider_label(SearchProviderPreference::Fd),
            );
        });
}

fn search_kind_combo(ui: &mut egui::Ui, value: &mut SearchKind) {
    egui::ComboBox::from_id_source("search-kind-combo")
        .selected_text(search_kind_label(*value))
        .width(160.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, SearchKind::All, search_kind_label(SearchKind::All));
            ui.selectable_value(
                value,
                SearchKind::Files,
                search_kind_label(SearchKind::Files),
            );
            ui.selectable_value(
                value,
                SearchKind::Folders,
                search_kind_label(SearchKind::Folders),
            );
        });
}

fn placement_label(value: WindowPlacement) -> &'static str {
    match value {
        WindowPlacement::Auto => "自动",
        WindowPlacement::Center => "居中",
        WindowPlacement::Mouse => "跟随鼠标",
    }
}

fn compositor_label(value: CompositorIntegration) -> &'static str {
    match value {
        CompositorIntegration::Auto => "自动",
        CompositorIntegration::None => "关闭",
        CompositorIntegration::Hyprland => "Hyprland",
    }
}

fn provider_label(value: SearchProviderPreference) -> &'static str {
    match value {
        SearchProviderPreference::Auto => "自动",
        SearchProviderPreference::Plocate => "plocate",
        SearchProviderPreference::Fd => "fd/fdfind",
    }
}

fn search_kind_label(value: SearchKind) -> &'static str {
    match value {
        SearchKind::All => "全部",
        SearchKind::Files => "只文件",
        SearchKind::Folders => "只文件夹",
    }
}

fn roots_text(roots: &[String]) -> String {
    roots.join(", ")
}

fn parse_roots_text(raw: &str) -> Vec<String> {
    let roots: Vec<String> = raw
        .split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if roots.is_empty() {
        vec!["~".to_string()]
    } else {
        roots
    }
}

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

fn accent_color(seed: &str) -> egui::Color32 {
    const COLORS: [egui::Color32; 6] = [
        egui::Color32::from_rgb(15, 118, 110),
        egui::Color32::from_rgb(37, 99, 235),
        egui::Color32::from_rgb(147, 51, 234),
        egui::Color32::from_rgb(202, 138, 4),
        egui::Color32::from_rgb(225, 29, 72),
        egui::Color32::from_rgb(22, 101, 52),
    ];
    let index = seed
        .bytes()
        .fold(0usize, |acc, byte| acc.wrapping_add(byte as usize))
        % COLORS.len();
    COLORS[index]
}

fn icon_letter(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('应')
        .to_uppercase()
        .to_string()
}

fn file_badge(path: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or("FILE");
    ext.chars()
        .take(2)
        .flat_map(char::to_uppercase)
        .collect::<String>()
}

fn truncate_label(label: &str, max_chars: usize) -> String {
    let mut chars = label.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

fn apply_style(ctx: &egui::Context) {
    let row_style = settings_row_style();
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = panel_background_fill();
    visuals.extreme_bg_color = egui::Color32::from_rgb(252, 254, 255);
    visuals.faint_bg_color = egui::Color32::from_rgb(247, 250, 255);
    visuals.selection.bg_fill = egui::Color32::from_rgb(82, 125, 255);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(236, 242, 255);
    visuals.widgets.active.fg_stroke.color = egui::Color32::from_rgb(47, 85, 197);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(246, 249, 255);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(252, 254, 255);
    visuals.widgets.inactive.rounding = egui::Rounding::same(row_style.input_rounding);
    visuals.widgets.hovered.rounding = egui::Rounding::same(row_style.input_rounding);
    visuals.widgets.active.rounding = egui::Rounding::same(row_style.input_rounding);
    ctx.set_visuals(visuals);
}

fn install_cjk_font(ctx: &egui::Context) {
    let Some(font_path) = first_existing_font(&cjk_font_candidates()) else {
        tracing::warn!("未找到可用中文字体，中文可能显示为方块");
        return;
    };

    let Ok(font_bytes) = std::fs::read(&font_path) else {
        tracing::warn!("读取中文字体失败：{}", font_path.display());
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "larj-cjk".to_string(),
        egui::FontData {
            font: font_bytes.into(),
            index: font_face_index(&font_path),
            tweak: Default::default(),
        },
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "larj-cjk".to_string());
    }
    ctx.set_fonts(fonts);
}
