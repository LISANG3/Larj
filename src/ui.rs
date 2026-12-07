#![allow(clippy::items_after_test_module)]

use std::{
    collections::{HashMap, HashSet},
    env,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{bail, Result};
use eframe::egui;

use crate::config::{
    default_settings_path, load_settings, save_settings, AppearanceSettings,
    CompositorIntegration, SearchKind, SearchProviderPreference, Settings, WindowPlacement,
};
use crate::fonts::{find_cjk_font, font_face_index};
use crate::icons::{is_svg_path, resolve_icon_path};
use crate::launcher::{
    addable_desktop_apps, configured_apps, launch_app_entry, launch_exec_with_args, AppEntry,
};
use crate::layout::{
    editor_window_dimensions, launcher_window_dimensions, normalized_launcher_columns,
    normalized_launcher_rows, WindowDimensions, LAUNCHER_CARD_HEIGHT,
    LAUNCHER_HORIZONTAL_SPACING, LAUNCHER_VERTICAL_SPACING, MAX_LAUNCHER_COLUMNS,
    MAX_LAUNCHER_ROWS, MIN_LAUNCHER_COLUMNS, MIN_LAUNCHER_ROWS,
};
use crate::panel_state::{file_result_id, PanelMode};
use crate::platform::autostart;
use crate::platform::clipboard::{
    copy_text, delete_history_item, load_history_list, load_image_preview, paste_text,
    restore_item, ClipboardImagePreview, ClipboardItem, ClipboardItemKind,
};
use crate::platform::compositor::{
    panel_is_active_window, read_startup_cursor_pos, try_apply_startup_placement,
    try_apply_view_resize, CursorPos,
};
use crate::platform::external_click::ExternalClickDetector;
use crate::platform::launcher::{discover_apps, open_path, rasterize_svg_to_png};
use crate::platform::search::{
    detect_provider_with_preference, search_cancellable, SearchProvider,
};
use crate::plugin::{
    create_script_plugin, delete_plugin_config_and_secrets, delete_plugin_dir, import_plugin_dir,
    primary_plugins_dir, resolve_plugin_dirs, run_plugin_execute, run_plugin_page_cancellable,
    run_plugin_query_cancellable, LoadedPlugin, PluginAction, PluginExecuteResponse,
    PluginPageResponse, PluginQueryResponse, PluginRegistry, PluginRequestKind, PluginResultItem,
    PluginRuntimeMode,
};
use crate::search::{index_state, request_index_rebuild, SearchIndexState, SearchResult};
use crate::theme::{apply_palette_to_egui, with_alpha, ThemePalette, ALL_THEME_PRESETS};
use crate::ui_plugin::{
    plugin_match_row, plugin_result_row, render_plugin_interactive_page,
    render_plugin_settings_page, render_plugin_wizard_page, render_plugins_tab,
    PluginManagerAction, PluginManagerUiState, PluginPageAction, PluginPageState,
    PluginSettingsAction, PluginSettingsEditorState, PluginWizardAction, PluginWizardState,
    SettingsTab,
};
use crate::ui_widgets::{
    accent_swatch_picker, compact_display_path, elide_text_to_width, file_category_style,
    filter_pill, highlighted_layout_job, icon_action_button, keycap_badge, lerp_color,
    paint_back_icon, paint_clipboard_icon, paint_copy_icon, paint_folder_icon,
    paint_keycap_hint_rtl, paint_keyboard_icon, paint_plugin_icon, paint_plus_icon,
    paint_refresh_icon, paint_search_icon, paint_settings_icon, paint_spark_icon,
    paint_trash_icon, paint_window_icon, scope_chip, segmented_control, stepper_control,
    styled_button, theme_preview_card, toggle_switch,
};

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
            .with_transparent(true)
            .with_resizable(true)
            .with_always_on_top(),
        ..Default::default()
    };

    eframe::run_native(
        "Larj Rust",
        options,
        Box::new(move |cc| {
            install_cjk_font(&cc.egui_ctx);
            let palette = ThemePalette::from_appearance(&settings.appearance);
            apply_style(&cc.egui_ctx, &palette);
            Box::new(LarjApp::with_startup_context(
                settings,
                startup_cursor,
                Some(cc.egui_ctx.clone()),
            ))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EscapeAction {
    ClosePanel,
    BackToLauncher,
    ClearSearch,
}

fn escape_action(view: AppView, mode: PanelMode, query_nonempty: bool) -> EscapeAction {
    match view {
        AppView::Launcher if mode == PanelMode::Search && query_nonempty => {
            EscapeAction::ClearSearch
        }
        AppView::Launcher => EscapeAction::ClosePanel,
        _ => EscapeAction::BackToLauncher,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnterAction {
    OpenResult,
    RunSearch,
    None,
}

fn enter_action(
    view: AppView,
    mode: PanelMode,
    result_count: usize,
    input_focused: bool,
    query_nonempty: bool,
) -> EnterAction {
    if view != AppView::Launcher {
        return EnterAction::None;
    }
    if mode == PanelMode::Search && result_count > 0 {
        return EnterAction::OpenResult;
    }
    if input_focused && query_nonempty {
        return EnterAction::RunSearch;
    }
    EnterAction::None
}

fn move_selection(selected: Option<usize>, count: usize, delta: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let base = match selected {
        Some(index) => index as i64,
        None => {
            if delta > 0 {
                -1
            } else {
                0
            }
        }
    };
    let next = (base + delta as i64).clamp(0, count as i64 - 1);
    Some(next as usize)
}

fn matching_apps(apps: &[AppEntry], query: &str, limit: usize) -> Vec<AppEntry> {
    let term = query.trim().to_lowercase();
    if term.is_empty() {
        return Vec::new();
    }
    apps.iter()
        .filter(|app| app.name.to_lowercase().contains(&term))
        .take(limit)
        .cloned()
        .collect()
}

/// 只有索引型后端（plocate）适合输入即搜；fd/find 是全盘遍历，
/// 实时触发会在每次键入后打满 CPU，必须回退到按 Enter 手动搜索。
fn provider_supports_live_search(provider: &SearchProvider) -> bool {
    match provider {
        SearchProvider::Auto { plocate, .. } => plocate.is_some(),
        SearchProvider::Plocate { .. } => true,
        SearchProvider::Fd { .. } | SearchProvider::Find { .. } | SearchProvider::None => false,
    }
}

fn live_search_due(
    edit_instant: Option<Instant>,
    now: Instant,
    query: &str,
    last_searched: &str,
    debounce: Duration,
) -> bool {
    let Some(edit_instant) = edit_instant else {
        return false;
    };
    now.duration_since(edit_instant) >= debounce
        && !query.trim().is_empty()
        && query.trim() != last_searched
}

fn filtered_clipboard_indices(items: &[ClipboardItem], filter: &str) -> Vec<usize> {
    let term = filter.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| term.is_empty() || item.preview.to_lowercase().contains(&term))
        .map(|(index, _)| index)
        .collect()
}

fn provider_label_for(provider: &SearchProvider) -> &'static str {
    match provider {
        SearchProvider::Auto {
            plocate,
            fd,
            find,
        } => {
            if plocate.is_some() {
                "plocate"
            } else if fd.is_some() {
                "fd"
            } else if find.is_some() {
                "find"
            } else {
                "无可用工具"
            }
        }
        SearchProvider::Plocate { .. } => "plocate",
        SearchProvider::Fd { .. } => "fd",
        SearchProvider::Find { .. } => "find",
        SearchProvider::None => "无可用工具",
    }
}

#[cfg(test)]
fn status_hint(view: AppView, mode: PanelMode) -> &'static str {
    match view {
        AppView::Launcher => match mode {
            PanelMode::Search => "↑↓ 选择 · Enter 打开 · Esc 清空",
            PanelMode::Idle => "长按拖动排序 · Esc 隐藏",
        },
        AppView::Settings => "常规修改后需保存 · 插件操作即时生效",
        AppView::AppEditor => "保存后生效 · Esc 返回",
        AppView::Clipboard => "点击粘贴 · 右键删除 · 数字键快速粘贴",
        AppView::PluginWizard => "创建后立即生效 · Esc 返回",
        AppView::PluginSettings => "保存后生效 · Esc 返回",
        AppView::PluginPage => "交互插件页 · Esc 返回启动器",
    }
}

fn hotkey_summary(trigger_key: &str, fallback_keys: &[String]) -> String {
    if fallback_keys.is_empty() {
        trigger_key.to_string()
    } else {
        format!("{trigger_key}（备用：{}）", fallback_keys.join("、"))
    }
}

fn escape_requested(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.key_pressed(egui::Key::Escape))
}

fn new_app_editor_state() -> AppEditor {
    AppEditor {
        mode: AppEditorMode::New,
        tab: EditorTab::Installed,
        name: String::new(),
        exec: String::new(),
        icon: String::new(),
        args: String::new(),
        is_folder: false,
        prefer_activate_existing: false,
    }
}

fn initial_view_from_env() -> AppView {
    match env::var_os("LARJ_START_VIEW").as_deref().and_then(|value| {
        let value = value.to_str()?;
        Some(value.to_string())
    }) {
        Some(value) => match value.as_str() {
            "settings" | "plugins" => AppView::Settings,
            "editor" => AppView::AppEditor,
            "clipboard" => AppView::Clipboard,
            _ => AppView::Launcher,
        },
        None => AppView::Launcher,
    }
}

fn initial_settings_tab_from_env() -> SettingsTab {
    match env::var_os("LARJ_START_VIEW").as_deref().and_then(|v| v.to_str()) {
        Some("plugins") => SettingsTab::Plugins,
        _ => SettingsTab::Appearance,
    }
}

fn custom_app_exists(
    custom_apps: &[crate::config::CustomApp],
    exec: &str,
    args: Option<&str>,
    is_folder: bool,
    editing_index: Option<usize>,
) -> bool {
    custom_apps
        .iter()
        .enumerate()
        .any(|(index, app)| {
            Some(index) != editing_index
                && app.exec.trim() == exec
                && app.args.as_deref().unwrap_or("").trim() == args.unwrap_or("")
                && app.is_folder == is_folder
        })
}

fn arrow_down_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.key_pressed(egui::Key::ArrowDown))
}

fn arrow_up_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.key_pressed(egui::Key::ArrowUp))
}

fn pressed_digit(ctx: &egui::Context) -> Option<u8> {
    const DIGIT_KEYS: [egui::Key; 9] = [
        egui::Key::Num1,
        egui::Key::Num2,
        egui::Key::Num3,
        egui::Key::Num4,
        egui::Key::Num5,
        egui::Key::Num6,
        egui::Key::Num7,
        egui::Key::Num8,
        egui::Key::Num9,
    ];
    ctx.input(|input| {
        DIGIT_KEYS
            .into_iter()
            .find(|key| input.key_pressed(*key))
            .and_then(|key| DIGIT_KEYS.iter().position(|candidate| candidate == &key))
            .map(|index| (index + 1) as u8)
    })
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

#[cfg(test)]
fn panel_background_fill() -> egui::Color32 {
    ThemePalette::from_appearance(&AppearanceSettings::default()).panel_bg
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
        icon_box_size: 40.0,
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

const SEARCH_INPUT_HINT: &str = "搜索文件、文件夹或应用";

const LIVE_SEARCH_DEBOUNCE: Duration = Duration::from_millis(220);
const DEFAULT_PLUGIN_DEBOUNCE_MS: u64 = 180;
const APP_MATCH_LIMIT: usize = 4;
const PLUGIN_MATCH_LIMIT: usize = 4;
const SEARCH_RESULT_MAX_HEIGHT: f32 = 262.0;
const EDITOR_ACTION_ROW_HEIGHT: f32 = 36.0;
const EDITOR_TAB_WIDTH: f32 = 124.0;
const EDITOR_TAB_HEIGHT: f32 = 30.0;
const INSTALLED_SEARCH_HEIGHT: f32 = 36.0;
const INSTALLED_ROW_HEIGHT: f32 = 46.0;
const INSTALLED_ADD_BUTTON_WIDTH: f32 = 64.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppView {
    Launcher,
    Settings,
    AppEditor,
    Clipboard,
    PluginWizard,
    PluginSettings,
    PluginPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorTab {
    Installed,
    Manual,
}

impl EditorTab {
    fn label(self) -> &'static str {
        match self {
            EditorTab::Installed => "从已安装添加",
            EditorTab::Manual => "手动填写",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppEditorMode {
    New,
    Existing(usize),
}

const FOCUS_LOSS_STARTUP_GRACE: Duration = Duration::from_millis(1000);
const UNFOCUSED_POLL_INTERVAL: Duration = Duration::from_millis(60);
const CLIPBOARD_TEXTURE_CACHE_LIMIT: usize = 30;
const ICON_MAX_DIMENSION: u32 = 96;
const BUILTIN_CLIPBOARD_TILE_KEY: &str = "plugin:clipboard";
const LONG_PRESS_DRAG_DELAY: Duration = Duration::from_millis(280);
const LONG_PRESS_MOVE_TOLERANCE: f32 = 8.0;
const LANDED_HIGHLIGHT_DURATION: Duration = Duration::from_millis(360);
const DRAG_CLICK_SUPPRESS_DURATION: Duration = Duration::from_millis(240);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum SearchScope {
    #[default]
    All,
    Apps,
    Plugins,
    Files,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ClipboardTypeFilter {
    #[default]
    All,
    Text,
    Image,
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LauncherTile {
    Clipboard,
    Plugin(String),
    App(usize),
}

#[derive(Debug, Clone)]
struct TilePressHold {
    key: String,
    started_at: Instant,
    press_pos: egui::Pos2,
    tile_rect: egui::Rect,
}

#[derive(Debug, Clone)]
struct ActiveTileDrag {
    key: String,
    label: String,
    icon: Option<String>,
    is_clipboard: bool,
    is_plugin: bool,
    pointer_offset: egui::Vec2,
    tile_size: egui::Vec2,
    snapshot_order: Vec<String>,
}

#[derive(Default)]
struct TileDragState {
    pressing: Option<TilePressHold>,
    dragging: Option<ActiveTileDrag>,
    just_landed: Option<(String, Instant)>,
    suppress_click_until: Option<Instant>,
}

fn plugin_tile_order_key(plugin_id: &str) -> String {
    format!("plugin:{plugin_id}")
}

fn app_tile_order_key(app: &AppEntry) -> String {
    format!(
        "app:{}\t{}\t{}",
        app.exec.trim(),
        app.args.as_deref().unwrap_or("").trim(),
        u8::from(app.is_folder)
    )
}

fn custom_app_tile_order_key(app: &crate::config::CustomApp) -> String {
    format!(
        "app:{}\t{}\t{}",
        app.exec.trim(),
        app.args.as_deref().unwrap_or("").trim(),
        u8::from(app.is_folder)
    )
}

fn resolve_tile_order(saved: &[String], available: &[String]) -> Vec<String> {
    let available_set: HashSet<&str> = available.iter().map(String::as_str).collect();
    let mut seen: HashSet<&str> = HashSet::with_capacity(available.len());
    let mut ordered = Vec::with_capacity(available.len());
    for key in saved {
        if available_set.contains(key.as_str()) && seen.insert(key.as_str()) {
            ordered.push(key.clone());
        }
    }
    for key in available {
        if seen.insert(key.as_str()) {
            ordered.push(key.clone());
        }
    }
    ordered
}

fn reorder_tile_order(order: &mut Vec<String>, moving_key: &str, target_key: &str) -> bool {
    if moving_key == target_key {
        return false;
    }
    let Some(from) = order.iter().position(|k| k == moving_key) else {
        return false;
    };
    let Some(to) = order.iter().position(|k| k == target_key) else {
        return false;
    };
    if from == to {
        return false;
    }
    let item = order.remove(from);
    order.insert(to, item);
    true
}

fn parse_clipboard_keyword_query(query: &str) -> Option<String> {
    let trimmed_start = query.trim_start();
    let (head, rest) = trimmed_start.split_once(char::is_whitespace)?;
    if head.eq_ignore_ascii_case("cb") || head == "剪贴板" {
        Some(rest.trim_start().to_string())
    } else {
        None
    }
}

fn query_matches_builtin_clipboard(query: &str) -> bool {
    let term = query.trim().to_lowercase();
    if term.is_empty() {
        return false;
    }
    "剪贴板".contains(&term) || "clipboard".contains(&term) || "cb".contains(&term)
}

fn clipboard_matches_type(item: &ClipboardItem, filter: ClipboardTypeFilter) -> bool {
    match filter {
        ClipboardTypeFilter::All => true,
        ClipboardTypeFilter::Image => matches!(item.kind, ClipboardItemKind::Image { .. }),
        ClipboardTypeFilter::Link => {
            matches!(item.kind, ClipboardItemKind::Text) && {
                let t = item.preview.trim();
                t.starts_with("http://") || t.starts_with("https://")
            }
        }
        ClipboardTypeFilter::Text => {
            matches!(item.kind, ClipboardItemKind::Text) && {
                let t = item.preview.trim();
                !(t.starts_with("http://") || t.starts_with("https://"))
            }
        }
    }
}

fn filtered_clipboard_indices_by_type(
    items: &[ClipboardItem],
    filter: &str,
    kind_filter: ClipboardTypeFilter,
) -> Vec<usize> {
    let term = filter.trim().to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            clipboard_matches_type(item, kind_filter)
                && (term.is_empty() || item.preview.to_lowercase().contains(&term))
        })
        .map(|(index, _)| index)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppEditor {
    mode: AppEditorMode,
    tab: EditorTab,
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

#[derive(Debug)]
struct ActivePluginQuery {
    plugin_id: String,
    plugin_name: String,
    keyword: String,
    argument: String,
    debounce_ms: u64,
}

#[derive(Debug)]
struct PluginQueryMessage {
    id: u64,
    plugin_id: String,
    raw_query: String,
    result: std::result::Result<PluginQueryResponse, String>,
}

#[derive(Debug)]
struct PluginExecuteMessage {
    plugin_id: String,
    close_after: bool,
    result: std::result::Result<PluginExecuteResponse, String>,
}

#[derive(Debug)]
struct PluginPageMessage {
    id: u64,
    plugin_id: String,
    result: std::result::Result<PluginPageResponse, String>,
}

struct IconLoadRequest {
    icon: String,
    ctx: egui::Context,
}

struct IconLoadMessage {
    icon: String,
    image: Option<(String, egui::ColorImage)>,
}

pub struct LarjApp {
    settings: Settings,
    applied_appearance: AppearanceSettings,
    palette: ThemePalette,
    home_dir: Option<String>,
    provider: SearchProvider,
    query: String,
    results: Vec<SearchResult>,
    app_matches: Vec<AppEntry>,
    selected_result: Option<usize>,
    scroll_selected_into_view: bool,
    last_seen_query: String,
    last_searched_query: String,
    query_edit_instant: Option<Instant>,
    search_input_focused: bool,
    focus_search_requested: bool,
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
    applied_window_dimensions: Option<WindowDimensions>,
    settings_roots: String,
    search_exclude_dirs: String,
    search_include_extensions: String,
    search_exclude_extensions: String,
    app_editor: Option<AppEditor>,
    app_editor_search: String,
    focus_installed_search: bool,
    discovered_apps: Vec<crate::desktop_entry::DesktopEntry>,
    discovered_apps_loaded: bool,
    desktop_apps_rx: mpsc::Receiver<Vec<crate::desktop_entry::DesktopEntry>>,
    desktop_suggestions: Vec<crate::desktop_entry::DesktopEntry>,
    clipboard_items: Vec<ClipboardItem>,
    clipboard_filter: String,
    clipboard_type_filter: ClipboardTypeFilter,
    clipboard_filter_focused: bool,
    clipboard_texture_cache: HashMap<String, egui::TextureHandle>,
    clipboard_search_active: bool,
    clipboard_search_arg: String,
    clipboard_plugin_matched: bool,
    search_scope: SearchScope,
    tile_drag: TileDragState,
    next_search_id: u64,
    pending_search_id: Option<u64>,
    active_search_id: Arc<AtomicU64>,
    search_tx: mpsc::Sender<SearchJobMessage>,
    search_rx: mpsc::Receiver<SearchJobMessage>,
    clipboard_list_tx: mpsc::Sender<ClipboardListMessage>,
    clipboard_list_rx: mpsc::Receiver<ClipboardListMessage>,
    clipboard_preview_tx: mpsc::Sender<ClipboardPreviewMessage>,
    clipboard_preview_rx: mpsc::Receiver<ClipboardPreviewMessage>,
    pending_clipboard_list: bool,
    pending_clipboard_previews: HashSet<String>,
    settings_tab: SettingsTab,
    plugin_registry: PluginRegistry,
    plugin_manager_ui: PluginManagerUiState,
    plugin_wizard: Option<PluginWizardState>,
    plugin_settings_editor: Option<PluginSettingsEditorState>,
    plugin_settings_return_view: AppView,
    plugin_page: Option<PluginPageState>,
    plugin_matches: Vec<LoadedPlugin>,
    active_plugin_query: Option<ActivePluginQuery>,
    plugin_results: Vec<PluginResultItem>,
    last_plugin_searched_query: String,
    next_plugin_query_id: u64,
    pending_plugin_query_id: Option<u64>,
    active_plugin_query_id: Arc<AtomicU64>,
    plugin_query_tx: mpsc::Sender<PluginQueryMessage>,
    plugin_query_rx: mpsc::Receiver<PluginQueryMessage>,
    pending_plugin_exec: bool,
    plugin_exec_tx: mpsc::Sender<PluginExecuteMessage>,
    plugin_exec_rx: mpsc::Receiver<PluginExecuteMessage>,
    next_plugin_page_id: u64,
    pending_plugin_page_id: Option<u64>,
    active_plugin_page_id: Arc<AtomicU64>,
    plugin_page_tx: mpsc::Sender<PluginPageMessage>,
    plugin_page_rx: mpsc::Receiver<PluginPageMessage>,
}

impl Drop for LarjApp {
    fn drop(&mut self) {
        // 面板退出时递增代数，通知在途搜索和插件子进程尽快终止。
        self.active_search_id.fetch_add(1, Ordering::AcqRel);
        self.active_plugin_query_id.fetch_add(1, Ordering::AcqRel);
        self.active_plugin_page_id.fetch_add(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
struct IconCache {
    textures: HashMap<String, Option<egui::TextureHandle>>,
    pending: HashSet<String>,
    job_tx: Option<mpsc::Sender<IconLoadRequest>>,
    result_rx: Option<mpsc::Receiver<IconLoadMessage>>,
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
    fn escape_acts_according_to_current_view() {
        assert_eq!(
            escape_action(AppView::Launcher, PanelMode::Idle, false),
            EscapeAction::ClosePanel
        );
        assert_eq!(
            escape_action(AppView::Launcher, PanelMode::Search, true),
            EscapeAction::ClearSearch
        );
        assert_eq!(
            escape_action(AppView::Settings, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
        assert_eq!(
            escape_action(AppView::AppEditor, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
        assert_eq!(
            escape_action(AppView::Clipboard, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
        assert_eq!(
            escape_action(AppView::PluginWizard, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
        assert_eq!(
            escape_action(AppView::PluginSettings, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
        assert_eq!(
            escape_action(AppView::PluginPage, PanelMode::Idle, false),
            EscapeAction::BackToLauncher
        );
    }

    #[test]
    fn enter_opens_results_before_submitting_search() {
        assert_eq!(
            enter_action(AppView::Launcher, PanelMode::Search, 3, true, true),
            EnterAction::OpenResult
        );
        assert_eq!(
            enter_action(AppView::Launcher, PanelMode::Search, 0, true, true),
            EnterAction::RunSearch
        );
        assert_eq!(
            enter_action(AppView::Launcher, PanelMode::Idle, 0, true, true),
            EnterAction::RunSearch
        );
        assert_eq!(
            enter_action(AppView::Launcher, PanelMode::Idle, 0, false, true),
            EnterAction::None
        );
        assert_eq!(
            enter_action(AppView::Settings, PanelMode::Idle, 0, true, true),
            EnterAction::None
        );
    }

    #[test]
    fn selection_moves_within_bounds_and_defaults_to_first() {
        assert_eq!(move_selection(None, 5, 1), Some(0));
        assert_eq!(move_selection(None, 5, -1), Some(0));
        assert_eq!(move_selection(Some(0), 5, 1), Some(1));
        assert_eq!(move_selection(Some(4), 5, 1), Some(4));
        assert_eq!(move_selection(Some(0), 5, -1), Some(0));
        assert_eq!(move_selection(Some(2), 5, -1), Some(1));
        assert_eq!(move_selection(None, 0, 1), None);
    }

    #[test]
    fn matching_apps_filters_by_name_and_limits_count() {
        let apps = vec![
            AppEntry {
                name: "Google Chrome".to_string(),
                exec: "chrome".to_string(),
                icon: None,
                args: None,
                is_folder: false,
                prefer_activate_existing: false,
                custom_index: Some(0),
            },
            AppEntry {
                name: "kitty".to_string(),
                exec: "kitty".to_string(),
                icon: None,
                args: None,
                is_folder: false,
                prefer_activate_existing: false,
                custom_index: Some(1),
            },
        ];

        assert_eq!(matching_apps(&apps, "", 4).len(), 0);
        assert_eq!(matching_apps(&apps, "  ", 4).len(), 0);
        assert_eq!(matching_apps(&apps, "CHRO", 4).len(), 1);
        assert_eq!(matching_apps(&apps, "kitty", 4)[0].name, "kitty");
        assert_eq!(matching_apps(&apps, "o", 1).len(), 1);
    }

    #[test]
    fn live_search_only_fires_after_debounce_with_fresh_query() {
        let now = Instant::now();
        assert!(!live_search_due(None, now, "abc", "", LIVE_SEARCH_DEBOUNCE));
        assert!(!live_search_due(
            Some(now - LIVE_SEARCH_DEBOUNCE - Duration::from_millis(1)),
            now,
            "abc",
            "abc",
            LIVE_SEARCH_DEBOUNCE
        ));
        assert!(!live_search_due(
            Some(now - Duration::from_millis(10)),
            now,
            "abc",
            "",
            LIVE_SEARCH_DEBOUNCE
        ));
        assert!(!live_search_due(
            Some(now - LIVE_SEARCH_DEBOUNCE - Duration::from_millis(1)),
            now,
            "  ",
            "",
            LIVE_SEARCH_DEBOUNCE
        ));
        assert!(live_search_due(
            Some(now - LIVE_SEARCH_DEBOUNCE - Duration::from_millis(1)),
            now,
            "abc",
            "",
            LIVE_SEARCH_DEBOUNCE
        ));
    }

    #[test]
    fn clipboard_filter_matches_preview_substrings() {
        let items = vec![
            ClipboardItem {
                raw_line: "1\thello world".to_string(),
                preview: "hello world".to_string(),
                kind: ClipboardItemKind::Text,
                image_preview: None,
            },
            ClipboardItem {
                raw_line: "2\tpng image".to_string(),
                preview: "png image".to_string(),
                kind: ClipboardItemKind::Text,
                image_preview: None,
            },
        ];

        assert_eq!(
            filtered_clipboard_indices(&items, ""),
            vec![0, 1]
        );
        assert_eq!(
            filtered_clipboard_indices(&items, "  "),
            vec![0, 1]
        );
        assert_eq!(filtered_clipboard_indices(&items, "WORLD"), vec![0]);
        assert_eq!(filtered_clipboard_indices(&items, "png"), vec![1]);
        assert!(filtered_clipboard_indices(&items, "missing").is_empty());
    }

    #[test]
    fn live_search_only_with_indexed_provider() {
        assert!(provider_supports_live_search(&SearchProvider::Auto {
            plocate: Some("/usr/bin/plocate".to_string()),
            fd: None,
            find: None,
        }));
        assert!(provider_supports_live_search(&SearchProvider::Plocate {
            bin: "/usr/bin/plocate".to_string(),
        }));
        assert!(!provider_supports_live_search(&SearchProvider::Auto {
            plocate: None,
            fd: Some("/usr/bin/fd".to_string()),
            find: None,
        }));
        assert!(!provider_supports_live_search(&SearchProvider::Fd {
            bin: "/usr/bin/fd".to_string(),
        }));
        assert!(!provider_supports_live_search(&SearchProvider::Find {
            bin: "/usr/bin/find".to_string(),
        }));
        assert!(!provider_supports_live_search(&SearchProvider::None));
    }

    #[test]
    fn provider_label_prefers_available_backends() {        assert_eq!(
            provider_label_for(&SearchProvider::Auto {
                plocate: Some("/usr/bin/plocate".to_string()),
                fd: None,
                find: None,
            }),
            "plocate"
        );
        assert_eq!(
            provider_label_for(&SearchProvider::Auto {
                plocate: None,
                fd: Some("/usr/bin/fd".to_string()),
                find: Some("/usr/bin/find".to_string()),
            }),
            "fd"
        );
        assert_eq!(
            provider_label_for(&SearchProvider::Auto {
                plocate: None,
                fd: None,
                find: Some("/usr/bin/find".to_string()),
            }),
            "find"
        );
        assert_eq!(provider_label_for(&SearchProvider::None), "无可用工具");
    }

    #[test]
    fn status_hint_covers_every_view() {
        assert!(!status_hint(AppView::Launcher, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::Launcher, PanelMode::Search).is_empty());
        assert!(!status_hint(AppView::Settings, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::AppEditor, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::Clipboard, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::PluginWizard, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::PluginSettings, PanelMode::Idle).is_empty());
        assert!(!status_hint(AppView::PluginPage, PanelMode::Idle).is_empty());
    }

    #[test]
    fn hotkey_summary_lists_fallback_keys() {
        assert_eq!(
            hotkey_summary("xbutton2", &["ctrl+space".to_string()]),
            "xbutton2（备用：ctrl+space）"
        );
        assert_eq!(hotkey_summary("xbutton2", &[]), "xbutton2");
    }

    #[test]
    fn search_hint_does_not_advertise_command_execution() {
        assert_eq!(SEARCH_INPUT_HINT, "搜索文件、文件夹或应用");
        assert!(!SEARCH_INPUT_HINT.contains("命令"));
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
    fn default_launcher_counts_builtin_clipboard_tile_without_bottom_add_tile() {
        let app = LarjApp::new(Settings::default());

        assert_eq!(app.launcher_item_count(), app.apps.len() + 1);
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
        assert_eq!(metrics.horizontal_spacing, 8.0);
        assert_eq!(metrics.vertical_spacing, 8.0);
        assert_eq!(metrics.card_height, 78.0);
        assert_eq!(metrics.icon_box_size, 40.0);
    }

    #[test]
    fn launcher_grid_height_matches_visible_rows() {
        let metrics = launcher_card_metrics(5);

        assert_eq!(launcher_grid_max_height(1, metrics, 3), 78.0);
        assert_eq!(launcher_grid_max_height(5, metrics, 3), 78.0);
        assert_eq!(launcher_grid_max_height(6, metrics, 3), 164.0);
        assert_eq!(launcher_grid_max_height(12, metrics, 3), 250.0);
        assert_eq!(launcher_grid_max_height(20, metrics, 3), 250.0);
    }

    #[test]
    fn launcher_grid_height_respects_configured_rows_and_columns() {
        let metrics = launcher_card_metrics(4);

        assert_eq!(metrics.columns, 4);
        assert_eq!(launcher_grid_max_height(8, metrics, 2), 164.0);
        assert_eq!(launcher_grid_max_height(12, metrics, 2), 164.0);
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
            ..new_app_editor_state()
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
            ..new_app_editor_state()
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
            ..new_app_editor_state()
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
            ..new_app_editor_state()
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

        assert_eq!(visible_desktop_suggestions("term", &suggestions).len(), 1);
        let visible = visible_desktop_suggestions("dolphin", &suggestions);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].name, "Dolphin");
        assert_eq!(visible_desktop_suggestions("  ", &suggestions).len(), 2);
        assert!(visible_desktop_suggestions("missing", &suggestions).is_empty());
    }

    #[test]
    fn visible_desktop_suggestions_do_not_drop_unfiltered_apps() {
        let suggestions = (0..12)
            .map(|index| crate::desktop_entry::DesktopEntry {
                name: format!("App {index}"),
                exec: format!("app-{index}"),
                icon: None,
            })
            .collect::<Vec<_>>();

        assert_eq!(visible_desktop_suggestions("", &suggestions).len(), 12);
    }

    #[test]
    fn applying_suggestion_switches_editor_to_manual_tab() {
        let mut editor = new_app_editor_state();
        let suggestion = crate::desktop_entry::DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: Some("kitty".to_string()),
        };

        apply_desktop_suggestion(&mut editor, &suggestion);

        assert_eq!(editor.tab, EditorTab::Manual);
    }

    #[test]
    fn duplicate_check_ignores_the_entry_being_edited() {
        let apps = vec![crate::config::CustomApp {
            name: "kitty".to_string(),
            exec: "kitty".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        }];

        assert!(custom_app_exists(&apps, "kitty", None, false, None));
        assert!(!custom_app_exists(&apps, "kitty", None, false, Some(0)));
        assert!(!custom_app_exists(&apps, "kitty --class larj", None, false, None));
        assert!(!custom_app_exists(
            &apps,
            "kitty",
            Some(" --folder "),
            true,
            Some(0)
        ));
        let folder_app = vec![crate::config::CustomApp {
            name: "项目目录".to_string(),
            exec: "/tmp".to_string(),
            icon: None,
            args: Some("--select".to_string()),
            is_folder: true,
            prefer_activate_existing: false,
        }];
        assert!(custom_app_exists(
            &folder_app,
            "/tmp",
            Some("--select"),
            true,
            None
        ));
        assert!(!custom_app_exists(&folder_app, "/tmp", None, true, None));
    }

    #[test]
    fn one_click_add_creates_app_from_desktop_entry() {
        let mut app = LarjApp::new(Settings::default());
        let entry = crate::desktop_entry::DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: Some("kitty".to_string()),
        };

        assert!(app.add_desktop_entry_app(&entry));

        assert_eq!(app.settings.custom_apps.len(), 1);
        assert_eq!(app.settings.custom_apps[0].exec, "kitty");
        assert_eq!(app.settings.custom_apps[0].icon.as_deref(), Some("kitty"));
        assert_eq!(app.status, "已添加 Kitty");
    }

    #[test]
    fn one_click_add_rejects_duplicates() {
        let mut settings = Settings::default();
        settings.custom_apps.push(crate::config::CustomApp {
            name: "kitty".to_string(),
            exec: "kitty".to_string(),
            icon: None,
            args: None,
            is_folder: false,
            prefer_activate_existing: false,
        });
        let mut app = LarjApp::new(settings);
        let entry = crate::desktop_entry::DesktopEntry {
            name: "Kitty".to_string(),
            exec: "kitty".to_string(),
            icon: None,
        };

        assert!(!app.add_desktop_entry_app(&entry));
        assert_eq!(app.settings.custom_apps.len(), 1);
    }

    #[test]
    fn one_click_add_persists_to_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        let mut app = LarjApp::new(Settings::default());
        let entry = crate::desktop_entry::DesktopEntry {
            name: "Htop".to_string(),
            exec: "htop".to_string(),
            icon: Some("htop".to_string()),
        };

        app.add_desktop_entry_app_persisted(&entry, &path);

        let reloaded = load_settings(&path).unwrap();
        assert_eq!(reloaded.custom_apps.len(), 1);
        assert_eq!(reloaded.custom_apps[0].name, "Htop");
        assert_eq!(reloaded.custom_apps[0].exec, "htop");
        assert_eq!(reloaded.custom_apps[0].icon.as_deref(), Some("htop"));
        assert_eq!(app.status, "已添加 Htop");
    }

    #[test]
    fn start_view_env_selects_initial_page() {
        // 缺省启动视图是启动器，环境变量可指定其他页面（用于自动化测试）。
        env::remove_var("LARJ_START_VIEW");
        assert_eq!(initial_view_from_env(), AppView::Launcher);
        env::set_var("LARJ_START_VIEW", "editor");
        assert_eq!(initial_view_from_env(), AppView::AppEditor);
        env::set_var("LARJ_START_VIEW", "settings");
        assert_eq!(initial_view_from_env(), AppView::Settings);
        env::set_var("LARJ_START_VIEW", "nonsense");
        assert_eq!(initial_view_from_env(), AppView::Launcher);
        env::remove_var("LARJ_START_VIEW");
    }

    #[test]
    fn editor_page_constants_leave_room_for_rows_and_actions() {
        const {
            assert!(EDITOR_ACTION_ROW_HEIGHT >= 32.0);
            assert!(EDITOR_TAB_WIDTH >= 120.0);
            assert!(INSTALLED_ROW_HEIGHT >= 42.0);
            assert!(INSTALLED_ADD_BUTTON_WIDTH >= 56.0);
        }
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

        cache.prune_for_apps(&apps, &[], true);

        assert!(cache.textures.contains_key("keep"));
        assert!(!cache.textures.contains_key("drop"));
    }

    #[test]
    fn apply_search_message_updates_last_searched_query() {
        let mut app = LarjApp::new(Settings::default());
        app.query = "missing-file".to_string();
        app.pending_search_id = Some(1);

        assert!(app.apply_search_message(SearchJobMessage {
            id: 1,
            query: "missing-file".to_string(),
            result: Ok(Vec::new()),
        }));

        assert_eq!(app.last_searched_query, "missing-file");
        assert!(app.results.is_empty());
    }

    #[test]
    fn clipboard_text_metadata_classifies_url_path_and_plain_text() {
        let url_item = ClipboardItem {
            raw_line: "1\thttps://example.com/a/b".to_string(),
            preview: "https://example.com/a/b".to_string(),
            kind: ClipboardItemKind::Text,
            image_preview: None,
        };
        let path_item = ClipboardItem {
            raw_line: "2\t/home/lis/Larj".to_string(),
            preview: "/home/lis/Larj".to_string(),
            kind: ClipboardItemKind::Text,
            image_preview: None,
        };
        let text_item = ClipboardItem {
            raw_line: "3\thello\n  world".to_string(),
            preview: "hello\n  world".to_string(),
            kind: ClipboardItemKind::Text,
            image_preview: None,
        };

        assert_eq!(clipboard_text_metadata(&url_item).0, "链");
        assert_eq!(clipboard_text_metadata(&path_item).0, "径");
        assert_eq!(clipboard_text_metadata(&text_item).0, "文");
        assert_eq!(
            clipboard_preview_single_line(&text_item.preview),
            "hello world"
        );
    }

    #[test]
    fn downscale_icon_preserves_small_and_caps_large_images_proportionally() {
        let small = image::RgbaImage::from_pixel(32, 24, image::Rgba([255, 0, 0, 255]));
        assert_eq!(
            downscale_icon_if_needed(small, ICON_MAX_DIMENSION).dimensions(),
            (32, 24)
        );

        let large = image::RgbaImage::from_pixel(512, 256, image::Rgba([255, 0, 0, 255]));
        assert_eq!(
            downscale_icon_if_needed(large, ICON_MAX_DIMENSION).dimensions(),
            (96, 48)
        );
    }

    #[test]
    fn plugin_page_with_keep_open_suppresses_focus_loss_hide() {
        let dir = tempfile::tempdir().unwrap();
        let created = create_script_plugin(
            dir.path(),
            &crate::plugin::NewPluginSpec {
                id: "page_keep".to_string(),
                name: "交互页".to_string(),
                description: String::new(),
                keywords: vec!["pk".to_string()],
                template: crate::plugin::PluginTemplate::PagePython,
                enable_search: true,
                enable_page: true,
                enable_action: false,
                keep_open_on_blur: true,
                custom_script: None,
            },
        )
        .unwrap();

        let mut settings = Settings::default();
        settings.plugins.dirs = vec![dir.path().display().to_string()];
        let mut app = LarjApp::new(settings);
        app.close_on_focus_loss = true;
        app.window_focus_seen = true;
        app.plugin_page = Some(PluginPageState::new(&created));
        app.view = AppView::PluginPage;

        assert!(!app.observe_window_focus(false, true, true));

        app.plugin_page.as_mut().unwrap().keep_open_on_blur = false;
        assert!(app.observe_window_focus(false, true, true));
    }

    #[test]
    fn pinned_plugins_and_keyword_routing_integrate_with_launcher_state() {
        let dir = tempfile::tempdir().unwrap();
        create_script_plugin(
            dir.path(),
            &crate::plugin::NewPluginSpec {
                id: "kw_demo".to_string(),
                name: "关键词插件".to_string(),
                description: "测试搜索路由".to_string(),
                keywords: vec!["kd".to_string()],
                template: crate::plugin::PluginTemplate::SearchShell,
                enable_search: true,
                enable_page: false,
                enable_action: false,
                keep_open_on_blur: false,
                custom_script: None,
            },
        )
        .unwrap();

        let mut settings = Settings::default();
        settings.plugins.dirs = vec![dir.path().display().to_string()];
        settings.plugins.pinned = vec!["kw_demo".to_string()];

        let mut app = LarjApp::new(settings);
        // 统一网格含内置剪贴板 + 1 个固定插件 + 自定义应用（不再有底部 + 添加磁贴）
        assert_eq!(app.launcher_item_count(), app.apps.len() + 2);

        app.query = "关键词".to_string();
        app.sync_mode_from_query();
        assert!(app.active_plugin_query.is_none());
        assert_eq!(app.plugin_matches.len(), 1);
        assert_eq!(app.plugin_matches[0].id(), "kw_demo");

        app.query = "kd hello".to_string();
        app.sync_mode_from_query();
        let active = app.active_plugin_query.as_ref().unwrap();
        assert_eq!(active.plugin_id, "kw_demo");
        assert_eq!(active.keyword, "kd");
        assert_eq!(active.argument, "hello");
        assert!(app.plugin_matches.is_empty());
    }

    #[test]
    fn unified_tile_order_resolves_and_reorders_plugins_and_apps_freely() {
        let available = vec![
            "plugin:clipboard".to_string(),
            "plugin:screenshot".to_string(),
            "app:kitty\t\t0".to_string(),
            "app:firefox\t\t0".to_string(),
        ];
        let saved = vec![
            "app:firefox\t\t0".to_string(),
            "stale:missing".to_string(),
            "plugin:clipboard".to_string(),
        ];
        let mut resolved = resolve_tile_order(&saved, &available);
        assert_eq!(
            resolved,
            vec![
                "app:firefox\t\t0",
                "plugin:clipboard",
                "plugin:screenshot",
                "app:kitty\t\t0",
            ]
        );

        assert!(reorder_tile_order(
            &mut resolved,
            "plugin:screenshot",
            "app:firefox\t\t0"
        ));
        assert_eq!(
            resolved,
            vec![
                "plugin:screenshot",
                "app:firefox\t\t0",
                "plugin:clipboard",
                "app:kitty\t\t0",
            ]
        );
        assert!(!reorder_tile_order(
            &mut resolved,
            "plugin:screenshot",
            "plugin:screenshot"
        ));
    }

    #[test]
    fn builtin_clipboard_plugin_keyword_and_type_filter_work() {
        assert_eq!(parse_clipboard_keyword_query("cb "), Some(String::new()));
        assert_eq!(
            parse_clipboard_keyword_query("CB   hello world"),
            Some("hello world".to_string())
        );
        assert_eq!(
            parse_clipboard_keyword_query("剪贴板 rust"),
            Some("rust".to_string())
        );
        assert_eq!(parse_clipboard_keyword_query("cb"), None);
        assert!(query_matches_builtin_clipboard("剪贴板"));
        assert!(query_matches_builtin_clipboard("clip"));
        assert!(query_matches_builtin_clipboard("cb"));

        let items = vec![
            ClipboardItem {
                raw_line: "1\thello world".to_string(),
                preview: "hello world".to_string(),
                kind: ClipboardItemKind::Text,
                image_preview: None,
            },
            ClipboardItem {
                raw_line: "2\thttps://rust-lang.org".to_string(),
                preview: "https://rust-lang.org".to_string(),
                kind: ClipboardItemKind::Text,
                image_preview: None,
            },
            ClipboardItem {
                raw_line: "3\t[[ binary data 42 KiB png ]]".to_string(),
                preview: "[[ binary data 42 KiB png ]]".to_string(),
                kind: ClipboardItemKind::Image {
                    mime_type: "image/png",
                    format: "PNG",
                    dimensions: Some((800, 600)),
                    size: Some("42 KiB".to_string()),
                },
                image_preview: None,
            },
        ];

        assert_eq!(
            filtered_clipboard_indices_by_type(&items, "", ClipboardTypeFilter::All),
            vec![0, 1, 2]
        );
        assert_eq!(
            filtered_clipboard_indices_by_type(&items, "", ClipboardTypeFilter::Text),
            vec![0]
        );
        assert_eq!(
            filtered_clipboard_indices_by_type(&items, "", ClipboardTypeFilter::Link),
            vec![1]
        );
        assert_eq!(
            filtered_clipboard_indices_by_type(&items, "", ClipboardTypeFilter::Image),
            vec![2]
        );

        let mut app = LarjApp::new(Settings::default());
        app.query = "剪贴板".to_string();
        app.sync_mode_from_query();
        assert!(app.clipboard_plugin_matched);
        assert!(!app.clipboard_search_active);

        app.query = "cb rust".to_string();
        app.sync_mode_from_query();
        assert!(app.clipboard_search_active);
        assert_eq!(app.clipboard_search_arg, "rust");
        assert!(!app.clipboard_plugin_matched);
    }
}

impl LarjApp {
    pub fn new(settings: Settings) -> Self {
        Self::with_startup_context(settings, None, None)
    }

    fn with_startup_context(
        settings: Settings,
        startup_cursor: Option<CursorPos>,
        repaint_ctx: Option<egui::Context>,
    ) -> Self {
        let provider = detect_provider_with_preference(settings.search.provider_preference);
        let apps = configured_apps(&[], &settings.custom_apps);
        let (desktop_apps_tx, desktop_apps_rx) = mpsc::channel();
        thread::spawn(move || {
            let discovered = discover_apps().unwrap_or_default();
            let _ = desktop_apps_tx.send(discovered);
            if let Some(ctx) = repaint_ctx {
                ctx.request_repaint();
            }
        });
        let settings_roots = roots_text(&settings.search.fd_roots);
        let search_exclude_dirs = search_list_text(&settings.search.exclude_dirs);
        let search_include_extensions = search_list_text(&settings.search.include_extensions);
        let search_exclude_extensions = search_list_text(&settings.search.exclude_extensions);
        let (search_tx, search_rx) = mpsc::channel();
        let (clipboard_list_tx, clipboard_list_rx) = mpsc::channel();
        let (clipboard_preview_tx, clipboard_preview_rx) = mpsc::channel();
        let (plugin_query_tx, plugin_query_rx) = mpsc::channel();
        let (plugin_exec_tx, plugin_exec_rx) = mpsc::channel();
        let (plugin_page_tx, plugin_page_rx) = mpsc::channel();
        let start_view = initial_view_from_env();
        let start_settings_tab = initial_settings_tab_from_env();
        let start_app_editor = (start_view == AppView::AppEditor).then(new_app_editor_state);
        let applied_appearance = settings.appearance.clone();
        let palette = ThemePalette::from_appearance(&applied_appearance);
        let home_dir = env::var("HOME").ok().filter(|value| !value.is_empty());
        let plugin_registry = PluginRegistry::load(&settings.plugins);
        Self {
            settings,
            applied_appearance,
            palette,
            home_dir,
            provider,
            query: String::new(),
            results: Vec::new(),
            app_matches: Vec::new(),
            selected_result: None,
            scroll_selected_into_view: false,
            last_seen_query: String::new(),
            last_searched_query: String::new(),
            query_edit_instant: None,
            search_input_focused: false,
            focus_search_requested: true,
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
            view: start_view,
            applied_window_dimensions: None,
            settings_roots,
            search_exclude_dirs,
            search_include_extensions,
            search_exclude_extensions,
            app_editor: start_app_editor,
            app_editor_search: String::new(),
            focus_installed_search: true,
            discovered_apps: Vec::new(),
            discovered_apps_loaded: false,
            desktop_apps_rx,
            desktop_suggestions: Vec::new(),
            clipboard_items: Vec::new(),
            clipboard_filter: String::new(),
            clipboard_type_filter: ClipboardTypeFilter::All,
            clipboard_filter_focused: false,
            clipboard_texture_cache: HashMap::new(),
            clipboard_search_active: false,
            clipboard_search_arg: String::new(),
            clipboard_plugin_matched: false,
            search_scope: SearchScope::All,
            tile_drag: TileDragState::default(),
            next_search_id: 1,
            pending_search_id: None,
            active_search_id: Arc::new(AtomicU64::new(0)),
            search_tx,
            search_rx,
            clipboard_list_tx,
            clipboard_list_rx,
            clipboard_preview_tx,
            clipboard_preview_rx,
            pending_clipboard_list: false,
            pending_clipboard_previews: HashSet::new(),
            settings_tab: start_settings_tab,
            plugin_registry,
            plugin_manager_ui: PluginManagerUiState::default(),
            plugin_wizard: None,
            plugin_settings_editor: None,
            plugin_settings_return_view: AppView::Settings,
            plugin_page: None,
            plugin_matches: Vec::new(),
            active_plugin_query: None,
            plugin_results: Vec::new(),
            last_plugin_searched_query: String::new(),
            next_plugin_query_id: 1,
            pending_plugin_query_id: None,
            active_plugin_query_id: Arc::new(AtomicU64::new(0)),
            plugin_query_tx,
            plugin_query_rx,
            pending_plugin_exec: false,
            plugin_exec_tx,
            plugin_exec_rx,
            next_plugin_page_id: 1,
            pending_plugin_page_id: None,
            active_plugin_page_id: Arc::new(AtomicU64::new(0)),
            plugin_page_tx,
            plugin_page_rx,
        }
    }

    fn refresh_apps(&mut self) {
        self.apps = configured_apps(&self.discovered_apps, &self.settings.custom_apps);
        self.desktop_suggestions =
            addable_desktop_apps(&self.discovered_apps, &self.settings.custom_apps);
        self.icon_cache.prune_for_apps(
            &self.apps,
            &self.plugin_registry.plugins,
            self.settings.clipboard.enabled,
        );
    }

    fn observe_window_focus(
        &mut self,
        currently_focused: bool,
        external_mouse_down: bool,
        focus_loss_armed: bool,
    ) -> bool {
        if self.view == AppView::PluginPage
            && self
                .plugin_page
                .as_ref()
                .is_some_and(|page| page.keep_open_on_blur)
        {
            if currently_focused {
                self.window_focus_seen = true;
            }
            return false;
        }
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
        self.app_editor = Some(new_app_editor_state());
        self.app_editor_search.clear();
        self.focus_installed_search = true;
        self.view = AppView::AppEditor;
        self.status = "添加应用：搜索或手动填写".to_string();
    }

    fn open_app_editor(&mut self, source: &AppEntry) {
        let Some(index) = source.custom_index else {
            self.app_editor = None;
            self.status = "应用不在面板配置中".to_string();
            return;
        };
        self.app_editor = Some(AppEditor {
            mode: AppEditorMode::Existing(index),
            tab: EditorTab::Manual,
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
        if custom_app_exists(
            &self.settings.custom_apps,
            &exec,
            args.as_deref(),
            is_folder,
            editing_index,
        ) {
            self.status = "应用已存在".to_string();
            self.app_editor = Some(editor);
            return false;
        }

        match editing_index {
            Some(index) if index < self.settings.custom_apps.len() => {
                let old_key = custom_app_tile_order_key(&self.settings.custom_apps[index]);
                self.settings.custom_apps[index].name = name;
                self.settings.custom_apps[index].exec = exec;
                self.settings.custom_apps[index].icon = icon;
                self.settings.custom_apps[index].args = args;
                self.settings.custom_apps[index].is_folder = is_folder;
                self.settings.custom_apps[index].prefer_activate_existing =
                    prefer_activate_existing;
                let new_key = custom_app_tile_order_key(&self.settings.custom_apps[index]);
                if old_key != new_key {
                    for slot in &mut self.settings.launcher.tile_order {
                        if *slot == old_key {
                            *slot = new_key.clone();
                        }
                    }
                }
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
        self.focus_search_requested = true;
        self.status = "就绪".to_string();
    }

    fn delete_custom_app(&mut self, index: usize) -> bool {
        if index >= self.settings.custom_apps.len() {
            return false;
        }
        let removed_key = custom_app_tile_order_key(&self.settings.custom_apps[index]);
        self.settings.custom_apps.remove(index);
        self.settings
            .launcher
            .tile_order
            .retain(|k| k != &removed_key);
        self.refresh_apps();
        self.status = "已删除应用".to_string();
        true
    }

    fn add_desktop_entry_app(&mut self, entry: &crate::desktop_entry::DesktopEntry) -> bool {
        let exec = entry.exec.trim();
        if entry.name.trim().is_empty() || exec.is_empty() {
            self.status = "该应用缺少名称或命令，请手动填写".to_string();
            return false;
        }
        if custom_app_exists(&self.settings.custom_apps, exec, None, false, None) {
            self.status = format!("已在面板中：{}", entry.name);
            return false;
        }
        self.settings
            .custom_apps
            .push(crate::config::CustomApp {
                name: entry.name.trim().to_string(),
                exec: exec.to_string(),
                icon: entry.icon.clone(),
                args: None,
                is_folder: false,
                prefer_activate_existing: false,
            });
        self.refresh_apps();
        self.status = format!("已添加 {}", entry.name);
        true
    }

    /// 一键添加后立刻写盘；面板进程随时会退出，不落盘的添加会在下次打开时丢失。
    fn add_desktop_entry_app_persisted(&mut self, entry: &crate::desktop_entry::DesktopEntry, path: &Path) {
        if !self.add_desktop_entry_app(entry) {
            return;
        }
        let added = self.status.clone();
        self.save_settings_to(path);
        if self.status == "设置已保存" {
            self.status = added;
        }
    }

    #[cfg(test)]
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

    fn move_tile_in_order(&mut self, key: &str, direction: isize) -> bool {
        let current_keys: Vec<String> = self
            .resolved_ordered_tiles()
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        let Some(index) = current_keys.iter().position(|k| k == key) else {
            return false;
        };
        let Some(new_index) = index.checked_add_signed(direction) else {
            return false;
        };
        if new_index >= current_keys.len() {
            return false;
        }
        let mut updated = current_keys;
        updated.swap(index, new_index);
        self.settings.launcher.tile_order = updated;
        self.save_settings_to(&default_settings_path());
        self.status = "已调整磁贴顺序".to_string();
        true
    }

    fn open_settings(&mut self) {
        self.settings_roots = roots_text(&self.settings.search.fd_roots);
        self.search_exclude_dirs = search_list_text(&self.settings.search.exclude_dirs);
        self.search_include_extensions = search_list_text(&self.settings.search.include_extensions);
        self.search_exclude_extensions = search_list_text(&self.settings.search.exclude_extensions);
        self.settings_tab = SettingsTab::Appearance;
        self.view = AppView::Settings;
        self.status = "设置".to_string();
    }

    fn open_plugins_manager(&mut self) {
        self.reload_plugins();
        self.settings_tab = SettingsTab::Plugins;
        self.view = AppView::Settings;
        self.status = format!(
            "插件中心 · {} 个插件",
            self.plugin_registry.plugins.len() + 1
        );
    }

    fn open_clipboard_plugin_config(&mut self) {
        self.reload_plugins();
        self.plugin_manager_ui.show_clipboard_config = true;
        self.settings_tab = SettingsTab::Plugins;
        self.view = AppView::Settings;
        self.status = "配置内置插件：剪贴板".to_string();
    }

    fn reload_plugins(&mut self) {
        self.plugin_registry.reload(&self.settings.plugins);
        self.icon_cache.prune_for_apps(
            &self.apps,
            &self.plugin_registry.plugins,
            self.settings.clipboard.enabled,
        );
    }

    fn close_settings(&mut self) {
        self.view = AppView::Launcher;
        self.focus_search_requested = true;
        self.status = "就绪".to_string();
    }

    fn resolved_ordered_tiles(&self) -> Vec<(String, LauncherTile)> {
        let mut available_keys = Vec::new();
        let mut tile_map: HashMap<String, LauncherTile> = HashMap::new();

        if self.settings.clipboard.enabled && self.settings.clipboard.pinned {
            let key = BUILTIN_CLIPBOARD_TILE_KEY.to_string();
            available_keys.push(key.clone());
            tile_map.insert(key, LauncherTile::Clipboard);
        }

        for plugin in self.plugin_registry.pinned_plugins(&self.settings.plugins) {
            let key = plugin_tile_order_key(plugin.id());
            if let std::collections::hash_map::Entry::Vacant(slot) = tile_map.entry(key.clone()) {
                available_keys.push(key);
                slot.insert(LauncherTile::Plugin(plugin.id().to_string()));
            }
        }

        for (index, app) in self.apps.iter().enumerate() {
            let key = app_tile_order_key(app);
            if let std::collections::hash_map::Entry::Vacant(slot) = tile_map.entry(key.clone()) {
                available_keys.push(key);
                slot.insert(LauncherTile::App(index));
            }
        }

        let ordered_keys = resolve_tile_order(&self.settings.launcher.tile_order, &available_keys);
        ordered_keys
            .into_iter()
            .filter_map(|key| tile_map.remove(&key).map(|tile| (key, tile)))
            .collect()
    }

    #[cfg(test)]
    fn launcher_item_count(&self) -> usize {
        self.resolved_ordered_tiles().len()
    }

    fn start_clipboard_history_fetch(&mut self, ctx: &egui::Context) {
        if self.pending_clipboard_list || !self.settings.clipboard.enabled {
            return;
        }
        let max_items = self.settings.clipboard.max_items;
        let tx = self.clipboard_list_tx.clone();
        let ctx = ctx.clone();
        self.pending_clipboard_list = true;
        self.pending_clipboard_previews.clear();
        thread::spawn(move || {
            let result = load_history_list(max_items).map_err(|err| err.to_string());
            let _ = tx.send(ClipboardListMessage { result });
            ctx.request_repaint();
        });
    }

    fn open_clipboard(&mut self, ctx: &egui::Context) {
        if !self.settings.clipboard.enabled {
            self.status = "剪贴板未启用".to_string();
            return;
        }
        self.clipboard_items.clear();
        self.clipboard_texture_cache.clear();
        self.clipboard_type_filter = ClipboardTypeFilter::All;
        self.pending_clipboard_list = false;
        self.view = AppView::Clipboard;
        self.status = "正在读取剪贴板".to_string();
        self.start_clipboard_history_fetch(ctx);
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
        self.settings.appearance.opacity = self.settings.appearance.opacity.clamp(60, 100);
        self.settings.appearance.corner_radius = self.settings.appearance.corner_radius.clamp(6, 20);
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
            self.last_searched_query.clear();
            self.active_search_id.fetch_add(1, Ordering::AcqRel);
            self.status = "就绪".to_string();
            return;
        }

        let query = self.query.trim().to_string();
        let provider = self.provider.clone();
        let settings = self.settings.search.clone();
        let id = self.next_search_id;
        self.next_search_id = self.next_search_id.saturating_add(1);
        self.pending_search_id = Some(id);
        self.last_searched_query = query.clone();
        self.active_search_id.store(id, Ordering::Release);
        self.mode = PanelMode::after_submit(&self.query);
        self.status = "搜索中…".to_string();
        let tx = self.search_tx.clone();
        let ctx = ctx.clone();
        let active_search_id = self.active_search_id.clone();
        thread::spawn(move || {
            let result = search_cancellable(&provider, &query, &settings, || {
                active_search_id.load(Ordering::Acquire) != id
            })
            .map_err(|err| err.to_string());
            let _ = tx.send(SearchJobMessage { id, query, result });
            ctx.request_repaint();
        });
    }

    fn poll_background_messages(&mut self, ctx: &egui::Context) {
        while let Ok(discovered) = self.desktop_apps_rx.try_recv() {
            self.discovered_apps = discovered;
            self.discovered_apps_loaded = true;
            self.refresh_apps();
        }
        self.icon_cache.poll(ctx);
        while let Ok(message) = self.search_rx.try_recv() {
            self.apply_search_message(message);
        }
        while let Ok(message) = self.clipboard_list_rx.try_recv() {
            self.apply_clipboard_list_message(message);
        }
        while let Ok(message) = self.clipboard_preview_rx.try_recv() {
            self.apply_clipboard_preview_message(message);
        }
        while let Ok(message) = self.plugin_query_rx.try_recv() {
            self.apply_plugin_query_message(message);
        }
        while let Ok(message) = self.plugin_exec_rx.try_recv() {
            self.apply_plugin_execute_message(message, ctx);
        }
        while let Ok(message) = self.plugin_page_rx.try_recv() {
            self.apply_plugin_page_message(message, ctx);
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

        self.last_searched_query = message.query;
        match message.result {
            Ok(results) => {
                self.status = format!(
                    "{} 个结果 · {}",
                    results.len(),
                    provider_label_for(&self.provider)
                );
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
            if self.pending_search_id.is_some() {
                self.active_search_id.fetch_add(1, Ordering::AcqRel);
            }
            if self.pending_plugin_query_id.is_some() {
                self.active_plugin_query_id.fetch_add(1, Ordering::AcqRel);
            }
            self.mode = PanelMode::Idle;
            self.results.clear();
            self.app_matches.clear();
            self.plugin_matches.clear();
            self.active_plugin_query = None;
            self.clipboard_search_active = false;
            self.clipboard_search_arg.clear();
            self.clipboard_plugin_matched = false;
            self.search_scope = SearchScope::All;
            self.plugin_results.clear();
            self.selected_result = None;
            self.pending_search_id = None;
            self.pending_plugin_query_id = None;
            self.last_searched_query.clear();
            self.last_plugin_searched_query.clear();
            self.query_edit_instant = None;
            if self.status.starts_with("搜索失败")
                || self.status.contains("个结果")
                || self.status == "搜索中…"
                || self.status.starts_with("插件查询")
                || self.status.starts_with("内置插件")
            {
                self.status = "就绪".to_string();
            }
            return;
        }

        self.mode = PanelMode::Search;
        if self.last_seen_query != self.query {
            self.last_seen_query = self.query.clone();
            self.query_edit_instant = Some(Instant::now());
            self.selected_result = None;
        }

        // 内置剪贴板插件关键词路由（`cb ` 或 `剪贴板 `）
        if self.settings.clipboard.enabled {
            if let Some(arg) = parse_clipboard_keyword_query(&self.query) {
                if self.pending_search_id.is_some() {
                    self.active_search_id.fetch_add(1, Ordering::AcqRel);
                    self.pending_search_id = None;
                }
                if self.pending_plugin_query_id.is_some() {
                    self.active_plugin_query_id.fetch_add(1, Ordering::AcqRel);
                    self.pending_plugin_query_id = None;
                }
                self.clipboard_search_active = true;
                self.clipboard_search_arg = arg;
                self.clipboard_plugin_matched = false;
                self.active_plugin_query = None;
                self.results.clear();
                self.app_matches.clear();
                self.plugin_matches.clear();
                self.plugin_results.clear();
                return;
            }
        }
        self.clipboard_search_active = false;
        self.clipboard_search_arg.clear();

        if let Some((plugin, keyword, argument)) = self
            .plugin_registry
            .match_keyword_query(&self.settings.plugins, &self.query)
        {
            if self.pending_search_id.is_some() {
                self.active_search_id.fetch_add(1, Ordering::AcqRel);
                self.pending_search_id = None;
            }
            let plugin_changed = self
                .active_plugin_query
                .as_ref()
                .is_none_or(|prev| prev.plugin_id != plugin.id());
            if plugin_changed {
                self.plugin_results.clear();
                self.last_plugin_searched_query.clear();
            }
            self.active_plugin_query = Some(ActivePluginQuery {
                plugin_id: plugin.id().to_string(),
                plugin_name: plugin.name().to_string(),
                keyword,
                argument,
                debounce_ms: plugin
                    .manifest
                    .trigger
                    .debounce_ms
                    .unwrap_or(DEFAULT_PLUGIN_DEBOUNCE_MS),
            });
            self.clipboard_plugin_matched = false;
            self.results.clear();
            self.app_matches.clear();
            self.plugin_matches.clear();
        } else {
            if self.pending_plugin_query_id.is_some() {
                self.active_plugin_query_id.fetch_add(1, Ordering::AcqRel);
                self.pending_plugin_query_id = None;
            }
            self.active_plugin_query = None;
            self.plugin_results.clear();
            self.last_plugin_searched_query.clear();
            self.app_matches = matching_apps(&self.apps, &self.query, APP_MATCH_LIMIT);
            self.clipboard_plugin_matched =
                self.settings.clipboard.enabled && query_matches_builtin_clipboard(&self.query);
            self.plugin_matches = self.plugin_registry.matching_plugins(
                &self.settings.plugins,
                &self.query,
                PLUGIN_MATCH_LIMIT,
            );
        }
    }

    fn clear_search(&mut self) {
        if self.pending_search_id.is_some() {
            self.active_search_id.fetch_add(1, Ordering::AcqRel);
        }
        if self.pending_plugin_query_id.is_some() {
            self.active_plugin_query_id.fetch_add(1, Ordering::AcqRel);
        }
        self.query.clear();
        self.mode = PanelMode::Idle;
        self.results.clear();
        self.app_matches.clear();
        self.plugin_matches.clear();
        self.active_plugin_query = None;
        self.clipboard_search_active = false;
        self.clipboard_search_arg.clear();
        self.clipboard_plugin_matched = false;
        self.search_scope = SearchScope::All;
        self.plugin_results.clear();
        self.selected_result = None;
        self.pending_search_id = None;
        self.pending_plugin_query_id = None;
        self.last_searched_query.clear();
        self.last_plugin_searched_query.clear();
        self.query_edit_instant = None;
        self.focus_search_requested = true;
        self.status = "就绪".to_string();
    }

    fn scoped_counts(&self) -> (usize, usize, usize) {
        let apps = match self.search_scope {
            SearchScope::All | SearchScope::Apps => self.app_matches.len(),
            _ => 0,
        };
        let plugins = match self.search_scope {
            SearchScope::All | SearchScope::Plugins => {
                usize::from(self.clipboard_plugin_matched) + self.plugin_matches.len()
            }
            _ => 0,
        };
        let files = match self.search_scope {
            SearchScope::All | SearchScope::Files => self.results.len(),
            _ => 0,
        };
        (apps, plugins, files)
    }

    fn search_item_count(&self) -> usize {
        if self.clipboard_search_active {
            filtered_clipboard_indices(&self.clipboard_items, &self.clipboard_search_arg).len()
        } else if self.active_plugin_query.is_some() {
            self.plugin_results.len()
        } else {
            let (apps, plugins, files) = self.scoped_counts();
            apps + plugins + files
        }
    }

    fn open_search_item(&mut self, ctx: &egui::Context, index: usize) {
        if self.clipboard_search_active {
            let indices =
                filtered_clipboard_indices(&self.clipboard_items, &self.clipboard_search_arg);
            if let Some(&item_idx) = indices.get(index) {
                if self.select_clipboard_item(item_idx) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            return;
        }

        if let Some(active) = &self.active_plugin_query {
            let plugin_id = active.plugin_id.clone();
            if let Some(item) = self.plugin_results.get(index).cloned() {
                self.execute_plugin_action(&plugin_id, item.primary_action, ctx);
            }
            return;
        }

        let (apps_len, plugins_len, _) = self.scoped_counts();
        if index < apps_len {
            if let Some(app) = self.app_matches.get(index).cloned() {
                match launch_app_entry(&app) {
                    Ok(()) => {
                        self.status = format!("已启动 {}", app.name);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Err(err) => self.status = format!("启动失败：{err}"),
                }
            }
            return;
        }

        let after_apps = index - apps_len;
        if after_apps < plugins_len {
            let builtin_offset = usize::from(self.clipboard_plugin_matched);
            if self.clipboard_plugin_matched && after_apps == 0 {
                self.clear_search();
                self.open_clipboard(ctx);
                return;
            }
            if let Some(plugin) = self.plugin_matches.get(after_apps - builtin_offset).cloned() {
                self.activate_plugin(plugin.id(), ctx);
            }
            return;
        }

        let file_index = index.checked_sub(apps_len + plugins_len);
        let Some(path) = file_index
            .and_then(|file_index| self.results.get(file_index))
            .map(|result| result.path.clone())
        else {
            return;
        };
        match open_path(&path) {
            Ok(()) => {
                self.status = "已打开".to_string();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(err) => self.status = format!("打开失败：{err}"),
        }
    }

    fn open_containing_folder(&mut self, path: &str, ctx: &egui::Context) {
        let folder = Path::new(path)
            .parent()
            .and_then(|parent| parent.to_str())
            .unwrap_or(path);
        match open_path(folder) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(err) => self.status = format!("打开失败：{err}"),
        }
    }

    fn run_plugin_search(&mut self, ctx: &egui::Context) {
        let Some(active) = &self.active_plugin_query else {
            return;
        };
        let Some(plugin) = self.plugin_registry.find_by_id(&active.plugin_id).cloned() else {
            return;
        };
        let mut request = match self
            .plugin_registry
            .build_request(&plugin, PluginRequestKind::Query)
        {
            Ok(req) => req,
            Err(err) => {
                self.status = err.to_string();
                self.plugin_results.clear();
                return;
            }
        };
        request.query = Some(active.argument.clone());
        request.keyword = Some(active.keyword.clone());

        let id = self.next_plugin_query_id;
        self.next_plugin_query_id = self.next_plugin_query_id.saturating_add(1);
        self.pending_plugin_query_id = Some(id);
        self.active_plugin_query_id.store(id, Ordering::Release);
        let raw_query = self.query.clone();
        self.last_plugin_searched_query = raw_query.clone();
        self.status = format!("插件查询：{}…", plugin.name());

        let tx = self.plugin_query_tx.clone();
        let ctx = ctx.clone();
        let active_id = self.active_plugin_query_id.clone();
        let default_timeout = self.settings.plugins.default_timeout_ms;
        let plugin_id = plugin.id().to_string();
        thread::spawn(move || {
            let result = run_plugin_query_cancellable(&plugin, &request, default_timeout, || {
                active_id.load(Ordering::Acquire) != id
            })
            .map_err(|err| err.to_string());
            let _ = tx.send(PluginQueryMessage {
                id,
                plugin_id,
                raw_query,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn apply_plugin_query_message(&mut self, message: PluginQueryMessage) {
        let id_matches = self.pending_plugin_query_id == Some(message.id);
        if id_matches {
            self.pending_plugin_query_id = None;
        }
        if !id_matches || self.query != message.raw_query {
            return;
        }
        if self
            .active_plugin_query
            .as_ref()
            .is_none_or(|active| active.plugin_id != message.plugin_id)
        {
            return;
        }
        match message.result {
            Ok(response) => {
                if let Some(err) = response.error {
                    self.status = format!("插件错误：{err}");
                    self.plugin_results.clear();
                } else {
                    self.status = response.status.unwrap_or_else(|| {
                        let name = self
                            .active_plugin_query
                            .as_ref()
                            .map(|a| a.plugin_name.as_str())
                            .unwrap_or("插件");
                        format!("{} 个结果 · {name}", response.items.len())
                    });
                    self.plugin_results = response.items;
                    self.selected_result = (!self.plugin_results.is_empty()).then_some(0);
                }
            }
            Err(err) => {
                self.status = format!("插件查询失败：{err}");
                self.plugin_results.clear();
            }
        }
    }

    fn activate_plugin(&mut self, plugin_id: &str, ctx: &egui::Context) {
        let Some(plugin) = self.plugin_registry.find_by_id(plugin_id).cloned() else {
            self.status = "插件不存在".to_string();
            return;
        };
        if !plugin.enabled {
            self.status = format!("插件「{}」已禁用", plugin.name());
            return;
        }

        if plugin.manifest.runtime.mode == PluginRuntimeMode::ExternalWindow {
            match crate::plugin::launch_external_window(&plugin) {
                Ok(()) => {
                    self.status = format!("已启动 {}", plugin.name());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(err) => self.status = format!("启动插件失败：{err}"),
            }
            return;
        }

        if plugin.manifest.capabilities.page {
            self.open_plugin_page(plugin_id, None, ctx);
        } else if plugin.manifest.capabilities.action {
            self.run_plugin_execute_async(plugin_id, None, None, false, ctx);
        } else if plugin.manifest.capabilities.search {
            if let Some(kw) = plugin.primary_keyword() {
                self.view = AppView::Launcher;
                self.query = format!("{kw} ");
                self.focus_search_requested = true;
                self.sync_mode_from_query();
                self.run_plugin_search(ctx);
            } else {
                self.status = format!("插件「{}」未配置触发关键词", plugin.name());
            }
        } else {
            self.status = format!("插件「{}」没有可执行入口", plugin.name());
        }
    }

    fn run_plugin_execute_async(
        &mut self,
        plugin_id: &str,
        action_id: Option<String>,
        payload: Option<serde_json::Value>,
        close_after: bool,
        ctx: &egui::Context,
    ) {
        let Some(plugin) = self.plugin_registry.find_by_id(plugin_id).cloned() else {
            self.status = "插件不存在".to_string();
            return;
        };
        let mut request = match self
            .plugin_registry
            .build_request(&plugin, PluginRequestKind::Execute)
        {
            Ok(req) => req,
            Err(err) => {
                self.status = err.to_string();
                return;
            }
        };
        request.action_id = action_id;
        request.payload = payload;

        self.pending_plugin_exec = true;
        self.status = format!("正在执行 {}…", plugin.name());
        let tx = self.plugin_exec_tx.clone();
        let ctx = ctx.clone();
        let timeout = self.settings.plugins.default_timeout_ms;
        let plugin_id = plugin.id().to_string();
        thread::spawn(move || {
            let result =
                run_plugin_execute(&plugin, &request, timeout).map_err(|err| err.to_string());
            let _ = tx.send(PluginExecuteMessage {
                plugin_id,
                close_after,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn apply_plugin_execute_message(
        &mut self,
        message: PluginExecuteMessage,
        ctx: &egui::Context,
    ) {
        self.pending_plugin_exec = false;
        match message.result {
            Ok(resp) => {
                if let Some(err) = resp.error {
                    self.status = format!("插件执行失败：{err}");
                    return;
                }
                if let Some(status) = resp.status.clone() {
                    self.status = status;
                }
                let actions = resp.collected_actions();
                if let Some(page) = resp.page {
                    if let Some(plugin) = self.plugin_registry.find_by_id(&message.plugin_id) {
                        let mut page_state = PluginPageState::new(plugin);
                        page_state.apply_page(page);
                        self.plugin_page = Some(page_state);
                        self.view = AppView::PluginPage;
                    }
                }
                for act in actions {
                    self.execute_plugin_action(&message.plugin_id, act, ctx);
                }
                if message.close_after {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Err(err) => {
                self.status = format!("插件执行失败：{err}");
            }
        }
    }

    fn open_plugin_page(
        &mut self,
        plugin_id: &str,
        payload: Option<serde_json::Value>,
        ctx: &egui::Context,
    ) {
        let Some(plugin) = self.plugin_registry.find_by_id(plugin_id).cloned() else {
            self.status = "插件不存在".to_string();
            return;
        };
        let mut page_state = PluginPageState::new(&plugin);
        let mut request = match self
            .plugin_registry
            .build_request(&plugin, PluginRequestKind::RenderPage)
        {
            Ok(req) => req,
            Err(err) => {
                page_state.loading = false;
                page_state.error = Some(err.to_string());
                self.plugin_page = Some(page_state);
                self.view = AppView::PluginPage;
                self.status = err.to_string();
                return;
            }
        };
        request.payload = payload;

        self.plugin_page = Some(page_state);
        self.view = AppView::PluginPage;
        self.dispatch_plugin_page_request(&plugin, request, ctx);
    }

    fn dispatch_plugin_page_event(&mut self, event_id: String, ctx: &egui::Context) {
        let Some((plugin_id, form_values)) = self
            .plugin_page
            .as_ref()
            .map(|page| (page.plugin_id.clone(), page.form_values.clone()))
        else {
            return;
        };
        let Some(plugin) = self.plugin_registry.find_by_id(&plugin_id).cloned() else {
            return;
        };
        let mut request = match self
            .plugin_registry
            .build_request(&plugin, PluginRequestKind::PageEvent)
        {
            Ok(req) => req,
            Err(err) => {
                if let Some(page) = &mut self.plugin_page {
                    page.error = Some(err.to_string());
                }
                self.status = err.to_string();
                return;
            }
        };
        request.event_id = Some(event_id);
        request.form_values = form_values;
        if let Some(page) = &mut self.plugin_page {
            page.loading = true;
            page.error = None;
        }
        self.dispatch_plugin_page_request(&plugin, request, ctx);
    }

    fn dispatch_plugin_page_request(
        &mut self,
        plugin: &LoadedPlugin,
        request: crate::plugin::PluginRequest,
        ctx: &egui::Context,
    ) {
        let id = self.next_plugin_page_id;
        self.next_plugin_page_id = self.next_plugin_page_id.saturating_add(1);
        self.pending_plugin_page_id = Some(id);
        self.active_plugin_page_id.store(id, Ordering::Release);
        self.status = format!("{} · 处理中…", plugin.name());

        let tx = self.plugin_page_tx.clone();
        let ctx = ctx.clone();
        let active_id = self.active_plugin_page_id.clone();
        let timeout = self.settings.plugins.default_timeout_ms;
        let plugin = plugin.clone();
        let plugin_id = plugin.id().to_string();
        thread::spawn(move || {
            let result = run_plugin_page_cancellable(&plugin, &request, timeout, || {
                active_id.load(Ordering::Acquire) != id
            })
            .map_err(|err| err.to_string());
            let _ = tx.send(PluginPageMessage {
                id,
                plugin_id,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn apply_plugin_page_message(&mut self, message: PluginPageMessage, ctx: &egui::Context) {
        let id_matches = self.pending_plugin_page_id == Some(message.id);
        if id_matches {
            self.pending_plugin_page_id = None;
        }
        if !id_matches {
            return;
        }
        let Some(page_state) = &mut self.plugin_page else {
            return;
        };
        if page_state.plugin_id != message.plugin_id {
            return;
        }
        match message.result {
            Ok(resp) => {
                let status = resp.status.clone();
                let follow_action = resp.action.clone();
                let close_panel = resp.close_panel;
                page_state.apply_page(resp);
                if let Some(status) = status {
                    self.status = status;
                } else {
                    self.status = "就绪".to_string();
                }
                if let Some(act) = follow_action {
                    self.execute_plugin_action(&message.plugin_id, act, ctx);
                }
                if close_panel {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Err(err) => {
                page_state.loading = false;
                page_state.error = Some(err.clone());
                self.status = format!("插件页面错误：{err}");
            }
        }
    }

    fn execute_plugin_action(
        &mut self,
        plugin_id: &str,
        action: PluginAction,
        ctx: &egui::Context,
    ) {
        match action {
            PluginAction::None => {}
            PluginAction::Copy { text, close_panel } => match copy_text(&text) {
                Ok(()) => {
                    self.status = "已复制到剪贴板".to_string();
                    if close_panel {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Err(err) => self.status = format!("复制失败：{err}"),
            },
            PluginAction::Paste { text, close_panel } => match paste_text(&text) {
                Ok(()) => {
                    self.status = "已复制并粘贴".to_string();
                    if close_panel {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Err(err) => self.status = format!("粘贴失败：{err}"),
            },
            PluginAction::OpenPath { path, close_panel }
            | PluginAction::OpenUrl {
                url: path,
                close_panel,
            } => match open_path(&path) {
                Ok(()) => {
                    self.status = "已打开".to_string();
                    if close_panel {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                Err(err) => self.status = format!("打开失败：{err}"),
            },
            PluginAction::Launch {
                exec,
                args,
                close_panel,
            } => {
                let allowed = self
                    .plugin_registry
                    .find_by_id(plugin_id)
                    .is_some_and(|p| p.manifest.permissions.launch_exec);
                if !allowed {
                    self.status = "插件未声明 launch_exec 权限，已阻止启动外部命令".to_string();
                    return;
                }
                match launch_exec_with_args(&exec, args.as_deref()) {
                    Ok(()) => {
                        self.status = "已执行命令".to_string();
                        if close_panel {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    Err(err) => self.status = format!("执行命令失败：{err}"),
                }
            }
            PluginAction::Notify {
                message,
                close_panel,
            } => {
                self.status = message;
                if close_panel {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            PluginAction::OpenPage { payload } => {
                self.open_plugin_page(plugin_id, payload, ctx);
            }
            PluginAction::Callback {
                action_id,
                payload,
                close_panel,
            } => {
                self.run_plugin_execute_async(
                    plugin_id,
                    Some(action_id),
                    payload,
                    close_panel,
                    ctx,
                );
            }
        }
    }

    fn open_plugin_wizard(&mut self) {
        self.plugin_wizard = Some(PluginWizardState::new());
        self.view = AppView::PluginWizard;
        self.status = "新建脚本插件向导".to_string();
    }

    fn open_plugin_settings(&mut self, plugin_id: &str, return_view: AppView) {
        let Some(plugin) = self.plugin_registry.find_by_id(plugin_id).cloned() else {
            self.status = "插件不存在".to_string();
            return;
        };
        let values = match self.plugin_registry.load_settings_for(&plugin) {
            Ok(values) => values,
            Err(err) => {
                self.status = format!("读取插件配置失败：{err}");
                return;
            }
        };
        self.plugin_settings_editor = Some(PluginSettingsEditorState::from_plugin(&plugin, values));
        self.plugin_settings_return_view = return_view;
        self.view = AppView::PluginSettings;
        self.status = format!("配置插件：{}", plugin.name());
    }

    fn set_plugin_enabled(&mut self, plugin_id: &str, enabled: bool) {
        self.settings
            .plugins
            .disabled
            .retain(|id| id != plugin_id);
        if !enabled {
            self.settings.plugins.disabled.push(plugin_id.to_string());
        }
        self.save_settings_to(&default_settings_path());
        self.reload_plugins();
        self.status = if enabled {
            format!("已启用插件 {plugin_id}")
        } else {
            format!("已禁用插件 {plugin_id}")
        };
    }

    fn set_plugin_pinned(&mut self, plugin_id: &str, pinned: bool) {
        self.settings.plugins.pinned.retain(|id| id != plugin_id);
        let tile_key = plugin_tile_order_key(plugin_id);
        if pinned {
            self.settings.plugins.pinned.push(plugin_id.to_string());
            if !self.settings.launcher.tile_order.is_empty()
                && !self
                    .settings
                    .launcher
                    .tile_order
                    .iter()
                    .any(|k| k == &tile_key)
            {
                let insert_at = self
                    .settings
                    .launcher
                    .tile_order
                    .iter()
                    .position(|k| k == BUILTIN_CLIPBOARD_TILE_KEY)
                    .map(|idx| idx + 1)
                    .unwrap_or(0);
                self.settings
                    .launcher
                    .tile_order
                    .insert(insert_at, tile_key);
            }
        } else {
            self.settings
                .launcher
                .tile_order
                .retain(|k| k != &tile_key);
        }
        self.save_settings_to(&default_settings_path());
        self.reload_plugins();
        self.status = if pinned {
            format!("已固定到主页：{plugin_id}")
        } else {
            format!("已取消固定：{plugin_id}")
        };
    }

    fn handle_plugin_manager_action(
        &mut self,
        action: PluginManagerAction,
        ctx: &egui::Context,
    ) {
        match action {
            PluginManagerAction::None => {}
            PluginManagerAction::ToggleGlobalEnabled(enabled) => {
                self.settings.plugins.enabled = enabled;
                self.save_settings_to(&default_settings_path());
                self.status = if enabled {
                    "已启用插件系统".to_string()
                } else {
                    "已关闭插件系统".to_string()
                };
            }
            PluginManagerAction::Reload => {
                self.reload_plugins();
                self.status = format!("已刷新，发现 {} 个插件", self.plugin_registry.plugins.len());
            }
            PluginManagerAction::OpenWizard => self.open_plugin_wizard(),
            PluginManagerAction::ImportDir(path) => {
                let target_root = primary_plugins_dir(&self.settings.plugins);
                match import_plugin_dir(Path::new(&path), &target_root) {
                    Ok(imported) => {
                        self.plugin_manager_ui.import_path.clear();
                        self.plugin_manager_ui.show_import = false;
                        self.reload_plugins();
                        self.status = format!("已导入插件：{}", imported.name());
                    }
                    Err(err) => self.status = format!("导入插件失败：{err}"),
                }
            }
            PluginManagerAction::TogglePluginEnabled(id, enabled) => {
                self.set_plugin_enabled(&id, enabled);
            }
            PluginManagerAction::TogglePluginPinned(id, pinned) => {
                self.set_plugin_pinned(&id, pinned);
            }
            PluginManagerAction::OpenPlugin(id) => {
                self.activate_plugin(&id, ctx);
            }
            PluginManagerAction::OpenPluginSettings(id) => {
                self.open_plugin_settings(&id, AppView::Settings);
            }
            PluginManagerAction::OpenPluginFolder(path) => {
                if let Err(err) = open_path(&path.display().to_string()) {
                    self.status = format!("打开目录失败：{err}");
                }
            }
            PluginManagerAction::OpenPluginsRootDir => {
                let root = primary_plugins_dir(&self.settings.plugins);
                let _ = std::fs::create_dir_all(&root);
                if let Err(err) = open_path(&root.display().to_string()) {
                    self.status = format!("打开插件目录失败：{err}");
                }
            }
            PluginManagerAction::DeletePlugin(id) => {
                let Some(plugin) = self.plugin_registry.find_by_id(&id).cloned() else {
                    return;
                };
                let managed = resolve_plugin_dirs(&self.settings.plugins.dirs);
                match delete_plugin_dir(&plugin, &managed) {
                    Ok(()) => {
                        let _ = delete_plugin_config_and_secrets(
                            &id,
                            &self.plugin_registry.config_dir,
                            &self.plugin_registry.secrets_dir,
                        );
                        self.settings.plugins.disabled.retain(|item| item != &id);
                        self.settings.plugins.pinned.retain(|item| item != &id);
                        let tile_key = plugin_tile_order_key(&id);
                        self.settings
                            .launcher
                            .tile_order
                            .retain(|k| k != &tile_key);
                        self.save_settings_to(&default_settings_path());
                        self.reload_plugins();
                        self.status = format!("已删除插件：{}", plugin.name());
                    }
                    Err(err) => self.status = format!("删除插件失败：{err}"),
                }
            }
            PluginManagerAction::ToggleClipboardEnabled(enabled) => {
                self.settings.clipboard.enabled = enabled;
                self.save_settings_to(&default_settings_path());
                self.status = if enabled {
                    "已启用内置插件：剪贴板".to_string()
                } else {
                    "已禁用内置插件：剪贴板".to_string()
                };
            }
            PluginManagerAction::ToggleClipboardPinned(pinned) => {
                self.settings.clipboard.pinned = pinned;
                if pinned {
                    if !self
                        .settings
                        .launcher
                        .tile_order
                        .iter()
                        .any(|k| k == BUILTIN_CLIPBOARD_TILE_KEY)
                    {
                        self.settings
                            .launcher
                            .tile_order
                            .insert(0, BUILTIN_CLIPBOARD_TILE_KEY.to_string());
                    }
                } else {
                    self.settings
                        .launcher
                        .tile_order
                        .retain(|k| k != BUILTIN_CLIPBOARD_TILE_KEY);
                }
                self.save_settings_to(&default_settings_path());
                self.status = if pinned {
                    "已将「剪贴板」固定到主页".to_string()
                } else {
                    "已将「剪贴板」取消固定".to_string()
                };
            }
            PluginManagerAction::OpenClipboard => {
                self.open_clipboard(ctx);
            }
            PluginManagerAction::UpdateClipboardMaxItems(max_items) => {
                self.settings.clipboard.max_items = max_items.clamp(1, 100);
                self.save_settings_to(&default_settings_path());
                self.status = format!("剪贴板最大保留 {} 条", self.settings.clipboard.max_items);
            }
            PluginManagerAction::ToggleClipboardAutoPaste(auto_paste) => {
                self.settings.clipboard.auto_paste = auto_paste;
                self.save_settings_to(&default_settings_path());
                self.status = if auto_paste {
                    "已开启剪贴板自动粘贴".to_string()
                } else {
                    "已关闭剪贴板自动粘贴".to_string()
                };
            }
        }
    }
}

impl eframe::App for LarjApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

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
            ctx.request_repaint_after(UNFOCUSED_POLL_INTERVAL);
        }

        if !self.placement_applied {
            if startup_placement_enabled(env::var_os("LARJ_SKIP_STARTUP_PLACEMENT")) {
                try_apply_startup_placement(&self.settings, self.startup_cursor);
            }
            self.startup_cursor = None;
            self.placement_applied = true;
        }

        if self.settings.appearance != self.applied_appearance {
            self.applied_appearance = self.settings.appearance.clone();
            self.palette = ThemePalette::from_appearance(&self.applied_appearance);
            apply_style(ctx, &self.palette);
        }

        self.poll_background_messages(ctx);
        self.sync_mode_from_query();
        if self.view == AppView::Launcher
            && self.clipboard_search_active
            && self.clipboard_items.is_empty()
            && !self.pending_clipboard_list
        {
            self.start_clipboard_history_fetch(ctx);
        }
        // 输入停止后 egui 不再主动重绘，防抖到期的判断就没有帧可跑；
        // 显式安排一次到点重绘，保证实时搜索与插件查询一定能触发。
        if self.query_edit_instant.is_some() && !self.clipboard_search_active {
            let delay = self
                .active_plugin_query
                .as_ref()
                .map(|q| Duration::from_millis(q.debounce_ms))
                .unwrap_or(LIVE_SEARCH_DEBOUNCE);
            ctx.request_repaint_after(delay);
        }
        self.sync_window_dimensions(ctx);
        self.handle_global_keys(ctx);
        if self.view == AppView::Launcher && !self.clipboard_search_active {
            if let Some(debounce_ms) = self.active_plugin_query.as_ref().map(|q| q.debounce_ms) {
                if let Some(edit_instant) = self.query_edit_instant {
                    if Instant::now().duration_since(edit_instant)
                        >= Duration::from_millis(debounce_ms)
                        && self.query != self.last_plugin_searched_query
                    {
                        self.query_edit_instant = None;
                        self.run_plugin_search(ctx);
                    }
                }
            } else if live_search_due(
                self.query_edit_instant,
                Instant::now(),
                &self.query,
                &self.last_searched_query,
                LIVE_SEARCH_DEBOUNCE,
            ) {
                self.query_edit_instant = None;
                if provider_supports_live_search(&self.provider) {
                    self.run_search(ctx);
                } else {
                    self.status = "未检测到 plocate，按 Enter 手动搜索".to_string();
                }
            }
        }

        let palette = self.palette;
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let outer_rect = ui.max_rect();
                let rounding = egui::Rounding::same(palette.corner_radius as f32);
                // 彻底无框：仅绘制半透明表面，不描外深框线
                ui.painter()
                    .rect_filled(outer_rect, rounding, palette.panel_bg);

                let status_height = 28.0;
                let body_rect = egui::Rect::from_min_max(
                    outer_rect.min,
                    egui::pos2(
                        outer_rect.right(),
                        (outer_rect.bottom() - status_height).max(outer_rect.top()),
                    ),
                );
                let status_rect = egui::Rect::from_min_max(
                    egui::pos2(outer_rect.left(), body_rect.bottom()),
                    outer_rect.max,
                );

                let body_margin = match self.view {
                    AppView::Launcher | AppView::Settings => egui::Margin::ZERO,
                    _ => egui::Margin::symmetric(16.0, 12.0),
                };
                ui.allocate_ui_at_rect(body_rect, |ui| {
                    egui::Frame::none()
                        .inner_margin(body_margin)
                        .show(ui, |ui| match self.view {
                            AppView::Launcher => self.render_launcher(ui, ctx),
                            AppView::Settings => self.render_settings_page(ui, ctx),
                            AppView::AppEditor => self.render_app_editor_page(ui, ctx),
                            AppView::Clipboard => self.render_clipboard_page(ui, ctx),
                            AppView::PluginWizard => self.render_plugin_wizard_view(ui),
                            AppView::PluginSettings => self.render_plugin_settings_view(ui),
                            AppView::PluginPage => self.render_plugin_page_view(ui, ctx),
                        });
                });

                self.render_status_bar_in_rect(ui, status_rect);

                // 1px 极细毛玻璃内高光轮廓（在全内容之上柔和收边，而非生硬黑框）
                if palette.panel_inner_rim.a() > 0 {
                    ui.painter().rect_stroke(
                        outer_rect.shrink(0.5),
                        rounding,
                        egui::Stroke::new(1.0, palette.panel_inner_rim),
                    );
                }
            });
    }
}

impl LarjApp {
    fn sync_window_dimensions(&mut self, ctx: &egui::Context) {
        let target = match self.view {
            AppView::Launcher => launcher_window_dimensions(&self.settings.launcher),
            AppView::Settings
            | AppView::AppEditor
            | AppView::Clipboard
            | AppView::PluginWizard
            | AppView::PluginSettings
            | AppView::PluginPage => editor_window_dimensions(&self.settings.launcher),
        };
        if self.applied_window_dimensions == Some(target) {
            return;
        }
        let first_sync = self.applied_window_dimensions.is_none();
        self.applied_window_dimensions = Some(target);

        // 启动时启动器尺寸已由 daemon 预映射窗口规则确定，无需再调整；
        // 只有视图切换才需要通知 compositor / 窗口改变尺寸。
        if first_sync && self.view == AppView::Launcher {
            return;
        }

        // Hyprland 下由 compositor dispatch 定尺寸（Wayland 客户端自调会被
        // 组合器改写）；其余平台用 InnerSize 兜底。
        if !try_apply_view_resize(&self.settings, target) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                target.width as f32,
                target.height as f32,
            )));
        }
    }

    fn handle_global_keys(&mut self, ctx: &egui::Context) {
        if escape_requested(ctx) {
            if let Some(active_drag) = self.tile_drag.dragging.take() {
                self.settings.launcher.tile_order = active_drag.snapshot_order;
                self.tile_drag.pressing = None;
                self.tile_drag.suppress_click_until =
                    Some(Instant::now() + DRAG_CLICK_SUPPRESS_DURATION);
                self.status = "已取消磁贴排序".to_string();
                return;
            }
            self.tile_drag.pressing = None;
            match escape_action(self.view, self.mode, !self.query.trim().is_empty()) {
                EscapeAction::ClosePanel => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
                EscapeAction::ClearSearch => self.clear_search(),
                EscapeAction::BackToLauncher => match self.view {
                    AppView::Settings => self.close_settings(),
                    AppView::AppEditor => self.cancel_app_editor(),
                    AppView::Clipboard => {
                        self.view = AppView::Launcher;
                        self.focus_search_requested = true;
                        self.status = "就绪".to_string();
                    }
                    AppView::PluginWizard => {
                        self.plugin_wizard = None;
                        self.open_plugins_manager();
                    }
                    AppView::PluginSettings => {
                        self.plugin_settings_editor = None;
                        if self.plugin_settings_return_view == AppView::PluginPage
                            && self.plugin_page.is_some()
                        {
                            self.view = AppView::PluginPage;
                            self.status = "就绪".to_string();
                        } else {
                            self.open_plugins_manager();
                        }
                    }
                    AppView::PluginPage => {
                        self.active_plugin_page_id.fetch_add(1, Ordering::AcqRel);
                        self.pending_plugin_page_id = None;
                        self.plugin_page = None;
                        self.view = AppView::Launcher;
                        self.focus_search_requested = true;
                        self.status = "就绪".to_string();
                    }
                    AppView::Launcher => {}
                },
            }
        }

        // 在插件域（Scope Chip）且参数为空时按 Backspace 直接退出该域
        if self.view == AppView::Launcher
            && self.search_input_focused
            && ctx.input(|input| input.key_pressed(egui::Key::Backspace))
        {
            let empty_cb_scope = self.clipboard_search_active && self.clipboard_search_arg.is_empty();
            let empty_plugin_scope = self
                .active_plugin_query
                .as_ref()
                .is_some_and(|active| active.argument.is_empty());
            if empty_cb_scope || empty_plugin_scope {
                self.clear_search();
                return;
            }
        }

        if self.view == AppView::Clipboard
            && self.clipboard_filter.trim().is_empty()
            && !self.clipboard_filter_focused
            && !self.clipboard_items.is_empty()
        {
            if let Some(digit) = pressed_digit(ctx) {
                let visible = filtered_clipboard_indices_by_type(
                    &self.clipboard_items,
                    &self.clipboard_filter,
                    self.clipboard_type_filter,
                );
                if let Some(&item_index) = visible.get((digit - 1) as usize) {
                    if self.select_clipboard_item(item_index) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }

        let enter_pressed = ctx.input(|input| input.key_pressed(egui::Key::Enter));
        if enter_pressed {
            let enter = enter_action(
                self.view,
                self.mode,
                self.search_item_count(),
                self.search_input_focused,
                !self.query.trim().is_empty(),
            );
            match enter {
                EnterAction::OpenResult => {
                    let index = self
                        .selected_result
                        .take()
                        .unwrap_or(0)
                        .min(self.search_item_count().saturating_sub(1));
                    self.open_search_item(ctx, index);
                }
                EnterAction::RunSearch => {
                    if self.clipboard_search_active {
                        self.start_clipboard_history_fetch(ctx);
                    } else if self.active_plugin_query.is_some() {
                        self.run_plugin_search(ctx);
                    } else {
                        self.run_search(ctx);
                    }
                }
                EnterAction::None => {}
            }
        }

        if self.view == AppView::Launcher && self.mode == PanelMode::Search {
            let count = self.search_item_count();
            let moved = if arrow_down_pressed(ctx) {
                Some(move_selection(self.selected_result, count, 1))
            } else if arrow_up_pressed(ctx) {
                Some(move_selection(self.selected_result, count, -1))
            } else {
                None
            };
            if let Some(next) = moved {
                self.selected_result = next;
                self.scroll_selected_into_view = true;
            }
        }
    }

    fn render_status_bar_in_rect(&self, ui: &mut egui::Ui, rect: egui::Rect) {
        let palette = self.palette;
        let radius = palette.corner_radius as f32;
        ui.painter().rect_filled(
            rect,
            egui::Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: radius,
                se: radius,
            },
            palette.status_bar_bg,
        );
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.top()),
                egui::pos2(rect.right(), rect.top()),
            ],
            egui::Stroke::new(1.0, palette.divider),
        );

        let dot_color = if self.tile_drag.dragging.is_some()
            || self.pending_search_id.is_some()
            || self.pending_clipboard_list
            || self.pending_plugin_query_id.is_some()
            || self.pending_plugin_exec
            || self.pending_plugin_page_id.is_some()
        {
            palette.accent
        } else if self.status.contains("失败")
            || self.status.contains("不可用")
            || self.status.contains("错误")
            || self.status.contains("无效")
        {
            palette.danger
        } else {
            with_alpha(palette.accent, 170)
        };
        let dot_center = egui::pos2(rect.left() + 14.0, rect.center().y);
        ui.painter().circle_filled(dot_center, 3.0, dot_color);

        // 右侧物理键帽快捷键提示
        let mut cursor_x = rect.right() - 12.0;
        let center_y = rect.center().y;
        let wide = rect.width() >= 400.0;
        if self.tile_drag.dragging.is_some() {
            let w1 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "Esc", "取消", &palette);
            cursor_x -= w1 + 10.0;
            let w2 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "松手", "落位", &palette);
            cursor_x -= w2 + 12.0;
        } else {
            match (self.view, self.mode) {
                (AppView::Launcher, PanelMode::Idle) => {
                    let w1 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "Esc", "隐藏", &palette);
                    cursor_x -= w1 + 10.0;
                    if wide {
                        let w2 =
                            paint_keycap_hint_rtl(ui, cursor_x, center_y, "长按", "排序", &palette);
                        cursor_x -= w2 + 12.0;
                    }
                }
                (AppView::Launcher, PanelMode::Search) => {
                    let w1 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "Esc", "清空", &palette);
                    cursor_x -= w1 + 10.0;
                    let w2 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "↵", "打开", &palette);
                    cursor_x -= w2 + 10.0;
                    if rect.width() >= 440.0 {
                        let w3 =
                            paint_keycap_hint_rtl(ui, cursor_x, center_y, "↑↓", "选择", &palette);
                        cursor_x -= w3 + 12.0;
                    }
                }
                (AppView::Clipboard, _) => {
                    let w1 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "Esc", "返回", &palette);
                    cursor_x -= w1 + 10.0;
                    if wide {
                        let w2 =
                            paint_keycap_hint_rtl(ui, cursor_x, center_y, "1-9", "速贴", &palette);
                        cursor_x -= w2 + 12.0;
                    }
                }
                _ => {
                    let w1 = paint_keycap_hint_rtl(ui, cursor_x, center_y, "Esc", "返回", &palette);
                    cursor_x -= w1 + 12.0;
                }
            }
        }

        let status_max_x = (cursor_x - 6.0).max(rect.left() + 60.0);
        let status_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 24.0, rect.top()),
            egui::pos2(status_max_x, rect.bottom()),
        );
        let font = egui::FontId::proportional(11.0);
        let status_text = elide_text_to_width(ui, &self.status, &font, status_rect.width());
        ui.painter().text(
            egui::pos2(status_rect.left(), center_y),
            egui::Align2::LEFT_CENTER,
            status_text,
            font,
            palette.text_secondary,
        );
    }

    fn render_launcher(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_search_row(ui, ctx);
        self.render_search_index_status(ui);

        match self.mode {
            PanelMode::Idle => self.render_idle_grid(ui, ctx),
            PanelMode::Search => self.render_search_results(ui, ctx),
        }
    }

    fn render_search_row(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let palette = self.palette;
        let layout = search_input_layout();
        let is_searching = self.pending_search_id.is_some()
            || self.pending_plugin_query_id.is_some()
            || (self.clipboard_search_active && self.pending_clipboard_list);
        let input_id = ui.make_persistent_id("launcher-search-input");

        let mut open_add_editor = false;
        let mut open_settings = false;
        let mut should_clear = false;

        let bar_height = layout.height + 8.0;
        let (bar_rect, bar_bg_resp) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), bar_height),
            egui::Sense::click(),
        );
        if self.focus_search_requested {
            ui.memory_mut(|memory| memory.request_focus(input_id));
            self.focus_search_requested = false;
        }
        let has_focus = ui.memory(|memory| memory.has_focus(input_id));
        let focus_t = ui
            .ctx()
            .animate_bool_with_time(input_id.with("cmd-focus"), has_focus, 0.14);

        let inner_rect = egui::Rect::from_min_max(
            egui::pos2(bar_rect.left() + layout.horizontal_padding + 6.0, bar_rect.top()),
            egui::pos2(bar_rect.right() - (layout.horizontal_padding + 2.0), bar_rect.bottom()),
        );

        let mut bar_ui = ui.child_ui(
            inner_rect,
            egui::Layout::left_to_right(egui::Align::Center),
        );
        bar_ui.spacing_mut().item_spacing.x = 6.0;

        // 左侧搜索图标（无边框）
        let (icon_rect, _) = bar_ui.allocate_exact_size(egui::vec2(18.0, 24.0), egui::Sense::hover());
        let icon_color = if is_searching {
            palette.accent
        } else {
            lerp_color(palette.text_muted, palette.accent_text, focus_t)
        };
        paint_search_icon(bar_ui.painter(), icon_rect.center(), 6.3, icon_color);

        // 中部插件域 Scope Chip（`cb ` 内置剪贴板或外部关键词插件）
        let active_plugin_info = self
            .active_plugin_query
            .as_ref()
            .map(|q| (q.plugin_name.clone(), q.keyword.clone(), q.argument.clone()));
        if self.clipboard_search_active {
            let (_, closed) = scope_chip(&mut bar_ui, "cb-scope-chip", "剪贴板", true, &palette);
            if closed {
                should_clear = true;
            }
        } else if let Some((ref plugin_name, _, _)) = active_plugin_info {
            let (_, closed) =
                scope_chip(&mut bar_ui, "plugin-scope-chip", plugin_name, false, &palette);
            if closed {
                should_clear = true;
            }
        }

        // 右侧动作区预留宽度：清空 × + `+` 添加应用 + `⚙` 偏好设置（彻底无框，不再重复剪贴板按钮）
        let has_clear = !self.query.is_empty();
        let right_reserve = 30.0 + 6.0 + 30.0 + if has_clear { 26.0 + 6.0 } else { 0.0 };
        let input_width = (bar_ui.available_width() - right_reserve).max(80.0);

        let (input_rect, _) = bar_ui.allocate_exact_size(
            egui::vec2(input_width, layout.text_height.max(24.0)),
            egui::Sense::hover(),
        );

        let text_resp = if self.clipboard_search_active {
            let mut arg = self.clipboard_search_arg.clone();
            if arg.is_empty() {
                let font_id = egui::FontId::proportional(13.5);
                let hint = elide_text_to_width(&bar_ui, "过滤剪贴板历史…", &font_id, input_width);
                bar_ui.painter().text(
                    egui::pos2(input_rect.left() + 2.0, input_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    hint,
                    font_id,
                    palette.text_muted,
                );
            }
            let resp = bar_ui.put(
                input_rect,
                egui::TextEdit::singleline(&mut arg)
                    .id(input_id)
                    .font(egui::FontId::proportional(13.5))
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .vertical_align(egui::Align::Center)
                    .desired_width(input_rect.width())
                    .clip_text(true),
            );
            if resp.changed() {
                self.query = format!("cb {arg}");
                self.clipboard_search_arg = arg;
            }
            resp
        } else if let Some((_, ref kw, ref current_arg)) = active_plugin_info {
            let mut arg = current_arg.clone();
            if arg.is_empty() {
                let font_id = egui::FontId::proportional(13.5);
                let hint = elide_text_to_width(&bar_ui, "输入查询参数…", &font_id, input_width);
                bar_ui.painter().text(
                    egui::pos2(input_rect.left() + 2.0, input_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    hint,
                    font_id,
                    palette.text_muted,
                );
            }
            let resp = bar_ui.put(
                input_rect,
                egui::TextEdit::singleline(&mut arg)
                    .id(input_id)
                    .font(egui::FontId::proportional(13.5))
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .vertical_align(egui::Align::Center)
                    .desired_width(input_rect.width())
                    .clip_text(true),
            );
            if resp.changed() {
                self.query = format!("{kw} {arg}");
            }
            resp
        } else {
            if self.query.is_empty() {
                let font_id = egui::FontId::proportional(13.5);
                let hint = elide_text_to_width(&bar_ui, SEARCH_INPUT_HINT, &font_id, input_width);
                bar_ui.painter().text(
                    egui::pos2(input_rect.left() + 2.0, input_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    hint,
                    font_id,
                    palette.text_muted,
                );
            }
            bar_ui.put(
                input_rect,
                egui::TextEdit::singleline(&mut self.query)
                    .id(input_id)
                    .font(egui::FontId::proportional(13.5))
                    .frame(false)
                    .margin(egui::Margin::ZERO)
                    .vertical_align(egui::Align::Center)
                    .desired_width(input_rect.width())
                    .clip_text(true),
            )
        };

        self.search_input_focused = text_resp.has_focus();
        if bar_bg_resp.clicked() && !text_resp.has_focus() {
            ui.memory_mut(|memory| memory.request_focus(input_id));
        }

        // 右侧无框透明幽灵按钮组
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_action_button(
                ui,
                "settings-button",
                egui::vec2(30.0, 30.0),
                "偏好设置",
                false,
                &palette,
                |painter, rect, color| {
                    paint_settings_icon(painter, rect.center(), rect.width() * 0.50, color)
                },
            )
            .clicked()
            {
                open_settings = true;
            }

            if icon_action_button(
                ui,
                "top-add-app-button",
                egui::vec2(30.0, 30.0),
                "添加应用",
                false,
                &palette,
                |painter, rect, color| paint_plus_icon(painter, rect.center(), 6.0, color),
            )
            .clicked()
            {
                open_add_editor = true;
            }

            if has_clear {
                let (clear_rect, clear_resp) =
                    ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                let clear_resp = clear_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("清空搜索 (Esc)");
                if clear_resp.hovered() {
                    ui.painter()
                        .circle_filled(clear_rect.center(), 10.0, palette.surface_hover);
                }
                ui.painter().text(
                    clear_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::proportional(14.5),
                    if clear_resp.hovered() {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    },
                );
                if clear_resp.clicked() {
                    should_clear = true;
                }
            }
        });

        // 顶栏下方 1px 通栏分割细线（聚焦时带柔和主题色过渡）
        let divider_color = lerp_color(palette.divider, palette.accent_border, focus_t * 0.75);
        ui.painter().line_segment(
            [
                egui::pos2(bar_rect.left(), bar_rect.bottom()),
                egui::pos2(bar_rect.right(), bar_rect.bottom()),
            ],
            egui::Stroke::new(1.0, divider_color),
        );

        if should_clear {
            self.clear_search();
        } else if open_add_editor {
            self.open_new_app_editor();
        } else if open_settings {
            self.open_settings();
        }
    }

    fn render_idle_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        enum IdleGridAction {
            None,
            OpenClipboard,
            OpenClipboardConfig,
            UnpinClipboard,
            ActivatePlugin(String),
            OpenPluginSettings(String),
            UnpinPlugin(String),
            LaunchApp(usize),
            EditApp(usize),
            DeleteApp(usize),
            MoveTile(String, isize),
            OpenNewEditor,
        }

        struct TileRenderItem {
            key: String,
            tile: LauncherTile,
            label: String,
            tooltip: String,
            icon: Option<String>,
            texture: Option<egui::TextureHandle>,
            is_clipboard: bool,
            is_plugin: bool,
            has_plugin_settings: bool,
            custom_index: Option<usize>,
        }

        let now = Instant::now();
        // 清理过期的落位高亮与点击抑制窗口
        if self
            .tile_drag
            .just_landed
            .as_ref()
            .is_some_and(|(_, at)| now.duration_since(*at) >= LANDED_HIGHLIGHT_DURATION)
        {
            self.tile_drag.just_landed = None;
        }
        if self
            .tile_drag
            .suppress_click_until
            .is_some_and(|until| now >= until)
        {
            self.tile_drag.suppress_click_until = None;
        }

        let ordered_tiles = self.resolved_ordered_tiles();
        let mut items = Vec::with_capacity(ordered_tiles.len());
        for (key, tile) in ordered_tiles {
            match &tile {
                LauncherTile::Clipboard => {
                    items.push(TileRenderItem {
                        key,
                        tile,
                        label: "剪贴板".to_string(),
                        tooltip: "剪贴板（内置插件）\n打开历史记录或输入 cb ␣ 检索\n长按拖动排序"
                            .to_string(),
                        icon: None,
                        texture: None,
                        is_clipboard: true,
                        is_plugin: true,
                        has_plugin_settings: true,
                        custom_index: None,
                    });
                }
                LauncherTile::Plugin(plugin_id) => {
                    if let Some(plugin) = self.plugin_registry.find_by_id(plugin_id).cloned() {
                        let texture = self
                            .icon_cache
                            .texture_for(ctx, plugin.resolved_icon.as_deref())
                            .cloned();
                        let mut tooltip = format!("{}（插件）", plugin.name());
                        if !plugin.manifest.description.is_empty() {
                            tooltip.push('\n');
                            tooltip.push_str(&plugin.manifest.description);
                        }
                        if let Some(kw) = plugin.primary_keyword() {
                            tooltip.push_str(&format!("\n触发关键词：{kw} ␣"));
                        }
                        tooltip.push_str("\n长按拖动排序");
                        items.push(TileRenderItem {
                            key,
                            tile,
                            label: plugin.name().to_string(),
                            tooltip,
                            icon: plugin.resolved_icon.clone(),
                            texture,
                            is_clipboard: false,
                            is_plugin: true,
                            has_plugin_settings: !plugin.manifest.settings.is_empty(),
                            custom_index: None,
                        });
                    }
                }
                LauncherTile::App(app_index) => {
                    if let Some(app) = self.apps.get(*app_index) {
                        let texture = self.icon_cache.texture_for(ctx, app.icon.as_deref()).cloned();
                        items.push(TileRenderItem {
                            key,
                            tile,
                            label: app.name.clone(),
                            tooltip: format!("{}\n{}\n长按拖动排序", app.name, app.exec),
                            icon: app.icon.clone(),
                            texture,
                            is_clipboard: false,
                            is_plugin: false,
                            has_plugin_settings: false,
                            custom_index: app.custom_index,
                        });
                    }
                }
            }
        }

        let mut action = IdleGridAction::None;
        let palette = self.palette;
        let metrics = launcher_card_metrics(self.settings.launcher.columns);
        let pointer_down = ctx.input(|i| i.pointer.primary_down());
        let pointer_pressed = ctx.input(|i| i.pointer.primary_pressed());
        let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

        // 若正在长按蓄力但已松手或指针移出容差，则取消蓄力
        if let Some(hold) = &self.tile_drag.pressing {
            if !pointer_down {
                self.tile_drag.pressing = None;
            } else if let Some(pos) = pointer_pos {
                if pos.distance(hold.press_pos) > LONG_PRESS_MOVE_TOLERANCE {
                    self.tile_drag.pressing = None;
                }
            }
        }

        // 若长按蓄力达到 280ms，升格为拖动排序态
        let promote_key = self.tile_drag.pressing.as_ref().and_then(|hold| {
            if now.duration_since(hold.started_at) >= LONG_PRESS_DRAG_DELAY {
                Some((hold.key.clone(), hold.tile_rect))
            } else {
                None
            }
        });
        if let Some((key, tile_rect)) = promote_key {
            self.tile_drag.pressing = None;
            if let Some(item) = items.iter().find(|it| it.key == key) {
                let current_order: Vec<String> = items.iter().map(|it| it.key.clone()).collect();
                self.settings.launcher.tile_order = current_order.clone();
                let raw_offset = pointer_pos
                    .map(|p| p - tile_rect.min)
                    .unwrap_or(tile_rect.size() * 0.5);
                let pointer_offset = egui::vec2(
                    raw_offset.x.clamp(8.0, (tile_rect.width() - 8.0).max(8.0)),
                    raw_offset.y.clamp(8.0, (tile_rect.height() - 8.0).max(8.0)),
                );
                self.status = format!("拖动中：「{}」· 移至目标位置松手保存", item.label);
                self.tile_drag.dragging = Some(ActiveTileDrag {
                    key: item.key.clone(),
                    label: item.label.clone(),
                    icon: item.icon.clone(),
                    is_clipboard: item.is_clipboard,
                    is_plugin: item.is_plugin,
                    pointer_offset,
                    tile_size: tile_rect.size(),
                    snapshot_order: current_order,
                });
            }
        }

        let mut rendered_tile_rects: Vec<(String, egui::Rect)> = Vec::with_capacity(items.len());
        let mut new_press_hold: Option<TilePressHold> = None;
        let is_dragging = self.tile_drag.dragging.is_some();
        let click_suppressed =
            is_dragging || self.tile_drag.suppress_click_until.is_some_and(|t| now < t);
        let dragging_key = self
            .tile_drag
            .dragging
            .as_ref()
            .map(|active| active.key.clone());

        egui::Frame::none()
            .inner_margin(egui::Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                if items.is_empty() {
                    empty_state(ui, "主页暂无磁贴，点击右上角 + 添加应用或到设置固定插件", &palette);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if styled_button(
                            ui,
                            "empty-grid-add-app",
                            [96.0, 32.0],
                            "+ 添加应用",
                            true,
                            &palette,
                        )
                        .clicked()
                        {
                            action = IdleGridAction::OpenNewEditor;
                        }
                    });
                    return;
                }

                let max_height = ui.available_height().max(launcher_grid_max_height(
                    items.len(),
                    metrics,
                    self.settings.launcher.rows,
                ));
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .drag_to_scroll(false)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let tile_width = ((ui.available_width()
                            - metrics.horizontal_spacing * (metrics.columns as f32 - 1.0))
                            / metrics.columns as f32)
                            .max(76.0);
                        egui::Grid::new("unified-tile-grid")
                            .num_columns(metrics.columns)
                            .spacing([metrics.horizontal_spacing, metrics.vertical_spacing])
                            .show(ui, |ui| {
                                for (idx, item) in items.iter().enumerate() {
                                    let is_placeholder =
                                        dragging_key.as_deref() == Some(item.key.as_str());
                                    let charge_progress = self
                                        .tile_drag
                                        .pressing
                                        .as_ref()
                                        .filter(|hold| hold.key == item.key)
                                        .map(|hold| {
                                            (now.duration_since(hold.started_at).as_secs_f32()
                                                / LONG_PRESS_DRAG_DELAY.as_secs_f32())
                                            .clamp(0.0, 1.0)
                                        });
                                    let landed_t = self
                                        .tile_drag
                                        .just_landed
                                        .as_ref()
                                        .filter(|(k, _)| k == &item.key)
                                        .map(|(_, at)| {
                                            (1.0 - now.duration_since(*at).as_secs_f32()
                                                / LANDED_HIGHLIGHT_DURATION.as_secs_f32())
                                            .clamp(0.0, 1.0)
                                        })
                                        .unwrap_or(0.0);
                                    if charge_progress.is_some() || landed_t > 0.0 {
                                        ctx.request_repaint();
                                    }

                                    ui.push_id(&item.key, |ui| {
                                        let (rect, response) = unified_launcher_tile(
                                            ui,
                                            &item.label,
                                            &item.tooltip,
                                            item.texture.as_ref(),
                                            item.is_clipboard,
                                            item.is_plugin,
                                            tile_width,
                                            metrics,
                                            is_placeholder,
                                            is_dragging,
                                            charge_progress,
                                            landed_t,
                                            &palette,
                                        );
                                        rendered_tile_rects.push((item.key.clone(), rect));

                                        if !is_dragging
                                            && self.tile_drag.pressing.is_none()
                                            && pointer_pressed
                                            && response.is_pointer_button_down_on()
                                        {
                                            if let Some(pos) = pointer_pos {
                                                new_press_hold = Some(TilePressHold {
                                                    key: item.key.clone(),
                                                    started_at: now,
                                                    press_pos: pos,
                                                    tile_rect: rect,
                                                });
                                                ctx.request_repaint();
                                            }
                                        }

                                        if response.clicked() && !click_suppressed {
                                            action = match &item.tile {
                                                LauncherTile::Clipboard => {
                                                    IdleGridAction::OpenClipboard
                                                }
                                                LauncherTile::Plugin(id) => {
                                                    IdleGridAction::ActivatePlugin(id.clone())
                                                }
                                                LauncherTile::App(app_idx) => {
                                                    IdleGridAction::LaunchApp(*app_idx)
                                                }
                                            };
                                        }

                                        if !is_dragging {
                                            let key_for_menu = item.key.clone();
                                            let tile_for_menu = item.tile.clone();
                                            let has_settings = item.has_plugin_settings;
                                            let custom_idx = item.custom_index;
                                            response.context_menu(|ui| {
                                                ui.set_min_width(136.0);
                                                match &tile_for_menu {
                                                    LauncherTile::Clipboard => {
                                                        if ui.button("打开剪贴板").clicked() {
                                                            action = IdleGridAction::OpenClipboard;
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("插件配置").clicked() {
                                                            action =
                                                                IdleGridAction::OpenClipboardConfig;
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("从主页取消固定").clicked() {
                                                            action = IdleGridAction::UnpinClipboard;
                                                            ui.close_menu();
                                                        }
                                                    }
                                                    LauncherTile::Plugin(plugin_id) => {
                                                        if ui.button("打开插件").clicked() {
                                                            action = IdleGridAction::ActivatePlugin(
                                                                plugin_id.clone(),
                                                            );
                                                            ui.close_menu();
                                                        }
                                                        if has_settings
                                                            && ui.button("插件配置").clicked()
                                                        {
                                                            action =
                                                                IdleGridAction::OpenPluginSettings(
                                                                    plugin_id.clone(),
                                                                );
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("从主页取消固定").clicked() {
                                                            action = IdleGridAction::UnpinPlugin(
                                                                plugin_id.clone(),
                                                            );
                                                            ui.close_menu();
                                                        }
                                                    }
                                                    LauncherTile::App(app_idx) => {
                                                        if ui.button("启动").clicked() {
                                                            action =
                                                                IdleGridAction::LaunchApp(*app_idx);
                                                            ui.close_menu();
                                                        }
                                                        if let Some(cidx) = custom_idx {
                                                            if ui.button("编辑").clicked() {
                                                                action =
                                                                    IdleGridAction::EditApp(*app_idx);
                                                                ui.close_menu();
                                                            }
                                                            if ui.button("删除").clicked() {
                                                                action =
                                                                    IdleGridAction::DeleteApp(cidx);
                                                                ui.close_menu();
                                                            }
                                                        }
                                                    }
                                                }
                                                ui.separator();
                                                if ui.button("前移一位").clicked() {
                                                    action = IdleGridAction::MoveTile(
                                                        key_for_menu.clone(),
                                                        -1,
                                                    );
                                                    ui.close_menu();
                                                }
                                                if ui.button("后移一位").clicked() {
                                                    action =
                                                        IdleGridAction::MoveTile(key_for_menu, 1);
                                                    ui.close_menu();
                                                }
                                            });
                                        }
                                    });

                                    if (idx + 1) % metrics.columns == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });
            });

        if let Some(hold) = new_press_hold {
            self.tile_drag.pressing = Some(hold);
        }

        // 处理拖动排序时的实时命中重排、无框悬浮幽灵磁贴与松手落位保存
        if let Some(active) = self.tile_drag.dragging.clone() {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            ctx.request_repaint();

            if let Some(pos) = pointer_pos {
                if let Some((target_key, _)) = rendered_tile_rects
                    .iter()
                    .find(|(k, r)| k != &active.key && r.shrink(2.0).contains(pos))
                {
                    reorder_tile_order(&mut self.settings.launcher.tile_order, &active.key, target_key);
                }

                let ghost_texture = self
                    .icon_cache
                    .texture_for(ctx, active.icon.as_deref())
                    .cloned();
                let ghost_rect = egui::Rect::from_min_size(
                    pos - active.pointer_offset,
                    active.tile_size,
                );
                paint_drag_ghost_tile(
                    ctx,
                    ghost_rect,
                    &active.label,
                    ghost_texture.as_ref(),
                    active.is_clipboard,
                    active.is_plugin,
                    &palette,
                );
            }

            if !pointer_down {
                if let Some(finished) = self.tile_drag.dragging.take() {
                    if self.settings.launcher.tile_order != finished.snapshot_order {
                        self.save_settings_to(&default_settings_path());
                        self.status = format!("已保存磁贴排序：「{}」", finished.label);
                    } else {
                        self.status = "就绪".to_string();
                    }
                    self.tile_drag.just_landed = Some((finished.key, Instant::now()));
                    self.tile_drag.suppress_click_until =
                        Some(Instant::now() + DRAG_CLICK_SUPPRESS_DURATION);
                }
            }
        }

        match action {
            IdleGridAction::None => {}
            IdleGridAction::OpenClipboard => self.open_clipboard(ctx),
            IdleGridAction::OpenClipboardConfig => self.open_clipboard_plugin_config(),
            IdleGridAction::UnpinClipboard => {
                self.handle_plugin_manager_action(
                    PluginManagerAction::ToggleClipboardPinned(false),
                    ctx,
                );
            }
            IdleGridAction::ActivatePlugin(plugin_id) => self.activate_plugin(&plugin_id, ctx),
            IdleGridAction::OpenPluginSettings(plugin_id) => {
                self.open_plugin_settings(&plugin_id, AppView::Launcher);
            }
            IdleGridAction::UnpinPlugin(plugin_id) => self.set_plugin_pinned(&plugin_id, false),
            IdleGridAction::LaunchApp(index) => {
                if let Some(app) = self.apps.get(index).cloned() {
                    match launch_app_entry(&app) {
                        Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                        Err(err) => self.status = format!("启动失败：{err}"),
                    }
                }
            }
            IdleGridAction::EditApp(index) => {
                if let Some(app) = self.apps.get(index).cloned() {
                    self.open_app_editor(&app);
                }
            }
            IdleGridAction::DeleteApp(custom_index) => {
                if self.delete_custom_app(custom_index) {
                    self.save_settings_to(&default_settings_path());
                }
            }
            IdleGridAction::MoveTile(key, direction) => {
                self.move_tile_in_order(&key, direction);
            }
            IdleGridAction::OpenNewEditor => self.open_new_app_editor(),
        }
    }

    fn render_search_index_status(&mut self, ui: &mut egui::Ui) {
        let palette = self.palette;
        match index_state() {
            SearchIndexState::Idle | SearchIndexState::Ready { .. } => {}
            SearchIndexState::Building { .. } => {
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(14.0, 4.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("正在建立搜索索引…")
                                .size(11.5)
                                .color(palette.text_secondary),
                        );
                    });
            }
            SearchIndexState::Error { msg } => {
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(14.0, 4.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!("搜索索引错误：{msg}"))
                                    .size(11.5)
                                    .color(palette.danger),
                            );
                            if styled_button(
                                ui,
                                "index-retry-btn",
                                [48.0, 22.0],
                                "重试",
                                false,
                                &palette,
                            )
                            .clicked()
                            {
                                match request_index_rebuild() {
                                    Ok(()) => self.status = "已开始重建搜索索引".to_string(),
                                    Err(err) => self.status = format!("重建索引失败：{err}"),
                                }
                            }
                        });
                    });
            }
        }
    }

    fn render_search_results(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        enum SearchResultAction {
            None,
            OpenItem(usize),
            EditApp(usize),
            OpenFolder(String),
            CopyPath(String),
            RunPluginAction(String, PluginAction),
            OpenPluginPage(String),
            OpenPluginSettings(String),
            OpenFullClipboard,
            OpenClipboardConfig,
            CopyClipboardRaw(String),
            DeleteClipboardRaw(String),
        }

        let mut action = SearchResultAction::None;
        let palette = self.palette;
        let total_items = self.search_item_count();
        let selected_result = self.selected_result;
        let scroll_selected = self.scroll_selected_into_view;
        let pending_search = self.pending_search_id.is_some();
        let pending_plugin = self.pending_plugin_query_id.is_some();
        let pending_clipboard = self.pending_clipboard_list;
        let waiting_for_search = self.last_searched_query != self.query.trim();
        let waiting_for_plugin = self.last_plugin_searched_query != self.query;
        let query_str = self.query.clone();
        let home_dir = self.home_dir.clone();

        if self.clipboard_search_active {
            let filter_arg = self.clipboard_search_arg.clone();
            let indices = filtered_clipboard_indices(&self.clipboard_items, &filter_arg);
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    let max_height = ui.available_height().max(SEARCH_RESULT_MAX_HEIGHT);
                    egui::ScrollArea::vertical()
                        .max_height(max_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                section_label(ui, "内置插件 · 剪贴板 (cb)", &palette);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if styled_button(
                                            ui,
                                            "search-open-full-clipboard",
                                            [76.0, 22.0],
                                            "打开完整页",
                                            false,
                                            &palette,
                                        )
                                        .clicked()
                                        {
                                            action = SearchResultAction::OpenFullClipboard;
                                        }
                                    },
                                );
                            });

                            if indices.is_empty() {
                                let msg = if pending_clipboard {
                                    "正在读取剪贴板历史…"
                                } else if self.clipboard_items.is_empty() {
                                    "暂无剪贴板历史"
                                } else {
                                    "没有匹配的剪贴板条目"
                                };
                                empty_state(ui, msg, &palette);
                                return;
                            }

                            for (display_idx, item_idx) in indices.into_iter().enumerate() {
                                let item = &self.clipboard_items[item_idx];
                                let selected = selected_result == Some(display_idx);
                                let number = usize::from(display_idx < 9) * (display_idx + 1);
                                ui.push_id(format!("cb-search-{item_idx}"), |ui| {
                                    let (response, row_click) = clipboard_text_row(
                                        ui, item, number, selected, &palette,
                                    );
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    match row_click {
                                        ClipboardRowClick::PasteAndClose => {
                                            action = SearchResultAction::OpenItem(display_idx);
                                        }
                                        ClipboardRowClick::CopyOnly => {
                                            action = SearchResultAction::CopyClipboardRaw(
                                                item.raw_line.clone(),
                                            );
                                        }
                                        ClipboardRowClick::Delete => {
                                            action = SearchResultAction::DeleteClipboardRaw(
                                                item.raw_line.clone(),
                                            );
                                        }
                                        ClipboardRowClick::None => {}
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        });
                });

            self.scroll_selected_into_view = false;
            match action {
                SearchResultAction::None => {}
                SearchResultAction::OpenItem(index) => self.open_search_item(ctx, index),
                SearchResultAction::OpenFullClipboard => {
                    self.clear_search();
                    self.open_clipboard(ctx);
                }
                SearchResultAction::CopyClipboardRaw(raw_line) => {
                    match restore_item(&raw_line, false) {
                        Ok(()) => self.status = "已复制到剪贴板".to_string(),
                        Err(err) => self.status = format!("剪贴板恢复失败：{err}"),
                    }
                }
                SearchResultAction::DeleteClipboardRaw(raw_line) => {
                    match delete_history_item(&raw_line) {
                        Ok(()) => {
                            self.status = "已删除剪贴板条目".to_string();
                            self.clipboard_items.clear();
                            self.start_clipboard_history_fetch(ctx);
                        }
                        Err(err) => self.status = format!("删除失败：{err}"),
                    }
                }
                _ => {}
            }
            return;
        }

        if let Some(active) = &self.active_plugin_query {
            let plugin_id = active.plugin_id.clone();
            let plugin_name = active.plugin_name.clone();
            let keyword = active.keyword.clone();
            let argument = active.argument.clone();
            let plugin_meta = self.plugin_registry.find_by_id(&plugin_id).cloned();

            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                .show(ui, |ui| {
                    let max_height = ui.available_height().max(SEARCH_RESULT_MAX_HEIGHT);
                    egui::ScrollArea::vertical()
                        .max_height(max_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                section_label(
                                    ui,
                                    &format!("插件 · {plugin_name} ({keyword})"),
                                    &palette,
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if plugin_meta
                                            .as_ref()
                                            .is_some_and(|p| p.manifest.capabilities.page)
                                            && styled_button(
                                                ui,
                                                "search-open-plugin-page",
                                                [76.0, 22.0],
                                                "打开交互页",
                                                false,
                                                &palette,
                                            )
                                            .clicked()
                                        {
                                            action =
                                                SearchResultAction::OpenPluginPage(plugin_id.clone());
                                        }
                                    },
                                );
                            });

                            if self.plugin_results.is_empty() {
                                let msg = if pending_plugin {
                                    "插件查询中…"
                                } else if waiting_for_plugin {
                                    "输入后自动调用插件"
                                } else {
                                    "插件未返回结果"
                                };
                                empty_state(ui, msg, &palette);
                                return;
                            }

                            for (index, item) in self.plugin_results.iter().enumerate() {
                                let selected = selected_result == Some(index);
                                ui.push_id(format!("plugin-res-{index}-{}", item.id), |ui| {
                                    let response =
                                        plugin_result_row(ui, item, &argument, selected, &palette);
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if response.clicked() {
                                        action = SearchResultAction::OpenItem(index);
                                    }
                                    if !item.secondary_actions.is_empty()
                                        || plugin_meta
                                            .as_ref()
                                            .is_some_and(|p| !p.manifest.settings.is_empty())
                                    {
                                        response.context_menu(|ui| {
                                            for sec in &item.secondary_actions {
                                                if ui.button(&sec.label).clicked() {
                                                    action = SearchResultAction::RunPluginAction(
                                                        plugin_id.clone(),
                                                        sec.action.clone(),
                                                    );
                                                    ui.close_menu();
                                                }
                                            }
                                            if plugin_meta
                                                .as_ref()
                                                .is_some_and(|p| !p.manifest.settings.is_empty())
                                            {
                                                if !item.secondary_actions.is_empty() {
                                                    ui.separator();
                                                }
                                                if ui.button("插件配置").clicked() {
                                                    action =
                                                        SearchResultAction::OpenPluginSettings(
                                                            plugin_id.clone(),
                                                        );
                                                    ui.close_menu();
                                                }
                                            }
                                        });
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        });
                });

            self.scroll_selected_into_view = false;
            match action {
                SearchResultAction::None => {}
                SearchResultAction::OpenItem(index) => self.open_search_item(ctx, index),
                SearchResultAction::RunPluginAction(id, act) => {
                    self.execute_plugin_action(&id, act, ctx);
                }
                SearchResultAction::OpenPluginPage(id) => self.open_plugin_page(&id, None, ctx),
                SearchResultAction::OpenPluginSettings(id) => {
                    self.open_plugin_settings(&id, AppView::Launcher);
                }
                _ => {}
            }
            return;
        }

        let raw_apps = self.app_matches.len();
        let raw_plugins = usize::from(self.clipboard_plugin_matched) + self.plugin_matches.len();
        let raw_files = self.results.len();
        let raw_all = raw_apps + raw_plugins + raw_files;
        let mut next_scope = self.search_scope;

        egui::Frame::none()
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                // 无框胶囊范围筛选条
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (scope, id_salt, label, count) in [
                        (SearchScope::All, "scope-all", "全部", raw_all),
                        (SearchScope::Apps, "scope-apps", "应用", raw_apps),
                        (SearchScope::Plugins, "scope-plugins", "插件", raw_plugins),
                        (SearchScope::Files, "scope-files", "文件", raw_files),
                    ] {
                        if filter_pill(
                            ui,
                            id_salt,
                            label,
                            Some(count),
                            self.search_scope == scope,
                            &palette,
                        )
                        .clicked()
                        {
                            next_scope = scope;
                        }
                    }
                });
                ui.add_space(8.0);

                let max_height = ui.available_height().max(SEARCH_RESULT_MAX_HEIGHT);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if total_items == 0 {
                            let message = if pending_search {
                                "搜索中…"
                            } else if waiting_for_search {
                                "输入后自动搜索"
                            } else {
                                "该分类下没有匹配结果"
                            };
                            empty_state(ui, message, &palette);
                            return;
                        }

                        let show_apps =
                            matches!(self.search_scope, SearchScope::All | SearchScope::Apps);
                        let show_plugins =
                            matches!(self.search_scope, SearchScope::All | SearchScope::Plugins);
                        let show_files =
                            matches!(self.search_scope, SearchScope::All | SearchScope::Files);

                        let mut combined_index = 0usize;
                        let mut rendered_any_group = false;
                        let app_matches = &self.app_matches;
                        let plugin_matches = &self.plugin_matches;
                        let clipboard_matched = self.clipboard_plugin_matched;
                        let results = &self.results;
                        let icon_cache = &mut self.icon_cache;

                        if show_apps && !app_matches.is_empty() {
                            rendered_any_group = true;
                            section_label(ui, "应用", &palette);
                            for (index, app) in app_matches.iter().enumerate() {
                                let texture =
                                    icon_cache.texture_for(ui.ctx(), app.icon.as_deref()).cloned();
                                let selected = selected_result == Some(combined_index);
                                ui.push_id(format!("app-match-{index}"), |ui| {
                                    let response = app_result_row(
                                        ui,
                                        app,
                                        texture.as_ref(),
                                        &query_str,
                                        selected,
                                        &palette,
                                    );
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if response.clicked() {
                                        action = SearchResultAction::OpenItem(combined_index);
                                    }
                                    if app.custom_index.is_some() {
                                        response.context_menu(|ui| {
                                            if ui.button("编辑").clicked() {
                                                action = SearchResultAction::EditApp(index);
                                                ui.close_menu();
                                            }
                                        });
                                    }
                                });
                                combined_index += 1;
                                ui.add_space(4.0);
                            }
                        }

                        if show_plugins && (clipboard_matched || !plugin_matches.is_empty()) {
                            if rendered_any_group {
                                ui.add_space(4.0);
                            }
                            rendered_any_group = true;
                            section_label(ui, "插件", &palette);
                            if clipboard_matched {
                                let selected = selected_result == Some(combined_index);
                                ui.push_id("plugin-match-builtin-clipboard", |ui| {
                                    let response = builtin_clipboard_match_row(
                                        ui, &query_str, selected, &palette,
                                    );
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if response.clicked() {
                                        action = SearchResultAction::OpenItem(combined_index);
                                    }
                                    response.context_menu(|ui| {
                                        if ui.button("打开剪贴板").clicked() {
                                            action = SearchResultAction::OpenFullClipboard;
                                            ui.close_menu();
                                        }
                                        if ui.button("插件配置").clicked() {
                                            action = SearchResultAction::OpenClipboardConfig;
                                            ui.close_menu();
                                        }
                                    });
                                });
                                combined_index += 1;
                                ui.add_space(4.0);
                            }
                            for (index, plugin) in plugin_matches.iter().enumerate() {
                                let texture = icon_cache
                                    .texture_for(ui.ctx(), plugin.resolved_icon.as_deref())
                                    .cloned();
                                let selected = selected_result == Some(combined_index);
                                let plugin_id = plugin.id().to_string();
                                ui.push_id(format!("plugin-match-{index}-{plugin_id}"), |ui| {
                                    let response = plugin_match_row(
                                        ui,
                                        plugin,
                                        texture.as_ref(),
                                        &query_str,
                                        selected,
                                        &palette,
                                    );
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if response.clicked() {
                                        action = SearchResultAction::OpenItem(combined_index);
                                    }
                                    if !plugin.manifest.settings.is_empty() {
                                        response.context_menu(|ui| {
                                            if ui.button("插件配置").clicked() {
                                                action = SearchResultAction::OpenPluginSettings(
                                                    plugin_id.clone(),
                                                );
                                                ui.close_menu();
                                            }
                                        });
                                    }
                                });
                                combined_index += 1;
                                ui.add_space(4.0);
                            }
                        }

                        if show_files && !results.is_empty() {
                            if rendered_any_group {
                                ui.add_space(4.0);
                            }
                            section_label(ui, "文件", &palette);
                            for (index, result) in results.iter().enumerate() {
                                let selected = selected_result == Some(combined_index);
                                ui.push_id(file_result_id(index, &result.path), |ui| {
                                    let (response, row_click) = result_row(
                                        ui,
                                        &result.path,
                                        &query_str,
                                        home_dir.as_deref(),
                                        selected,
                                        &palette,
                                    );
                                    if selected && scroll_selected {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    match row_click {
                                        ResultRowClick::Open => {
                                            action = SearchResultAction::OpenItem(combined_index);
                                        }
                                        ResultRowClick::OpenFolder => {
                                            action = SearchResultAction::OpenFolder(
                                                result.path.clone(),
                                            );
                                        }
                                        ResultRowClick::CopyPath => {
                                            action =
                                                SearchResultAction::CopyPath(result.path.clone());
                                        }
                                        ResultRowClick::None => {}
                                    }
                                    let path = &result.path;
                                    response.context_menu(|ui| {
                                        if ui.button("打开").clicked() {
                                            action = SearchResultAction::OpenItem(combined_index);
                                            ui.close_menu();
                                        }
                                        if ui.button("打开所在文件夹").clicked() {
                                            action =
                                                SearchResultAction::OpenFolder(path.to_string());
                                            ui.close_menu();
                                        }
                                        if ui.button("复制路径").clicked() {
                                            action = SearchResultAction::CopyPath(path.to_string());
                                            ui.close_menu();
                                        }
                                    });
                                });
                                combined_index += 1;
                                ui.add_space(4.0);
                            }
                        }
                    });
            });

        if next_scope != self.search_scope {
            self.search_scope = next_scope;
            let count = self.search_item_count();
            self.selected_result = (count > 0).then_some(0);
        }

        self.scroll_selected_into_view = false;
        match action {
            SearchResultAction::None => {}
            SearchResultAction::OpenItem(index) => self.open_search_item(ctx, index),
            SearchResultAction::EditApp(index) => {
                if let Some(app) = self.app_matches.get(index).cloned() {
                    self.open_app_editor(&app);
                }
            }
            SearchResultAction::OpenFolder(path) => self.open_containing_folder(&path, ctx),
            SearchResultAction::CopyPath(path) => match copy_text(&path) {
                Ok(()) => self.status = "已复制路径".to_string(),
                Err(err) => self.status = format!("复制失败：{err}"),
            },
            SearchResultAction::RunPluginAction(id, act) => {
                self.execute_plugin_action(&id, act, ctx);
            }
            SearchResultAction::OpenPluginPage(id) => self.open_plugin_page(&id, None, ctx),
            SearchResultAction::OpenPluginSettings(id) => {
                self.open_plugin_settings(&id, AppView::Launcher);
            }
            SearchResultAction::OpenFullClipboard => {
                self.clear_search();
                self.open_clipboard(ctx);
            }
            SearchResultAction::OpenClipboardConfig => {
                self.clear_search();
                self.open_clipboard_plugin_config();
            }
            SearchResultAction::CopyClipboardRaw(_) | SearchResultAction::DeleteClipboardRaw(_) => {}
        }
    }

    fn render_clipboard_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = self.palette;
        let mut go_back = false;
        let mut open_config = false;
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if icon_action_button(
                ui,
                "clipboard-back-button",
                egui::vec2(34.0, 34.0),
                "返回启动器 (Esc)",
                false,
                &palette,
                |painter, rect, color| {
                    paint_back_icon(painter, rect.center(), rect.width() * 0.85, color)
                },
            )
            .clicked()
            {
                go_back = true;
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("剪贴板")
                    .strong()
                    .size(15.5)
                    .color(palette.text_primary),
            );
            egui::Frame::none()
                .fill(palette.accent_soft)
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("内置插件")
                            .size(10.0)
                            .color(palette.accent_text),
                    );
                });
            if !self.clipboard_items.is_empty() {
                ui.label(
                    egui::RichText::new(format!("{} 条", self.clipboard_items.len()))
                        .size(11.5)
                        .color(palette.text_muted),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if icon_action_button(
                    ui,
                    "clipboard-refresh-button",
                    egui::vec2(32.0, 32.0),
                    "刷新历史",
                    false,
                    &palette,
                    |painter, rect, color| {
                        paint_refresh_icon(painter, rect.center(), rect.width() * 0.52, color)
                    },
                )
                .clicked()
                {
                    refresh = true;
                }
                if icon_action_button(
                    ui,
                    "clipboard-plugin-settings-button",
                    egui::vec2(32.0, 32.0),
                    "剪贴板插件配置",
                    false,
                    &palette,
                    |painter, rect, color| {
                        paint_settings_icon(painter, rect.center(), rect.width() * 0.50, color)
                    },
                )
                .clicked()
                {
                    open_config = true;
                }
            });
        });
        if go_back {
            self.view = AppView::Launcher;
            self.focus_search_requested = true;
            self.status = "就绪".to_string();
            return;
        }
        if open_config {
            self.open_clipboard_plugin_config();
            return;
        }
        if refresh {
            self.open_clipboard(ctx);
        }

        ui.add_space(8.0);
        let filter_width = ui.available_width();
        let filter_response = compact_search_field(
            ui,
            "clipboard-filter-input",
            &mut self.clipboard_filter,
            filter_width,
            34.0,
            "输入关键字过滤剪贴板内容…",
            false,
            &palette,
        );
        self.clipboard_filter_focused = filter_response.has_focus();

        // 类型过滤胶囊（全部 / 文本 / 图片 / 链接）
        let all_count = filtered_clipboard_indices_by_type(
            &self.clipboard_items,
            &self.clipboard_filter,
            ClipboardTypeFilter::All,
        )
        .len();
        let text_count = filtered_clipboard_indices_by_type(
            &self.clipboard_items,
            &self.clipboard_filter,
            ClipboardTypeFilter::Text,
        )
        .len();
        let image_count = filtered_clipboard_indices_by_type(
            &self.clipboard_items,
            &self.clipboard_filter,
            ClipboardTypeFilter::Image,
        )
        .len();
        let link_count = filtered_clipboard_indices_by_type(
            &self.clipboard_items,
            &self.clipboard_filter,
            ClipboardTypeFilter::Link,
        )
        .len();

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (kind, id_salt, label, count) in [
                (ClipboardTypeFilter::All, "cb-type-all", "全部", all_count),
                (ClipboardTypeFilter::Text, "cb-type-text", "文本", text_count),
                (ClipboardTypeFilter::Image, "cb-type-img", "图片", image_count),
                (ClipboardTypeFilter::Link, "cb-type-link", "链接", link_count),
            ] {
                if filter_pill(
                    ui,
                    id_salt,
                    label,
                    Some(count),
                    self.clipboard_type_filter == kind,
                    &palette,
                )
                .clicked()
                {
                    self.clipboard_type_filter = kind;
                }
            }
        });

        enum ClipboardAction {
            None,
            PasteAndClose(usize),
            CopyOnly(String),
            Delete(String),
        }

        let mut action = ClipboardAction::None;
        let mut preview_requests = Vec::new();
        let mut cache_inserted = false;

        ui.add_space(8.0);
        let list_height = ui.available_height().max(160.0);
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.clipboard_items.is_empty() {
                    empty_state(
                        ui,
                        if self.pending_clipboard_list {
                            "正在读取剪贴板…"
                        } else {
                            "没有剪贴板历史"
                        },
                        &palette,
                    );
                    return;
                }
                let indices = filtered_clipboard_indices_by_type(
                    &self.clipboard_items,
                    &self.clipboard_filter,
                    self.clipboard_type_filter,
                );
                if indices.is_empty() {
                    empty_state(ui, "当前筛选条件下没有匹配项", &palette);
                    return;
                }

                let items = &self.clipboard_items;
                let texture_cache = &mut self.clipboard_texture_cache;
                for (display_index, item_index) in indices.into_iter().enumerate() {
                    let item = &items[item_index];
                    let texture = resolve_clipboard_texture(
                        ctx,
                        item,
                        texture_cache,
                        &mut preview_requests,
                        &mut cache_inserted,
                    );
                    let number = usize::from(display_index < 9) * (display_index + 1);
                    ui.push_id(format!("clipboard-{item_index}"), |ui| {
                        let (response, row_click) =
                            clipboard_row(ui, item, texture.as_ref(), number, &palette);
                        match row_click {
                            ClipboardRowClick::PasteAndClose => {
                                action = ClipboardAction::PasteAndClose(item_index);
                            }
                            ClipboardRowClick::CopyOnly => {
                                action = ClipboardAction::CopyOnly(item.raw_line.clone());
                            }
                            ClipboardRowClick::Delete => {
                                action = ClipboardAction::Delete(item.raw_line.clone());
                            }
                            ClipboardRowClick::None => {}
                        }
                        response.context_menu(|ui| {
                            if ui.button("粘贴并关闭").clicked() {
                                action = ClipboardAction::PasteAndClose(item_index);
                                ui.close_menu();
                            }
                            if ui.button("仅复制").clicked() {
                                action = ClipboardAction::CopyOnly(item.raw_line.clone());
                                ui.close_menu();
                            }
                            if ui.button("删除该条").clicked() {
                                action = ClipboardAction::Delete(item.raw_line.clone());
                                ui.close_menu();
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            });

        if cache_inserted {
            self.prune_clipboard_texture_cache();
        }
        for raw_line in preview_requests {
            self.request_clipboard_preview(&raw_line, ctx);
        }

        match action {
            ClipboardAction::None => {}
            ClipboardAction::PasteAndClose(item_index) => {
                if self.select_clipboard_item(item_index) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            ClipboardAction::CopyOnly(raw_line) => match restore_item(&raw_line, false) {
                Ok(()) => self.status = "已复制到剪贴板".to_string(),
                Err(err) => self.status = format!("剪贴板恢复失败：{err}"),
            },
            ClipboardAction::Delete(raw_line) => match delete_history_item(&raw_line) {
                Ok(()) => {
                    self.status = "已删除剪贴板条目".to_string();
                    self.open_clipboard(ctx);
                }
                Err(err) => {
                    self.status = format!("删除失败：{err}");
                }
            },
        }
    }

    fn render_settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = self.palette;

        // 顶部通栏无框标题栏（46px）
        let (header_rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
        let header_inner = egui::Rect::from_min_max(
            egui::pos2(header_rect.left() + 12.0, header_rect.top()),
            egui::pos2(header_rect.right() - 14.0, header_rect.bottom()),
        );
        let mut go_back = false;
        let mut save_clicked = false;
        {
            let mut header_ui = ui.child_ui(
                header_inner,
                egui::Layout::left_to_right(egui::Align::Center),
            );
            header_ui.spacing_mut().item_spacing.x = 8.0;
            if icon_action_button(
                &mut header_ui,
                "settings-back-button",
                egui::vec2(32.0, 32.0),
                "返回启动器 (Esc)",
                false,
                &palette,
                |painter, rect, color| {
                    paint_back_icon(painter, rect.center(), rect.width() * 0.85, color)
                },
            )
            .clicked()
            {
                go_back = true;
            }
            header_ui.label(
                egui::RichText::new("偏好设置")
                    .strong()
                    .size(15.0)
                    .color(palette.text_primary),
            );
            header_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.settings_tab != SettingsTab::Plugins {
                    if styled_button(
                        ui,
                        "settings-save-button",
                        [68.0, 30.0],
                        "保存",
                        true,
                        &palette,
                    )
                    .clicked()
                    {
                        save_clicked = true;
                    }
                } else {
                    ui.label(
                        egui::RichText::new("插件修改即时生效")
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                }
            });
        }
        ui.painter().line_segment(
            [
                egui::pos2(header_rect.left(), header_rect.bottom()),
                egui::pos2(header_rect.right(), header_rect.bottom()),
            ],
            egui::Stroke::new(1.0, palette.divider),
        );

        if go_back {
            self.close_settings();
            return;
        }
        if save_clicked {
            self.save_settings_to(&default_settings_path());
        }

        // 左右分栏主体：左 146px 侧边导航 + 右侧独立滚动内容区
        let body_rect = ui.available_rect_before_wrap();
        let sidebar_w = 146.0_f32.min(body_rect.width() * 0.34);
        let sidebar_rect = egui::Rect::from_min_max(
            body_rect.min,
            egui::pos2(body_rect.left() + sidebar_w, body_rect.bottom()),
        );
        let content_rect = egui::Rect::from_min_max(
            egui::pos2(sidebar_rect.right() + 1.0, body_rect.top()),
            body_rect.max,
        );

        ui.painter()
            .rect_filled(sidebar_rect, egui::Rounding::ZERO, palette.status_bar_bg);
        ui.painter().line_segment(
            [
                egui::pos2(sidebar_rect.right(), sidebar_rect.top()),
                egui::pos2(sidebar_rect.right(), sidebar_rect.bottom()),
            ],
            egui::Stroke::new(1.0, palette.divider),
        );

        let total_plugin_count = self.plugin_registry.plugins.len() + 1;
        let prev_tab = self.settings_tab;
        ui.allocate_ui_at_rect(sidebar_rect.shrink2(egui::vec2(8.0, 10.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if settings_nav_item(
                ui,
                "nav-appearance",
                "外观主题",
                None,
                self.settings_tab == SettingsTab::Appearance,
                &palette,
                |painter, rect, color| paint_spark_icon(painter, rect.center(), 7.0, color),
            )
            .clicked()
            {
                self.settings_tab = SettingsTab::Appearance;
            }
            if settings_nav_item(
                ui,
                "nav-window",
                "窗口与布局",
                None,
                self.settings_tab == SettingsTab::Window,
                &palette,
                paint_window_icon,
            )
            .clicked()
            {
                self.settings_tab = SettingsTab::Window;
            }
            if settings_nav_item(
                ui,
                "nav-search",
                "搜索与过滤",
                None,
                self.settings_tab == SettingsTab::Search,
                &palette,
                |painter, rect, color| paint_search_icon(painter, rect.center(), 5.2, color),
            )
            .clicked()
            {
                self.settings_tab = SettingsTab::Search;
            }
            if settings_nav_item(
                ui,
                "nav-plugins",
                "插件中心",
                Some(total_plugin_count),
                self.settings_tab == SettingsTab::Plugins,
                &palette,
                paint_plugin_icon,
            )
            .clicked()
            {
                self.settings_tab = SettingsTab::Plugins;
            }
            if settings_nav_item(
                ui,
                "nav-system",
                "热键与系统",
                None,
                self.settings_tab == SettingsTab::System,
                &palette,
                paint_keyboard_icon,
            )
            .clicked()
            {
                self.settings_tab = SettingsTab::System;
            }
        });
        if self.settings_tab == SettingsTab::Plugins && prev_tab != SettingsTab::Plugins {
            self.reload_plugins();
        }

        let mut plugin_action = PluginManagerAction::None;
        let mut reset_tile_order = false;
        let mut toggle_autostart: Option<bool> = None;

        ui.allocate_ui_at_rect(content_rect, |ui| {
            egui::Frame::none()
                .inner_margin(egui::Margin::symmetric(14.0, 12.0))
                .show(ui, |ui| {
                    let scroll_h = ui.available_height().max(160.0);
                    egui::ScrollArea::vertical()
                        .id_source("settings-content-scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| match self.settings_tab {
                            SettingsTab::Appearance => {
                                settings_group(ui, "主题风格", &palette, |ui| {
                                    egui::Frame::none()
                                        .inner_margin(egui::Margin {
                                            left: 12.0,
                                            right: 12.0,
                                            top: 2.0,
                                            bottom: 12.0,
                                        })
                                        .show(ui, |ui| {
                                            let cols = 3usize;
                                            let gap = 8.0;
                                            let card_w = ((ui.available_width()
                                                - gap * (cols as f32 - 1.0))
                                                / cols as f32)
                                                .max(100.0);
                                            egui::Grid::new("theme-preview-grid")
                                                .num_columns(cols)
                                                .spacing([gap, gap])
                                                .show(ui, |ui| {
                                                    for (idx, preset) in
                                                        ALL_THEME_PRESETS.iter().copied().enumerate()
                                                    {
                                                        let selected =
                                                            self.settings.appearance.theme
                                                                == preset;
                                                        if theme_preview_card(
                                                            ui, preset, selected, card_w, &palette,
                                                        )
                                                        .clicked()
                                                        {
                                                            self.settings.appearance.theme = preset;
                                                        }
                                                        if (idx + 1) % cols == 0 {
                                                            ui.end_row();
                                                        }
                                                    }
                                                });
                                        });
                                });

                                ui.add_space(10.0);
                                settings_group(ui, "色彩与材质", &palette, |ui| {
                                    setting_row(ui, "强调色", &palette, |ui| {
                                        accent_swatch_picker(
                                            ui,
                                            &mut self.settings.appearance.accent,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "不透明度", &palette, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}%",
                                                    self.settings.appearance.opacity
                                                ))
                                                .size(11.5)
                                                .color(palette.text_secondary),
                                            );
                                            let mut opacity = self.settings.appearance.opacity;
                                            if ui
                                                .add(
                                                    egui::Slider::new(&mut opacity, 60..=100)
                                                        .show_value(false)
                                                        .trailing_fill(true),
                                                )
                                                .changed()
                                            {
                                                self.settings.appearance.opacity = opacity;
                                            }
                                        });
                                    });
                                    setting_row(ui, "窗口圆角", &palette, |ui| {
                                        let mut radius =
                                            usize::from(self.settings.appearance.corner_radius);
                                        if stepper_control(
                                            ui,
                                            "corner-radius",
                                            &mut radius,
                                            6,
                                            20,
                                            2,
                                            &palette,
                                        ) {
                                            self.settings.appearance.corner_radius = radius as u8;
                                        }
                                    });
                                });
                            }
                            SettingsTab::Window => {
                                settings_group(ui, "窗口弹出", &palette, |ui| {
                                    setting_row(ui, "弹出位置", &palette, |ui| {
                                        segmented_control(
                                            ui,
                                            "placement-seg",
                                            &mut self.settings.window.placement,
                                            &[
                                                (
                                                    WindowPlacement::Auto,
                                                    placement_label(WindowPlacement::Auto),
                                                ),
                                                (
                                                    WindowPlacement::Center,
                                                    placement_label(WindowPlacement::Center),
                                                ),
                                                (
                                                    WindowPlacement::Mouse,
                                                    placement_label(WindowPlacement::Mouse),
                                                ),
                                            ],
                                            210.0,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "窗口集成", &palette, |ui| {
                                        compositor_combo(
                                            ui,
                                            &mut self.settings.window.compositor_integration,
                                        );
                                    });
                                });

                                ui.add_space(10.0);
                                settings_group(ui, "主页磁贴网格", &palette, |ui| {
                                    setting_row(ui, "每行列数", &palette, |ui| {
                                        stepper_control(
                                            ui,
                                            "launcher-columns",
                                            &mut self.settings.launcher.columns,
                                            MIN_LAUNCHER_COLUMNS,
                                            MAX_LAUNCHER_COLUMNS,
                                            1,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "可见行数", &palette, |ui| {
                                        stepper_control(
                                            ui,
                                            "launcher-rows",
                                            &mut self.settings.launcher.rows,
                                            MIN_LAUNCHER_ROWS,
                                            MAX_LAUNCHER_ROWS,
                                            1,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "磁贴排序", &palette, |ui| {
                                        ui.horizontal(|ui| {
                                            if !self.settings.launcher.tile_order.is_empty()
                                                && styled_button(
                                                    ui,
                                                    "reset-tile-order",
                                                    [78.0, 24.0],
                                                    "恢复默认",
                                                    false,
                                                    &palette,
                                                )
                                                .clicked()
                                            {
                                                reset_tile_order = true;
                                            }
                                            ui.label(
                                                egui::RichText::new("主页长按任意磁贴拖动")
                                                    .size(11.0)
                                                    .color(palette.text_muted),
                                            );
                                        });
                                    });
                                });
                            }
                            SettingsTab::Search => {
                                settings_group(ui, "搜索引擎", &palette, |ui| {
                                    setting_row(ui, "最大结果", &palette, |ui| {
                                        stepper_control(
                                            ui,
                                            "search-max-results",
                                            &mut self.settings.search.max_results,
                                            5,
                                            200,
                                            5,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "搜索工具", &palette, |ui| {
                                        provider_combo(
                                            ui,
                                            &mut self.settings.search.provider_preference,
                                        );
                                    });
                                    setting_row(ui, "搜索根目录", &palette, |ui| {
                                        ui.add_sized(
                                            [ui.available_width(), 30.0],
                                            input_text_edit(&mut self.settings_roots),
                                        );
                                    });
                                });

                                ui.add_space(10.0);
                                settings_group(ui, "过滤规则", &palette, |ui| {
                                    setting_row(ui, "搜索类型", &palette, |ui| {
                                        segmented_control(
                                            ui,
                                            "search-kind-seg",
                                            &mut self.settings.search.kind,
                                            &[
                                                (
                                                    SearchKind::All,
                                                    search_kind_label(SearchKind::All),
                                                ),
                                                (
                                                    SearchKind::Files,
                                                    search_kind_label(SearchKind::Files),
                                                ),
                                                (
                                                    SearchKind::Folders,
                                                    search_kind_label(SearchKind::Folders),
                                                ),
                                            ],
                                            210.0,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "包含隐藏项", &palette, |ui| {
                                        toggle_switch(
                                            ui,
                                            &mut self.settings.search.include_hidden,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "只匹配文件名", &palette, |ui| {
                                        toggle_switch(
                                            ui,
                                            &mut self.settings.search.match_file_name_only,
                                            &palette,
                                        );
                                    });
                                    setting_row(ui, "排除目录", &palette, |ui| {
                                        ui.add_sized(
                                            [ui.available_width(), 30.0],
                                            input_text_edit(&mut self.search_exclude_dirs),
                                        );
                                    });
                                    setting_row(ui, "包含扩展名", &palette, |ui| {
                                        ui.add_sized(
                                            [ui.available_width(), 30.0],
                                            input_text_edit(&mut self.search_include_extensions),
                                        );
                                    });
                                    setting_row(ui, "排除扩展名", &palette, |ui| {
                                        ui.add_sized(
                                            [ui.available_width(), 30.0],
                                            input_text_edit(&mut self.search_exclude_extensions),
                                        );
                                    });
                                });
                            }
                            SettingsTab::Plugins => {
                                plugin_action = render_plugins_tab(
                                    ui,
                                    &self.plugin_registry.plugins,
                                    &self.plugin_registry.load_errors,
                                    &self.settings.plugins,
                                    &self.settings.clipboard,
                                    &mut self.plugin_manager_ui,
                                    &palette,
                                );
                            }
                            SettingsTab::System => {
                                let hk_tip = hotkey_summary(
                                    &self.settings.hotkey.trigger_key,
                                    &self.settings.hotkey.fallback_keys,
                                );
                                settings_group(ui, "启动与全局热键", &palette, |ui| {
                                    setting_row(ui, "开机自启", &palette, |ui| {
                                        let mut enabled = self.settings.autostart.enabled;
                                        if toggle_switch(ui, &mut enabled, &palette).changed() {
                                            toggle_autostart = Some(enabled);
                                        }
                                    });
                                    setting_row(ui, "主触发热键", &palette, |ui| {
                                        ui.horizontal(|ui| {
                                            keycap_badge(
                                                ui,
                                                &self.settings.hotkey.trigger_key,
                                                true,
                                                &palette,
                                            );
                                        })
                                        .response
                                        .on_hover_text(&hk_tip);
                                    });
                                    setting_row(ui, "备用热键", &palette, |ui| {
                                        if self.settings.hotkey.fallback_keys.is_empty() {
                                            ui.label(
                                                egui::RichText::new("未配置")
                                                    .size(11.5)
                                                    .color(palette.text_muted),
                                            );
                                        } else {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                for key in
                                                    self.settings.hotkey.fallback_keys.iter().rev()
                                                {
                                                    keycap_badge(ui, key, false, &palette);
                                                }
                                            });
                                        }
                                    });
                                    setting_row(ui, "配置文件", &palette, |ui| {
                                        let path_text =
                                            default_settings_path().display().to_string();
                                        let font = egui::FontId::proportional(11.0);
                                        let elided = elide_text_to_width(
                                            ui,
                                            &path_text,
                                            &font,
                                            210.0,
                                        );
                                        ui.label(
                                            egui::RichText::new(elided)
                                                .size(11.0)
                                                .color(palette.text_muted),
                                        )
                                        .on_hover_text(path_text);
                                    });
                                });
                            }
                        });
                });
        });

        if reset_tile_order {
            self.settings.launcher.tile_order.clear();
            self.save_settings_to(&default_settings_path());
            self.status = "已恢复默认磁贴排序".to_string();
        }
        if let Some(enabled) = toggle_autostart {
            self.set_autostart_enabled(enabled);
        }
        if plugin_action != PluginManagerAction::None {
            self.handle_plugin_manager_action(plugin_action, ctx);
        }
    }

    fn render_plugin_wizard_view(&mut self, ui: &mut egui::Ui) {
        let palette = self.palette;
        let Some(wizard) = self.plugin_wizard.as_mut() else {
            self.open_plugins_manager();
            return;
        };
        let action = render_plugin_wizard_page(ui, wizard, &palette);
        match action {
            PluginWizardAction::None => {}
            PluginWizardAction::Cancel => {
                self.plugin_wizard = None;
                self.open_plugins_manager();
            }
            PluginWizardAction::Create => {
                let Some(wizard) = self.plugin_wizard.clone() else {
                    return;
                };
                let spec = wizard.to_spec();
                let target_root = primary_plugins_dir(&self.settings.plugins);
                match create_script_plugin(&target_root, &spec) {
                    Ok(created) => {
                        let created_id = created.id().to_string();
                        let created_name = created.name().to_string();
                        if wizard.pin_after_create
                            && !self.settings.plugins.pinned.contains(&created_id)
                        {
                            self.settings.plugins.pinned.push(created_id);
                            self.save_settings_to(&default_settings_path());
                        }
                        self.plugin_wizard = None;
                        self.open_plugins_manager();
                        self.status = format!("已创建插件：{created_name}");
                    }
                    Err(err) => {
                        self.status = format!("创建插件失败：{err}");
                    }
                }
            }
        }
    }

    fn render_plugin_settings_view(&mut self, ui: &mut egui::Ui) {
        let palette = self.palette;
        let Some(editor) = self.plugin_settings_editor.as_mut() else {
            self.open_plugins_manager();
            return;
        };
        let action = render_plugin_settings_page(ui, editor, &palette);
        match action {
            PluginSettingsAction::None => {}
            PluginSettingsAction::Back => {
                self.plugin_settings_editor = None;
                if self.plugin_settings_return_view == AppView::PluginPage
                    && self.plugin_page.is_some()
                {
                    self.view = AppView::PluginPage;
                    self.status = "就绪".to_string();
                } else {
                    self.open_plugins_manager();
                }
            }
            PluginSettingsAction::Save => {
                let Some(editor) = self.plugin_settings_editor.clone() else {
                    return;
                };
                let Some(plugin) = self.plugin_registry.find_by_id(&editor.plugin_id).cloned()
                else {
                    self.status = "插件不存在".to_string();
                    return;
                };
                match self
                    .plugin_registry
                    .save_settings_for(&plugin, &editor.values)
                {
                    Ok(()) => {
                        self.plugin_settings_editor = None;
                        if self.plugin_settings_return_view == AppView::PluginPage
                            && self.plugin_page.is_some()
                        {
                            self.view = AppView::PluginPage;
                        } else {
                            self.open_plugins_manager();
                        }
                        self.status = format!("已保存「{}」配置", plugin.name());
                    }
                    Err(err) => self.status = format!("保存插件配置失败：{err}"),
                }
            }
        }
    }

    fn render_plugin_page_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = self.palette;
        let Some(page_state) = self.plugin_page.as_mut() else {
            self.view = AppView::Launcher;
            return;
        };
        let plugin_id = page_state.plugin_id.clone();
        let action = render_plugin_interactive_page(ui, ctx, page_state, &palette);
        match action {
            PluginPageAction::None => {}
            PluginPageAction::Back => {
                self.active_plugin_page_id.fetch_add(1, Ordering::AcqRel);
                self.pending_plugin_page_id = None;
                self.plugin_page = None;
                self.view = AppView::Launcher;
                self.focus_search_requested = true;
                self.status = "就绪".to_string();
            }
            PluginPageAction::Refresh => {
                self.open_plugin_page(&plugin_id, None, ctx);
            }
            PluginPageAction::ToggleKeepOpen => {
                if let Some(page) = &mut self.plugin_page {
                    page.keep_open_on_blur = !page.keep_open_on_blur;
                    self.status = if page.keep_open_on_blur {
                        "已固定插件页（失焦保持打开）".to_string()
                    } else {
                        "已恢复失焦自动关闭".to_string()
                    };
                }
            }
            PluginPageAction::OpenSettings(id) => {
                self.open_plugin_settings(&id, AppView::PluginPage);
            }
            PluginPageAction::EmitEvent { event_id } => {
                self.dispatch_plugin_page_event(event_id, ctx);
            }
            PluginPageAction::CopyText(text) => match copy_text(&text) {
                Ok(()) => self.status = "已复制到剪贴板".to_string(),
                Err(err) => self.status = format!("复制失败：{err}"),
            },
            PluginPageAction::TriggerAction(act) => {
                self.execute_plugin_action(&plugin_id, act, ctx);
            }
        }
    }

    fn render_app_editor_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.app_editor.is_none() {
            self.view = AppView::Launcher;
            return;
        }

        enum EditorAction {
            None,
            Save,
            Cancel,
            AddEntry(usize),
            FillEntry(usize),
        }

        let mut action = EditorAction::None;
        let palette = self.palette;
        let is_existing = matches!(
            self.app_editor.as_ref().map(|editor| &editor.mode),
            Some(AppEditorMode::Existing(_))
        );
        let show_manual_form = is_existing
            || self
                .app_editor
                .as_ref()
                .is_some_and(|editor| editor.tab == EditorTab::Manual);
        let title = if is_existing { "编辑应用" } else { "添加应用" };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if icon_action_button(
                ui,
                "editor-back-button",
                egui::vec2(36.0, EDITOR_ACTION_ROW_HEIGHT),
                "返回启动器 (Esc)",
                false,
                &palette,
                |painter, rect, color| paint_back_icon(painter, rect.center(), rect.width() * 0.85, color),
            )
            .clicked()
            {
                action = EditorAction::Cancel;
            }
            let save_button_width = f32::from(show_manual_form) * 76.0;
            let title_width = (ui.available_width() - save_button_width - 8.0).max(120.0);
            ui.allocate_ui_with_layout(
                egui::vec2(title_width, EDITOR_ACTION_ROW_HEIGHT),
                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                |ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .strong()
                            .size(16.0)
                            .color(palette.text_primary),
                    );
                },
            );
            if show_manual_form
                && styled_button(
                    ui,
                    "editor-save-button",
                    [68.0, EDITOR_ACTION_ROW_HEIGHT],
                    "保存",
                    true,
                    &palette,
                )
                .clicked()
            {
                action = EditorAction::Save;
            }
        });

        if !is_existing {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for tab in [EditorTab::Installed, EditorTab::Manual] {
                    let selected = self
                        .app_editor
                        .as_ref()
                        .is_some_and(|editor| editor.tab == tab);
                    if editor_tab_button(ui, tab.label(), selected, &palette).clicked() {
                        if let Some(editor) = self.app_editor.as_mut() {
                            if editor.tab != tab {
                                editor.tab = tab;
                                if tab == EditorTab::Installed {
                                    self.focus_installed_search = true;
                                }
                            }
                        }
                    }
                }
            });
        }
        ui.add_space(8.0);
        thin_separator(ui, &palette);
        ui.add_space(8.0);

        let body_height = ui.available_height().max(160.0);
        egui::ScrollArea::vertical()
            .max_height(body_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if show_manual_form {
                    self.render_editor_manual_form(ui, ctx);
                    return;
                }

                let discovered_loaded = self.discovered_apps_loaded;
                let suggestions = &self.desktop_suggestions;
                let icon_cache = &mut self.icon_cache;
                let search_width = ui.available_width();
                let search_response = compact_search_field(
                    ui,
                    "editor-installed-search",
                    &mut self.app_editor_search,
                    search_width,
                    INSTALLED_SEARCH_HEIGHT,
                    "搜索已安装应用，回车直接添加第一个匹配",
                    self.focus_installed_search,
                    &palette,
                );
                self.focus_installed_search = false;
                let visible = visible_desktop_suggestions(&self.app_editor_search, suggestions);
                if search_response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    && !visible.is_empty()
                {
                    action = EditorAction::AddEntry(0);
                }
                ui.add_space(8.0);

                if visible.is_empty() {
                    empty_state(
                        ui,
                        if !discovered_loaded {
                            "正在扫描已安装应用…"
                        } else if suggestions.is_empty() {
                            "系统应用已全部添加"
                        } else {
                            "没有匹配的已安装应用"
                        },
                        &palette,
                    );
                    return;
                }

                let search_query = &self.app_editor_search;
                for (index, suggestion) in visible.iter().enumerate() {
                    let texture = icon_cache
                        .texture_for(ui.ctx(), suggestion.icon.as_deref())
                        .cloned();
                    ui.push_id(format!("installed-app-{index}"), |ui| {
                        match desktop_suggestion_row(
                            ui,
                            suggestion,
                            texture.as_ref(),
                            search_query,
                            &palette,
                        ) {
                            SuggestionClick::Add => action = EditorAction::AddEntry(index),
                            SuggestionClick::Edit => action = EditorAction::FillEntry(index),
                            SuggestionClick::None => {}
                        }
                    });
                    ui.add_space(5.0);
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
            EditorAction::AddEntry(index) => {
                let entry = visible_desktop_suggestions(
                    &self.app_editor_search,
                    &self.desktop_suggestions,
                )
                .get(index)
                .map(|entry| (*entry).clone());
                if let Some(entry) = entry {
                    self.add_desktop_entry_app_persisted(&entry, &default_settings_path());
                }
            }
            EditorAction::FillEntry(index) => {
                let entry = visible_desktop_suggestions(
                    &self.app_editor_search,
                    &self.desktop_suggestions,
                )
                .get(index)
                .map(|entry| (*entry).clone());
                if let Some(entry) = entry {
                    if let Some(editor) = self.app_editor.as_mut() {
                        apply_desktop_suggestion(editor, &entry);
                    }
                    self.status = "已填入表单，可修改后保存".to_string();
                }
            }
            EditorAction::None => {}
        }
    }

    fn render_editor_manual_form(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = self.palette;
        let Some(editor) = self.app_editor.as_mut() else {
            return;
        };

        // 实时无框磁贴预览卡片
        egui::Frame::none()
            .fill(palette.surface)
            .rounding(egui::Rounding::same(12.0))
            .inner_margin(egui::Margin::symmetric(14.0, 12.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let preview_name = if editor.name.trim().is_empty() {
                        "应用预览"
                    } else {
                        editor.name.trim()
                    };
                    let icon_key = editor.icon.trim().to_string();
                    let texture = if icon_key.is_empty() {
                        None
                    } else {
                        self.icon_cache.texture_for(ctx, Some(&icon_key)).cloned()
                    };
                    let (tile_rect, _) =
                        ui.allocate_exact_size(egui::vec2(96.0, 76.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        tile_rect,
                        egui::Rounding::same(13.0),
                        palette.tile_hover_bg,
                    );
                    let icon_rect = egui::Rect::from_center_size(
                        egui::pos2(tile_rect.center().x, tile_rect.top() + 28.0),
                        egui::vec2(40.0, 40.0),
                    );
                    paint_tile_icon(
                        ui.painter(),
                        icon_rect,
                        preview_name,
                        texture.as_ref(),
                        false,
                        false,
                        &palette,
                    );
                    let label_font = egui::FontId::proportional(11.5);
                    let elided = elide_text_to_width(ui, preview_name, &label_font, 86.0);
                    ui.painter().text(
                        egui::pos2(tile_rect.center().x, tile_rect.top() + 63.0),
                        egui::Align2::CENTER_CENTER,
                        elided,
                        label_font,
                        palette.text_primary,
                    );

                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("主页磁贴实时预览")
                                .strong()
                                .size(13.0)
                                .color(palette.text_primary),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            egui::RichText::new("保存后将以无框磁贴形式加入主页网格，长按可自由拖动排序")
                                .size(11.0)
                                .color(palette.text_secondary),
                        );
                    });
                });
            });

        ui.add_space(10.0);
        settings_group(ui, "应用信息", &palette, |ui| {
            setting_row(ui, "名称", &palette, |ui| {
                ui.add_sized([ui.available_width(), 30.0], input_text_edit(&mut editor.name));
            });
            setting_row(ui, "命令 / 路径", &palette, |ui| {
                ui.add_sized([ui.available_width(), 30.0], input_text_edit(&mut editor.exec));
            });
            setting_row(ui, "参数", &palette, |ui| {
                ui.add_sized([ui.available_width(), 30.0], input_text_edit(&mut editor.args));
            });
            setting_row(ui, "图标", &palette, |ui| {
                ui.add_sized([ui.available_width(), 30.0], input_text_edit(&mut editor.icon));
            });
            setting_row(ui, "图标提示", &palette, |ui| {
                editor_icon_preview(ui, ctx, editor, &mut self.icon_cache, &palette);
            });
        });
        ui.add_space(10.0);
        settings_group(ui, "启动选项", &palette, |ui| {
            setting_row(ui, "作为文件夹打开", &palette, |ui| {
                toggle_switch(ui, &mut editor.is_folder, &palette);
            });
            setting_row(ui, "优先激活已有窗口", &palette, |ui| {
                toggle_switch(ui, &mut editor.prefer_activate_existing, &palette);
            });
        });
    }
}

fn section_label(ui: &mut egui::Ui, text: &str, palette: &ThemePalette) {
    ui.label(
        egui::RichText::new(text)
            .size(11.0)
            .strong()
            .color(palette.text_muted),
    );
    ui.add_space(3.0);
}

fn editor_icon_preview(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    editor: &AppEditor,
    icon_cache: &mut IconCache,
    palette: &ThemePalette,
) {
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
        let (badge_bg, badge_fg) = palette.soft_badge_colors(&editor.name);
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(8.0), badge_bg);
        let icon = editor.icon.trim().to_string();
        let texture = if icon.is_empty() {
            None
        } else {
            icon_cache.texture_for(ctx, Some(&icon)).cloned()
        };
        if let Some(texture) = texture {
            let image_rect = image_fit_rect(rect.shrink(4.0), texture.size_vec2());
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                icon_letter(&editor.name),
                egui::FontId::proportional(14.0),
                badge_fg,
            );
        }
        ui.label(
            egui::RichText::new("图标名或路径，留空自动推断")
                .size(11.0)
                .color(palette.text_muted),
        );
    });
}

fn thin_separator(ui: &mut egui::Ui, palette: &ThemePalette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.center().y),
                egui::pos2(rect.right(), rect.center().y),
            ],
            egui::Stroke::new(1.0, palette.divider),
        );
    }
}

fn empty_state(ui: &mut egui::Ui, text: &str, palette: &ThemePalette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 78.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(12.0), palette.surface);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(12.5),
            palette.text_secondary,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn compact_search_field(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut String,
    width: f32,
    height: f32,
    hint: &str,
    request_focus: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let id = egui::Id::new(id_salt);
    let (rect, bg_resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    if request_focus {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let has_focus = ui.memory(|memory| memory.has_focus(id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(id.with("compact-focus"), has_focus, 0.14);
    let clear_width = f32::from(!value.is_empty()) * 24.0;
    if ui.is_rect_visible(rect) {
        let fill = lerp_color(palette.input_bg, palette.surface_hover, focus_t * 0.5);
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(10.0), fill);
        paint_search_icon(
            ui.painter(),
            egui::pos2(rect.left() + 16.0, rect.center().y),
            5.6,
            lerp_color(palette.text_muted, palette.accent_text, focus_t),
        );
        if value.is_empty() {
            let font_id = egui::FontId::proportional(12.5);
            let elided = elide_text_to_width(ui, hint, &font_id, (rect.width() - 42.0).max(20.0));
            ui.painter().text(
                egui::pos2(rect.left() + 31.0, rect.center().y - 0.5),
                egui::Align2::LEFT_CENTER,
                elided,
                font_id,
                palette.text_muted,
            );
        }
    }

    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 31.0, rect.center().y - 11.0),
        egui::pos2(
            (rect.right() - clear_width - 8.0).max(rect.left() + 40.0),
            rect.center().y + 11.0,
        ),
    );
    let resp = ui.put(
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
    if clear_width > 0.0 && ui.is_rect_visible(rect) {
        let clear_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 14.0, rect.center().y),
            egui::vec2(18.0, 18.0),
        );
        let clear_resp = ui
            .interact(clear_rect, id.with("clear"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().text(
            clear_rect.center(),
            egui::Align2::CENTER_CENTER,
            "×",
            egui::FontId::proportional(14.0),
            if clear_resp.hovered() {
                palette.text_primary
            } else {
                palette.text_muted
            },
        );
        if clear_resp.clicked() {
            value.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
    if bg_resp.clicked() && !resp.has_focus() {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    resp.union(bg_resp)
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
    editor.tab = EditorTab::Manual;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SuggestionClick {
    Add,
    Edit,
    None,
}

fn editor_tab_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(EDITOR_TAB_WIDTH, EDITOR_TAB_HEIGHT),
        egui::Sense::click(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
    if ui.is_rect_visible(rect) {
        let (fill, color) = if selected {
            (palette.accent_soft, palette.accent_text)
        } else {
            (
                lerp_color(palette.surface, palette.surface_hover, hover_t),
                palette.text_secondary,
            )
        };
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(9.0), fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(12.5),
            color,
        );
    }
    response
}

fn settings_nav_item(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    count: Option<usize>,
    selected: bool,
    palette: &ThemePalette,
    paint_icon: impl FnOnce(&egui::Painter, egui::Rect, egui::Color32),
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui.ctx().animate_bool_with_time(
        ui.make_persistent_id(id_salt),
        response.hovered(),
        0.11,
    );
    if ui.is_rect_visible(rect) {
        if selected {
            ui.painter()
                .rect_filled(rect, egui::Rounding::same(9.0), palette.accent_soft);
        } else if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                egui::Rounding::same(9.0),
                with_alpha(
                    palette.surface_hover,
                    (f32::from(palette.surface_hover.a()) * hover_t) as u8,
                ),
            );
        }
        let fg = if selected {
            palette.accent_text
        } else {
            lerp_color(palette.text_secondary, palette.text_primary, hover_t)
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 18.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        paint_icon(ui.painter(), icon_rect, fg);
        ui.painter().text(
            egui::pos2(rect.left() + 33.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            fg,
        );
        if let Some(n) = count {
            let badge_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 16.0, rect.center().y),
                egui::vec2(20.0, 17.0),
            );
            ui.painter().rect_filled(
                badge_rect,
                egui::Rounding::same(8.5),
                if selected {
                    with_alpha(palette.accent, 36)
                } else {
                    palette.keycap_bg
                },
            );
            ui.painter().text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                n.to_string(),
                egui::FontId::proportional(10.0),
                if selected {
                    palette.accent_text
                } else {
                    palette.text_muted
                },
            );
        }
    }
    response
}

fn visible_desktop_suggestions<'a>(
    search: &str,
    suggestions: &'a [crate::desktop_entry::DesktopEntry],
) -> Vec<&'a crate::desktop_entry::DesktopEntry> {
    let term = search.trim().to_lowercase();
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
    texture: Option<&egui::TextureHandle>,
    query: &str,
    palette: &ThemePalette,
) -> SuggestionClick {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, INSTALLED_ROW_HEIGHT),
        egui::Sense::click(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, stroke) = row_visuals(hover_t, false, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 26.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        if let Some(texture) = texture {
            let image_rect = image_fit_rect(icon_rect, texture.size_vec2());
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            let (badge_bg, badge_fg) = palette.soft_badge_colors(&suggestion.name);
            ui.painter()
                .rect_filled(icon_rect, egui::Rounding::same(9.0), badge_bg);
            ui.painter().text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon_letter(&suggestion.name),
                egui::FontId::proportional(13.5),
                badge_fg,
            );
        }

        let text_max_w = (rect.width() - 54.0 - INSTALLED_ADD_BUTTON_WIDTH - 18.0).max(60.0);
        let title_font = egui::FontId::proportional(12.5);
        let elided_name = elide_text_to_width(ui, &suggestion.name, &title_font, text_max_w);
        let title_job = highlighted_layout_job(
            &elided_name,
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        ui.painter().galley(
            egui::pos2(
                rect.left() + 52.0,
                rect.top() + 14.0 - title_galley.size().y * 0.5,
            ),
            title_galley,
            palette.text_primary,
        );

        let sub_font = egui::FontId::proportional(10.5);
        let elided_exec = elide_text_to_width(ui, &suggestion.exec, &sub_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 52.0, rect.top() + 32.0),
            egui::Align2::LEFT_CENTER,
            elided_exec,
            sub_font,
            palette.text_secondary,
        );

        let add_rect = egui::Rect::from_center_size(
            egui::pos2(
                rect.right() - INSTALLED_ADD_BUTTON_WIDTH / 2.0 - 10.0,
                rect.center().y,
            ),
            egui::vec2(INSTALLED_ADD_BUTTON_WIDTH, 28.0),
        );
        let add_id = egui::Id::new("installed-add").with(&suggestion.exec);
        let add_response = ui
            .interact(add_rect, add_id, egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (add_fill, add_color) = if add_response.hovered() {
            (palette.accent, egui::Color32::WHITE)
        } else {
            (palette.accent_soft, palette.accent_text)
        };
        ui.painter()
            .rect_filled(add_rect, egui::Rounding::same(8.0), add_fill);
        ui.painter().text(
            add_rect.center(),
            egui::Align2::CENTER_CENTER,
            "添加",
            egui::FontId::proportional(12.0),
            add_color,
        );

        if add_response.clicked() {
            return SuggestionClick::Add;
        }
    }

    if response.clicked() {
        SuggestionClick::Edit
    } else {
        SuggestionClick::None
    }
}

impl IconCache {
    fn ensure_worker(&mut self) {
        if self.job_tx.is_some() {
            return;
        }
        let (job_tx, job_rx) = mpsc::channel::<IconLoadRequest>();
        let (result_tx, result_rx) = mpsc::channel::<IconLoadMessage>();
        thread::spawn(move || {
            while let Ok(request) = job_rx.recv() {
                let image = resolve_icon_path(&request.icon).and_then(|path| {
                    let image = load_icon_image(&path)?;
                    Some((path.display().to_string(), image))
                });
                let _ = result_tx.send(IconLoadMessage {
                    icon: request.icon,
                    image,
                });
                request.ctx.request_repaint();
            }
        });
        self.job_tx = Some(job_tx);
        self.result_rx = Some(result_rx);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.result_rx.as_ref() else {
            return;
        };
        while let Ok(message) = rx.try_recv() {
            self.pending.remove(&message.icon);
            let texture = message.image.map(|(path_label, image)| {
                ctx.load_texture(
                    format!("larj-icon:{path_label}"),
                    image,
                    egui::TextureOptions::LINEAR,
                )
            });
            self.textures.insert(message.icon, texture);
        }
    }

    fn texture_for(
        &mut self,
        ctx: &egui::Context,
        icon: Option<&str>,
    ) -> Option<&egui::TextureHandle> {
        let icon = icon?.trim();
        if icon.is_empty() {
            return None;
        }

        if !self.textures.contains_key(icon) && !self.pending.contains(icon) {
            self.ensure_worker();
            if let Some(tx) = &self.job_tx {
                if tx
                    .send(IconLoadRequest {
                        icon: icon.to_string(),
                        ctx: ctx.clone(),
                    })
                    .is_ok()
                {
                    self.pending.insert(icon.to_string());
                }
            }
        }

        self.textures.get(icon).and_then(Option::as_ref)
    }

    fn prune_for_apps(
        &mut self,
        apps: &[AppEntry],
        plugins: &[LoadedPlugin],
        clipboard_enabled: bool,
    ) {
        let mut keep = apps
            .iter()
            .filter_map(|app| app.icon.as_deref())
            .map(str::trim)
            .filter(|icon| !icon.is_empty())
            .map(ToOwned::to_owned)
            .collect::<HashSet<_>>();
        for plugin in plugins {
            if let Some(icon) = plugin.resolved_icon.as_deref() {
                if !icon.trim().is_empty() {
                    keep.insert(icon.trim().to_string());
                }
            }
        }
        if clipboard_enabled {
            keep.insert("edit-paste".to_string());
        }
        self.textures.retain(|icon, _| keep.contains(icon));
        self.pending.retain(|icon| keep.contains(icon));
    }
}

fn clipboard_texture_cache_capacity(max_items: usize, current_keys: &[String]) -> usize {
    current_keys
        .len()
        .min(max_items)
        .min(CLIPBOARD_TEXTURE_CACHE_LIMIT)
}

fn resolve_clipboard_texture(
    ctx: &egui::Context,
    item: &ClipboardItem,
    cache: &mut HashMap<String, egui::TextureHandle>,
    preview_requests: &mut Vec<String>,
    cache_inserted: &mut bool,
) -> Option<egui::TextureHandle> {
    if !matches!(item.kind, ClipboardItemKind::Image { .. }) {
        return None;
    }
    if let Some(texture) = cache.get(&item.raw_line) {
        return Some(texture.clone());
    }
    let Some(preview) = item.image_preview.as_ref() else {
        preview_requests.push(item.raw_line.clone());
        return None;
    };

    let image = egui::ColorImage::from_rgba_unmultiplied(
        [preview.width, preview.height],
        &preview.rgba,
    );
    let texture = ctx.load_texture(
        format!("clipboard-image-{}", cache.len()),
        image,
        egui::TextureOptions::LINEAR,
    );
    cache.insert(item.raw_line.clone(), texture.clone());
    *cache_inserted = true;
    Some(texture)
}

fn load_icon_image(path: &Path) -> Option<egui::ColorImage> {
    let bytes = if is_svg_path(path) {
        rasterize_svg_to_png(path, ICON_MAX_DIMENSION)?
    } else {
        std::fs::read(path).ok()?
    };
    let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let image = trim_transparent_padding(image);
    let image = downscale_icon_if_needed(image, ICON_MAX_DIMENSION);
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}

fn downscale_icon_if_needed(image: image::RgbaImage, max_dim: u32) -> image::RgbaImage {
    let (width, height) = image.dimensions();
    if width <= max_dim && height <= max_dim {
        return image;
    }
    let scale = (max_dim as f32 / width as f32).min(max_dim as f32 / height as f32);
    let target_w = ((width as f32 * scale).round() as u32).max(1);
    let target_h = ((height as f32 * scale).round() as u32).max(1);
    image::imageops::resize(
        &image,
        target_w,
        target_h,
        image::imageops::FilterType::Triangle,
    )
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

fn paint_tile_icon(
    painter: &egui::Painter,
    icon_rect: egui::Rect,
    label: &str,
    texture: Option<&egui::TextureHandle>,
    is_clipboard: bool,
    is_plugin: bool,
    palette: &ThemePalette,
) {
    if is_clipboard {
        painter.rect_filled(icon_rect, egui::Rounding::same(11.0), palette.accent_soft);
        paint_clipboard_icon(
            painter,
            icon_rect.shrink(8.0),
            palette.accent_text,
            palette.accent,
        );
    } else if let Some(texture) = texture {
        let image_rect = image_fit_rect(icon_rect, texture.size_vec2());
        painter.image(
            texture.id(),
            image_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        let (badge_bg, badge_fg) = palette.soft_badge_colors(label);
        painter.rect_filled(icon_rect, egui::Rounding::same(11.0), badge_bg);
        if is_plugin {
            paint_plugin_icon(painter, icon_rect.shrink(8.0), badge_fg);
        } else {
            painter.text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon_letter(label),
                egui::FontId::proportional(18.5),
                badge_fg,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn unified_launcher_tile(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: &str,
    texture: Option<&egui::TextureHandle>,
    is_clipboard: bool,
    is_plugin: bool,
    width: f32,
    metrics: LauncherCardMetrics,
    is_placeholder: bool,
    is_dragging: bool,
    charge_progress: Option<f32>,
    landed_t: f32,
    palette: &ThemePalette,
) -> (egui::Rect, egui::Response) {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, metrics.card_height), egui::Sense::click());
    let response = response.on_hover_cursor(if is_dragging {
        egui::CursorIcon::Grabbing
    } else {
        egui::CursorIcon::PointingHand
    });

    if ui.is_rect_visible(rect) {
        if is_placeholder {
            // 无框柔焦空位占位（绝不画虚线框或硬边框）
            let slot_fill = with_alpha(palette.accent, if palette.dark { 40 } else { 24 });
            ui.painter()
                .rect_filled(rect.shrink(2.0), egui::Rounding::same(13.0), slot_fill);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "放至此处",
                egui::FontId::proportional(10.5),
                with_alpha(palette.accent_text, 210),
            );
            return (rect, response);
        }

        let hover_t = ui.ctx().animate_bool_with_time(
            response.id.with("tile-hover"),
            response.hovered() && !is_dragging,
            0.13,
        );

        // 默认透明无底无框，悬浮 / 蓄力 / 落位时仅柔和浮现半透明色块
        if let Some(progress) = charge_progress {
            let alpha = (f32::from(palette.accent_soft.a()) * (0.65 + 0.35 * progress))
                .clamp(0.0, 255.0) as u8;
            ui.painter().rect_filled(
                rect.shrink(1.0),
                egui::Rounding::same(13.0),
                with_alpha(palette.accent_soft, alpha),
            );
        } else if landed_t > 0.01 {
            let alpha = (f32::from(palette.accent_soft.a()) * landed_t) as u8;
            ui.painter().rect_filled(
                rect.shrink(1.0),
                egui::Rounding::same(13.0),
                with_alpha(palette.accent_soft, alpha),
            );
        } else if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect.shrink(1.0),
                egui::Rounding::same(13.0),
                with_alpha(
                    palette.tile_hover_bg,
                    (f32::from(palette.tile_hover_bg.a()) * hover_t) as u8,
                ),
            );
        }

        let press_offset = if charge_progress.is_some() { 1.0 } else { 0.0 };
        let lift = hover_t * 2.0 - press_offset;
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 28.0 - lift),
            egui::vec2(metrics.icon_box_size, metrics.icon_box_size),
        );
        paint_tile_icon(
            ui.painter(),
            icon_rect,
            label,
            texture,
            is_clipboard,
            is_plugin,
            palette,
        );

        let label_font = egui::FontId::proportional(11.5);
        let elided_name = elide_text_to_width(ui, label, &label_font, (width - 8.0).max(24.0));
        let label_color = if charge_progress.is_some() {
            palette.accent_text
        } else {
            lerp_color(palette.text_primary, palette.accent_text, hover_t)
        };
        ui.painter().text(
            egui::pos2(rect.center().x, rect.top() + 63.0),
            egui::Align2::CENTER_CENTER,
            elided_name,
            label_font,
            label_color,
        );

        // 长按 280ms 蓄力进度细条（底部居中无框光条）
        if let Some(progress) = charge_progress {
            let track_w = (rect.width() - 24.0).max(24.0);
            let fill_w = (track_w * progress).max(3.0);
            let bar_y = rect.bottom() - 4.5;
            let bar_rect = egui::Rect::from_center_size(
                egui::pos2(rect.center().x, bar_y),
                egui::vec2(fill_w, 2.5),
            );
            ui.painter()
                .rect_filled(bar_rect, egui::Rounding::same(1.25), palette.accent);
        }
    }

    let response = if is_dragging || charge_progress.is_some() {
        response
    } else {
        response.on_hover_text(tooltip)
    };
    (rect, response)
}

fn paint_drag_ghost_tile(
    ctx: &egui::Context,
    rect: egui::Rect,
    label: &str,
    texture: Option<&egui::TextureHandle>,
    is_clipboard: bool,
    is_plugin: bool,
    palette: &ThemePalette,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("larj-tile-drag-ghost"),
    ));
    let ghost_rect = rect.expand(2.0);
    // 弥散投影（无硬边框）
    painter.rect_filled(
        ghost_rect.translate(egui::vec2(0.0, 9.0)).expand(2.0),
        egui::Rounding::same(16.0),
        egui::Color32::from_black_alpha(if palette.dark { 58 } else { 22 }),
    );
    painter.rect_filled(
        ghost_rect.translate(egui::vec2(0.0, 4.0)),
        egui::Rounding::same(15.0),
        egui::Color32::from_black_alpha(if palette.dark { 72 } else { 28 }),
    );
    // 悬浮磨砂本体 + 极细玻璃高光
    painter.rect_filled(ghost_rect, egui::Rounding::same(14.0), palette.ghost_bg);
    if palette.panel_inner_rim.a() > 0 {
        painter.rect_stroke(
            ghost_rect.shrink(0.5),
            egui::Rounding::same(14.0),
            egui::Stroke::new(1.0, palette.panel_inner_rim),
        );
    }

    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(ghost_rect.center().x, ghost_rect.top() + 30.0),
        egui::vec2(42.0, 42.0),
    );
    paint_tile_icon(
        &painter,
        icon_rect,
        label,
        texture,
        is_clipboard,
        is_plugin,
        palette,
    );
    painter.text(
        egui::pos2(ghost_rect.center().x, ghost_rect.top() + 66.0),
        egui::Align2::CENTER_CENTER,
        truncate_label(label, 8),
        egui::FontId::proportional(11.5),
        palette.accent_text,
    );
}

fn builtin_clipboard_match_row(
    ui: &mut egui::Ui,
    query: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, stroke) = row_visuals(hover_t, selected, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, egui::Rounding::same(2.0), palette.accent);
        }

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        ui.painter()
            .rect_filled(icon_rect, egui::Rounding::same(9.0), palette.accent_soft);
        paint_clipboard_icon(
            ui.painter(),
            icon_rect.shrink(6.0),
            palette.accent_text,
            palette.accent,
        );

        let badge_w = 46.0;
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0 - badge_w * 0.5, rect.center().y),
            egui::vec2(badge_w, 22.0),
        );
        ui.painter()
            .rect_filled(badge_rect, egui::Rounding::same(6.0), palette.badge_bg);
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            "cb ␣",
            egui::FontId::proportional(10.5),
            palette.badge_text,
        );

        let text_max_w = (rect.width() - 78.0 - badge_w).max(40.0);
        let title_font = egui::FontId::proportional(12.5);
        let title_job = highlighted_layout_job(
            "剪贴板",
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        ui.painter().galley(
            egui::pos2(
                rect.left() + 54.0,
                rect.top() + 16.5 - title_galley.size().y * 0.5,
            ),
            title_galley,
            palette.text_primary,
        );

        let sub_font = egui::FontId::proportional(10.5);
        let elided_sub =
            elide_text_to_width(ui, "内置原生插件 · 历史记录与快速粘贴", &sub_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 33.5),
            egui::Align2::LEFT_CENTER,
            elided_sub,
            sub_font,
            palette.text_secondary,
        );
    }
    response
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResultRowClick {
    None,
    Open,
    OpenFolder,
    CopyPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClipboardRowClick {
    None,
    PasteAndClose,
    CopyOnly,
    Delete,
}

fn app_result_row(
    ui: &mut egui::Ui,
    app: &AppEntry,
    texture: Option<&egui::TextureHandle>,
    query: &str,
    selected: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.12);
        let (fill, stroke) = row_visuals(hover_t, selected, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, egui::Rounding::same(2.0), palette.accent);
        }

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        if let Some(texture) = texture {
            let image_rect = image_fit_rect(icon_rect, texture.size_vec2());
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            let (badge_bg, badge_fg) = palette.soft_badge_colors(&app.name);
            ui.painter()
                .rect_filled(icon_rect, egui::Rounding::same(9.0), badge_bg);
            ui.painter().text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon_letter(&app.name),
                egui::FontId::proportional(13.5),
                badge_fg,
            );
        }

        let right_reserve = if selected { 42.0 } else { 12.0 };
        let text_max_w = (rect.width() - 54.0 - right_reserve).max(40.0);
        let title_font = egui::FontId::proportional(12.5);
        let elided_name = elide_text_to_width(ui, &app.name, &title_font, text_max_w);
        let title_job = highlighted_layout_job(
            &elided_name,
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        ui.painter().galley(
            egui::pos2(
                rect.left() + 54.0,
                rect.top() + 16.5 - title_galley.size().y * 0.5,
            ),
            title_galley,
            palette.text_primary,
        );

        let sub_font = egui::FontId::proportional(10.5);
        let elided_exec = elide_text_to_width(ui, &app.exec, &sub_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 33.5),
            egui::Align2::LEFT_CENTER,
            elided_exec,
            sub_font,
            palette.text_secondary,
        );

        if selected {
            let key_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 22.0, rect.center().y),
                egui::vec2(22.0, 20.0),
            );
            ui.painter()
                .rect_filled(key_rect, egui::Rounding::same(5.5), palette.keycap_bg);
            ui.painter().text(
                key_rect.center(),
                egui::Align2::CENTER_CENTER,
                "↵",
                egui::FontId::proportional(11.0),
                palette.accent_text,
            );
        }
    }
    response
}

fn row_visuals(
    hover_t: f32,
    selected: bool,
    palette: &ThemePalette,
) -> (egui::Color32, egui::Stroke) {
    if selected {
        return (palette.accent_soft, egui::Stroke::NONE);
    }
    let fill = lerp_color(palette.surface, palette.surface_hover, hover_t);
    (fill, egui::Stroke::NONE)
}

fn result_row(
    ui: &mut egui::Ui,
    path: &str,
    query: &str,
    home: Option<&str>,
    selected: bool,
    palette: &ThemePalette,
) -> (egui::Response, ResultRowClick) {
    let width = ui.available_width();
    let height = 48.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut click = ResultRowClick::None;

    if ui.is_rect_visible(rect) {
        let pointer_inside = ui.rect_contains_pointer(rect);
        let show_actions = pointer_inside || selected;
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), pointer_inside, 0.12);
        let (fill, stroke) = row_visuals(hover_t, selected, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, egui::Rounding::same(2.0), palette.accent);
        }

        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 27.0, rect.center().y),
            egui::vec2(32.0, 32.0),
        );
        let (is_dir, badge_label, badge_bg, badge_fg) = file_category_style(path, palette);
        ui.painter()
            .rect_filled(badge_rect, egui::Rounding::same(9.0), badge_bg);
        if is_dir {
            paint_folder_icon(ui.painter(), badge_rect.shrink(7.0), badge_fg);
        } else {
            ui.painter().text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                badge_label,
                egui::FontId::proportional(10.5),
                badge_fg,
            );
        }

        let right_reserve = if show_actions { 64.0 } else { 12.0 };
        let text_max_w = (rect.width() - 54.0 - right_reserve).max(40.0);
        let name = Path::new(path)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(path);
        let title_font = egui::FontId::proportional(12.5);
        let elided_name = elide_text_to_width(ui, name, &title_font, text_max_w);
        let title_job = highlighted_layout_job(
            &elided_name,
            query,
            title_font,
            palette.text_primary,
            palette.accent_text,
            palette.accent_soft,
        );
        let title_galley = ui.fonts(|fonts| fonts.layout_job(title_job));
        ui.painter().galley(
            egui::pos2(
                rect.left() + 54.0,
                rect.top() + 16.5 - title_galley.size().y * 0.5,
            ),
            title_galley,
            palette.text_primary,
        );

        let compact_path = compact_display_path(path, home, 64);
        let sub_font = egui::FontId::proportional(10.5);
        let elided_path = elide_text_to_width(ui, &compact_path, &sub_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 54.0, rect.top() + 33.5),
            egui::Align2::LEFT_CENTER,
            elided_path,
            sub_font,
            palette.text_secondary,
        );

        if show_actions {
            let copy_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 18.0, rect.center().y),
                egui::vec2(24.0, 24.0),
            );
            let folder_rect = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 46.0, rect.center().y),
                egui::vec2(24.0, 24.0),
            );

            let folder_resp = ui
                .interact(folder_rect, response.id.with("open-dir"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("打开所在文件夹");
            if folder_resp.hovered() {
                ui.painter().rect_filled(
                    folder_rect,
                    egui::Rounding::same(6.0),
                    palette.accent_soft,
                );
            }
            paint_folder_icon(
                ui.painter(),
                folder_rect.shrink(5.0),
                if folder_resp.hovered() {
                    palette.accent_text
                } else {
                    palette.text_secondary
                },
            );

            let copy_resp = ui
                .interact(copy_rect, response.id.with("copy-path"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("复制路径");
            if copy_resp.hovered() {
                ui.painter()
                    .rect_filled(copy_rect, egui::Rounding::same(6.0), palette.accent_soft);
            }
            paint_copy_icon(
                ui.painter(),
                copy_rect.shrink(4.5),
                if copy_resp.hovered() {
                    palette.accent_text
                } else {
                    palette.text_secondary
                },
            );

            if folder_resp.clicked() {
                click = ResultRowClick::OpenFolder;
            } else if copy_resp.clicked() {
                click = ResultRowClick::CopyPath;
            }
        }
    }

    if click == ResultRowClick::None && response.clicked() {
        click = ResultRowClick::Open;
    }
    (response, click)
}

fn clipboard_text_metadata(item: &ClipboardItem) -> (&'static str, String) {
    match &item.kind {
        ClipboardItemKind::Image { .. } => ("图", "图片 · 正在加载预览…".to_string()),
        ClipboardItemKind::Binary => ("二", "二进制数据".to_string()),
        ClipboardItemKind::Text => {
            let trimmed = item.preview.trim();
            let char_count = trimmed.chars().count();
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                ("链", format!("链接 · {char_count} 字符"))
            } else if trimmed.starts_with('/') || trimmed.starts_with("~/") {
                ("径", format!("路径 · {char_count} 字符"))
            } else {
                ("文", format!("文本 · {char_count} 字符"))
            }
        }
    }
}

fn clipboard_preview_single_line(preview: &str) -> String {
    preview.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clipboard_text_row(
    ui: &mut egui::Ui,
    item: &ClipboardItem,
    number: usize,
    selected: bool,
    palette: &ThemePalette,
) -> (egui::Response, ClipboardRowClick) {
    let width = ui.available_width();
    let height = 50.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut click = ClipboardRowClick::None;

    if ui.is_rect_visible(rect) {
        let pointer_inside = ui.rect_contains_pointer(rect);
        let show_actions = pointer_inside || selected;
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), pointer_inside, 0.12);
        let (fill, stroke) = row_visuals(hover_t, selected, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);
        if selected {
            let indicator = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.5, rect.top() + 10.0),
                egui::pos2(rect.left() + 5.5, rect.bottom() - 10.0),
            );
            ui.painter()
                .rect_filled(indicator, egui::Rounding::same(2.0), palette.accent);
        }

        let (kind_badge, meta) = clipboard_text_metadata(item);
        let badge_text = if number > 0 {
            number.to_string()
        } else {
            kind_badge.to_string()
        };
        let badge_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 26.0, rect.center().y),
            egui::vec2(28.0, 28.0),
        );
        let (badge_bg, badge_fg) = if number > 0 {
            (palette.keycap_bg, palette.accent_text)
        } else {
            (palette.badge_bg, palette.badge_text)
        };
        ui.painter()
            .rect_filled(badge_rect, egui::Rounding::same(8.0), badge_bg);
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            badge_text,
            egui::FontId::proportional(12.0),
            badge_fg,
        );

        let right_reserve = if show_actions { 64.0 } else { 14.0 };
        let text_max_w = (rect.width() - 52.0 - right_reserve).max(40.0);
        let single_line = clipboard_preview_single_line(&item.preview);
        let title_font = egui::FontId::proportional(12.5);
        let elided_text = elide_text_to_width(ui, &single_line, &title_font, text_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 50.0, rect.top() + 17.0),
            egui::Align2::LEFT_CENTER,
            elided_text,
            title_font,
            palette.text_primary,
        );
        ui.painter().text(
            egui::pos2(rect.left() + 50.0, rect.top() + 34.5),
            egui::Align2::LEFT_CENTER,
            meta,
            egui::FontId::proportional(10.5),
            palette.text_secondary,
        );

        if show_actions {
            click = paint_clipboard_row_actions(ui, rect, response.id, palette);
        }
    }

    if click == ClipboardRowClick::None && response.clicked() {
        click = ClipboardRowClick::PasteAndClose;
    }
    (response.on_hover_text(truncate_label(&item.preview, 240)), click)
}

fn clipboard_row(
    ui: &mut egui::Ui,
    item: &ClipboardItem,
    image: Option<&egui::TextureHandle>,
    number: usize,
    palette: &ThemePalette,
) -> (egui::Response, ClipboardRowClick) {
    let Some(image) = image else {
        return clipboard_text_row(ui, item, number, false, palette);
    };

    let width = ui.available_width();
    let height = 88.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut click = ClipboardRowClick::None;

    if ui.is_rect_visible(rect) {
        let pointer_inside = ui.rect_contains_pointer(rect);
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("hover"), pointer_inside, 0.12);
        let (fill, stroke) = row_visuals(hover_t, false, palette);
        ui.painter()
            .rect(rect, egui::Rounding::same(11.0), fill, stroke);

        let thumb_bounds = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.top() + 10.0),
            egui::vec2(92.0, 68.0),
        );
        ui.painter()
            .rect_filled(thumb_bounds, egui::Rounding::same(8.0), palette.surface_elevated);
        let image_rect = image_fit_rect(thumb_bounds.shrink(4.0), image.size_vec2());
        ui.painter().image(
            image.id(),
            image_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );

        let mut title_x = rect.left() + 114.0;
        if number > 0 {
            let key_rect = egui::Rect::from_center_size(
                egui::pos2(title_x + 10.0, rect.top() + 30.0),
                egui::vec2(20.0, 20.0),
            );
            ui.painter()
                .rect_filled(key_rect, egui::Rounding::same(5.5), palette.keycap_bg);
            ui.painter().text(
                key_rect.center(),
                egui::Align2::CENTER_CENTER,
                number.to_string(),
                egui::FontId::proportional(11.0),
                palette.accent_text,
            );
            title_x += 28.0;
        }
        ui.painter().text(
            egui::pos2(title_x, rect.top() + 30.0),
            egui::Align2::LEFT_CENTER,
            "图片",
            egui::FontId::proportional(13.5),
            palette.text_primary,
        );
        let right_reserve = if pointer_inside { 68.0 } else { 14.0 };
        let meta_font = egui::FontId::proportional(11.0);
        let meta_max_w = (rect.width() - 114.0 - right_reserve).max(40.0);
        let elided_meta = elide_text_to_width(ui, &item.preview, &meta_font, meta_max_w);
        ui.painter().text(
            egui::pos2(rect.left() + 114.0, rect.top() + 55.0),
            egui::Align2::LEFT_CENTER,
            elided_meta,
            meta_font,
            palette.text_secondary,
        );

        if pointer_inside {
            click = paint_clipboard_row_actions(ui, rect, response.id, palette);
        }
    }

    if click == ClipboardRowClick::None && response.clicked() {
        click = ClipboardRowClick::PasteAndClose;
    }
    (response, click)
}

fn paint_clipboard_row_actions(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    row_id: egui::Id,
    palette: &ThemePalette,
) -> ClipboardRowClick {
    let delete_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 18.0, rect.center().y),
        egui::vec2(24.0, 24.0),
    );
    let copy_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 46.0, rect.center().y),
        egui::vec2(24.0, 24.0),
    );

    let copy_resp = ui
        .interact(copy_rect, row_id.with("cb-copy"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("仅复制到剪贴板");
    if copy_resp.hovered() {
        ui.painter()
            .rect_filled(copy_rect, egui::Rounding::same(6.0), palette.accent_soft);
    }
    paint_copy_icon(
        ui.painter(),
        copy_rect.shrink(4.5),
        if copy_resp.hovered() {
            palette.accent_text
        } else {
            palette.text_secondary
        },
    );

    let del_resp = ui
        .interact(delete_rect, row_id.with("cb-del"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("删除该条历史");
    if del_resp.hovered() {
        ui.painter().rect_filled(
            delete_rect,
            egui::Rounding::same(6.0),
            with_alpha(palette.danger, 36),
        );
    }
    paint_trash_icon(
        ui.painter(),
        delete_rect.shrink(4.5),
        if del_resp.hovered() {
            palette.danger
        } else {
            palette.text_secondary
        },
    );

    if copy_resp.clicked() {
        ClipboardRowClick::CopyOnly
    } else if del_resp.clicked() {
        ClipboardRowClick::Delete
    } else {
        ClipboardRowClick::None
    }
}

fn image_fit_rect(bounds: egui::Rect, image_size: egui::Vec2) -> egui::Rect {
    if image_size.x <= 0.0 || image_size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / image_size.x)
        .min(bounds.height() / image_size.y)
        .min(1.0);
    egui::Rect::from_center_size(bounds.center(), image_size * scale)
}

fn settings_group(
    ui: &mut egui::Ui,
    title: &str,
    palette: &ThemePalette,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::none()
        .fill(palette.surface)
        .rounding(egui::Rounding::same(12.0))
        .stroke(egui::Stroke::NONE)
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
                            .size(12.5)
                            .color(palette.text_primary),
                    );
                });
            add_contents(ui);
        });
}

fn setting_row(
    ui: &mut egui::Ui,
    label: &str,
    palette: &ThemePalette,
    add_control: impl FnOnce(&mut egui::Ui),
) {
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
            egui::Stroke::new(1.0, palette.divider),
        );
        ui.painter().text(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            palette.text_secondary,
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

fn icon_letter(name: &str) -> String {
    name.chars()
        .next()
        .unwrap_or('应')
        .to_uppercase()
        .to_string()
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

fn apply_style(ctx: &egui::Context, palette: &ThemePalette) {
    let row_style = settings_row_style();
    apply_palette_to_egui(ctx, palette, row_style.input_rounding);
}

fn install_cjk_font(ctx: &egui::Context) {
    let Some(font_path) = find_cjk_font() else {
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
