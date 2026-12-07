use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::config::{CompositorIntegration, Settings, WindowPlacement};
use crate::layout::launcher_window_dimensions;
use crate::layout::WindowDimensions;

const DISPATCH_SYNTAX_UNKNOWN: u8 = 0;
const DISPATCH_SYNTAX_LUA: u8 = 1;
const DISPATCH_SYNTAX_LEGACY: u8 = 2;

const ACTIVE_WINDOW_CACHE_TTL: Duration = Duration::from_millis(40);
const SOCKET_IO_TIMEOUT: Duration = Duration::from_millis(250);

static DISPATCH_SYNTAX: AtomicU8 = AtomicU8::new(DISPATCH_SYNTAX_UNKNOWN);
static LAYOUT_GENERATION: AtomicU64 = AtomicU64::new(0);
static ACTIVE_WINDOW_CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct CursorPos {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct MonitorGeometry {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct ActiveWindow {
    class: Option<String>,
    #[serde(rename = "initialClass")]
    initial_class: Option<String>,
    title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyprlandDispatch {
    /// Hyprland 0.57+ 的 Lua 形式（hl.dsp.*）；hyprctl dispatch 会把参数
    /// 交给 Lua 求值，传统 dispatcher 字符串在新版直接报语法错误。
    pub lua: String,
    /// 旧版 Hyprland 的传统 dispatcher 调用。
    pub action: &'static str,
    pub arg: String,
}

impl HyprlandDispatch {
    pub fn new(lua: String, action: &'static str, arg: String) -> Self {
        Self { lua, action, arg }
    }
}

/// Lua 字符串字面量转义（命令里常见 shell_words 的单引号）。
pub fn lua_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// 执行一条 Hyprland dispatch：优先使用已缓存的语法模式（Lua / 传统），
/// 首次调用时自动探测并缓存，避免每次都多执行一次注定失败的子进程。
pub fn run_hyprland_dispatch(dispatch: &HyprlandDispatch) -> bool {
    match DISPATCH_SYNTAX.load(Ordering::Relaxed) {
        DISPATCH_SYNTAX_LEGACY => {
            if run_legacy_dispatch(dispatch) {
                return true;
            }
            if run_lua_dispatch(dispatch) {
                DISPATCH_SYNTAX.store(DISPATCH_SYNTAX_LUA, Ordering::Relaxed);
                return true;
            }
            false
        }
        DISPATCH_SYNTAX_LUA => {
            if run_lua_dispatch(dispatch) {
                return true;
            }
            if run_legacy_dispatch(dispatch) {
                DISPATCH_SYNTAX.store(DISPATCH_SYNTAX_LEGACY, Ordering::Relaxed);
                return true;
            }
            false
        }
        _ => {
            if run_lua_dispatch(dispatch) {
                DISPATCH_SYNTAX.store(DISPATCH_SYNTAX_LUA, Ordering::Relaxed);
                return true;
            }
            if run_legacy_dispatch(dispatch) {
                DISPATCH_SYNTAX.store(DISPATCH_SYNTAX_LEGACY, Ordering::Relaxed);
                return true;
            }
            false
        }
    }
}

fn run_lua_dispatch(dispatch: &HyprlandDispatch) -> bool {
    Command::new("hyprctl")
        .args(["dispatch", &dispatch.lua])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn run_legacy_dispatch(dispatch: &HyprlandDispatch) -> bool {
    Command::new("hyprctl")
        .args(["dispatch", dispatch.action, &dispatch.arg])
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn hyprland_socket_paths() -> Vec<PathBuf> {
    let Some(signature) = env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|v| !v.is_empty())
    else {
        return Vec::new();
    };
    let mut paths = Vec::with_capacity(2);
    if let Some(runtime_dir) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        paths.push(
            PathBuf::from(runtime_dir)
                .join("hypr")
                .join(&signature)
                .join(".socket.sock"),
        );
    }
    paths.push(
        PathBuf::from("/tmp/hypr")
            .join(&signature)
            .join(".socket.sock"),
    );
    paths
}

fn query_hyprland_socket(request: &str) -> Option<String> {
    for path in hyprland_socket_paths() {
        let Ok(mut stream) = UnixStream::connect(&path) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
        if stream.write_all(request.as_bytes()).is_err() {
            continue;
        }
        let mut response = String::new();
        if stream.read_to_string(&mut response).is_ok() && !response.trim().is_empty() {
            return Some(response);
        }
    }
    None
}

/// 优先直连 Hyprland IPC socket 查询 JSON（零 fork/exec），不可用时自动降级到 `hyprctl`。
pub fn hyprland_json_query(command: &str) -> Option<String> {
    if let Some(raw) = query_hyprland_socket(&format!("j/{command}")) {
        return Some(raw);
    }
    let output = Command::new("hyprctl").args([command, "-j"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

pub fn parse_cursor_pos(raw: &str) -> Result<CursorPos> {
    serde_json::from_str(raw).context("解析 Hyprland 鼠标位置")
}

pub fn parse_monitors(raw: &str) -> Result<Vec<MonitorGeometry>> {
    serde_json::from_str(raw).context("解析 Hyprland 显示器列表")
}

pub fn parse_active_window_is_panel(raw: &str) -> Result<bool> {
    let window: ActiveWindow = serde_json::from_str(raw).context("解析 Hyprland 活动窗口")?;
    Ok(is_panel_window_id(window.class.as_deref())
        || is_panel_window_id(window.initial_class.as_deref())
        || window.title.as_deref() == Some("Larj Rust"))
}

pub fn panel_is_active_window() -> bool {
    let cache = ACTIVE_WINDOW_CACHE.get_or_init(|| Mutex::new(None));
    let now = Instant::now();
    if let Ok(guard) = cache.lock() {
        if let Some((timestamp, active)) = *guard {
            if now.duration_since(timestamp) < ACTIVE_WINDOW_CACHE_TTL {
                return active;
            }
        }
    }

    let active = hyprland_json_query("activewindow")
        .and_then(|raw| parse_active_window_is_panel(&raw).ok())
        .unwrap_or(false);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((now, active));
    }
    active
}

pub fn read_startup_cursor_pos() -> Option<CursorPos> {
    read_hyprland_cursor_pos().ok()
}

pub fn try_apply_startup_placement(settings: &Settings, startup_cursor: Option<CursorPos>) {
    if !should_try_hyprland_placement(settings) {
        return;
    }

    let generation = LAYOUT_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let settings = settings.clone();
    thread::spawn(move || {
        // daemon 预映射路径窗口即刻就位；直接 spawn 的回退路径窗口映射较慢，
        // dispatch 在窗口出现前是空操作，因此轮询到窗口出现后再定位。
        let mut mapped = false;
        for _ in 0..60 {
            if LAYOUT_GENERATION.load(Ordering::Acquire) != generation {
                return;
            }
            if panel_window_mapped() {
                mapped = true;
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        if !mapped {
            tracing::warn!("未检测到面板窗口，跳过 Hyprland 定位增强");
            return;
        }
        tracing::info!("面板窗口已映射，应用 Hyprland 定位增强");

        let mut last_error = None;
        for delay in startup_placement_retry_delays() {
            if LAYOUT_GENERATION.load(Ordering::Acquire) != generation {
                return;
            }
            match apply_hyprland_startup_placement(&settings, startup_cursor) {
                Ok(()) => return,
                Err(err) => last_error = Some(err),
            }
            thread::sleep(delay);
        }
        if let Some(err) = last_error {
            tracing::warn!("Hyprland 窗口定位增强不可用，已降级：{err}");
        }
    });
}

fn panel_window_size() -> Option<(i32, i32)> {
    #[derive(serde::Deserialize)]
    struct ClientInfo {
        class: Option<String>,
        size: Option<[i32; 2]>,
    }

    let raw = hyprland_json_query("clients")?;
    serde_json::from_str::<Vec<ClientInfo>>(&raw)
        .ok()?
        .into_iter()
        .find(|client| client.class.as_deref() == Some("larj-rust"))
        .and_then(|client| client.size)
        .map(|[w, h]| (w, h))
}

fn panel_window_mapped() -> bool {
    panel_window_size().is_some()
}

pub fn try_apply_live_layout(settings: &Settings) {
    if !should_use_hyprland(settings) {
        return;
    }

    let settings = settings.clone();
    thread::spawn(move || {
        if let Err(err) = apply_hyprland_live_layout(&settings) {
            tracing::warn!("Hyprland 窗口布局更新不可用，已降级：{err}");
        }
    });
}

/// 面板视图切换后的窗口尺寸调整。Hyprland 下必须走 compositor dispatch：
/// Wayland 客户端自调尺寸（InnerSize）会被组合器改写，无法收敛。
/// 递增 `LAYOUT_GENERATION` 会立刻取消尚未完成的启动定位/旧 resize 线程，
/// 且尺寸到位后立即提前退出，避免无意义的重复调度。
pub fn try_apply_view_resize(settings: &Settings, dimensions: WindowDimensions) -> bool {
    if !should_use_hyprland(settings) {
        return false;
    }

    let generation = LAYOUT_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    tracing::info!(
        "视图尺寸调整（Hyprland dispatch）：{}x{}",
        dimensions.width,
        dimensions.height
    );
    thread::spawn(move || {
        let dispatch = view_resize_dispatch(dimensions);
        let retry_delays = [
            Duration::from_millis(35),
            Duration::from_millis(75),
            Duration::from_millis(140),
        ];
        for (attempt, delay) in retry_delays
            .iter()
            .copied()
            .chain(std::iter::once(Duration::ZERO))
            .enumerate()
        {
            if LAYOUT_GENERATION.load(Ordering::Acquire) != generation {
                return;
            }
            let _ = run_hyprland_dispatch(&dispatch);
            if attempt > 0
                && panel_window_size()
                    .is_some_and(|(w, h)| w == dimensions.width as i32 && h == dimensions.height as i32)
            {
                return;
            }
            if !delay.is_zero() {
                thread::sleep(delay);
                if panel_window_size()
                    .is_some_and(|(w, h)| w == dimensions.width as i32 && h == dimensions.height as i32)
                {
                    return;
                }
            }
        }
    });
    true
}

fn view_resize_dispatch(dimensions: WindowDimensions) -> HyprlandDispatch {
    HyprlandDispatch::new(
        format!(
            "hl.dsp.window.resize({{ window = 'class:larj-rust', x = {}, y = {} }})",
            dimensions.width, dimensions.height
        ),
        "resizewindowpixel",
        format!(
            "exact {} {},class:larj-rust",
            dimensions.width, dimensions.height
        ),
    )
}

fn should_use_hyprland(settings: &Settings) -> bool {
    matches!(
        settings.window.compositor_integration,
        CompositorIntegration::Auto | CompositorIntegration::Hyprland
    )
}

fn should_try_hyprland_placement(settings: &Settings) -> bool {
    should_use_hyprland(settings)
}

fn is_panel_window_id(value: Option<&str>) -> bool {
    value == Some("larj-rust")
}

fn apply_hyprland_startup_placement(
    settings: &Settings,
    startup_cursor: Option<CursorPos>,
) -> Result<()> {
    if matches!(
        settings.window.placement,
        WindowPlacement::Auto | WindowPlacement::Mouse
    ) {
        apply_hyprland_placement(settings, startup_cursor)
    } else {
        apply_hyprland_live_layout(settings)
    }
}

fn startup_placement_retry_delays() -> [Duration; 5] {
    [
        Duration::from_millis(80),
        Duration::from_millis(120),
        Duration::from_millis(180),
        Duration::from_millis(260),
        Duration::from_millis(360),
    ]
}

fn apply_hyprland_live_layout(settings: &Settings) -> Result<()> {
    if matches!(
        settings.window.placement,
        WindowPlacement::Auto | WindowPlacement::Mouse
    ) {
        apply_hyprland_placement(settings, None)
    } else {
        if !hyprctl_available()? {
            return Ok(());
        }

        for dispatch in settings_resize_dispatches(settings) {
            let _ = run_hyprland_dispatch(&dispatch);
        }
        Ok(())
    }
}

fn apply_hyprland_placement(settings: &Settings, cursor_override: Option<CursorPos>) -> Result<()> {
    if !hyprctl_available()? {
        return Ok(());
    }

    let cursor = match cursor_override {
        Some(cursor) => cursor,
        None => read_hyprland_cursor_pos()?,
    };
    let monitors_raw =
        hyprland_json_query("monitors").context("读取 Hyprland 显示器列表")?;
    let monitors = parse_monitors(&monitors_raw)?;
    let dimensions = launcher_window_dimensions(&settings.launcher);
    let position = target_position(
        cursor,
        &monitors,
        dimensions.width as i32,
        dimensions.height as i32,
    )
    .context("计算 Hyprland 窗口位置")?;

    // Hyprland rules are best-effort. The UI must remain usable if these
    // commands are ignored because the window is not mapped yet.
    for dispatch in settings_placement_dispatches(settings, position, cursor) {
        let _ = run_hyprland_dispatch(&dispatch);
    }

    Ok(())
}

fn read_hyprland_cursor_pos() -> Result<CursorPos> {
    let cursor_raw =
        hyprland_json_query("cursorpos").context("读取 Hyprland 鼠标位置")?;
    parse_cursor_pos(&cursor_raw)
}

fn hyprctl_available() -> Result<bool> {
    if !hyprland_socket_paths().is_empty() && query_hyprland_socket("version").is_some() {
        return Ok(true);
    }
    Ok(Command::new("hyprctl")
        .arg("version")
        .output()
        .context("运行 hyprctl version")?
        .status
        .success())
}

pub fn settings_resize_dispatches(settings: &Settings) -> Vec<HyprlandDispatch> {
    let dimensions = launcher_window_dimensions(&settings.launcher);
    let resize = view_resize_dispatch(dimensions);
    vec![
        HyprlandDispatch::new(
            "hl.dsp.window.float({ window = 'class:larj-rust', action = 'enable' })".to_string(),
            "setfloating",
            "class:larj-rust".to_string(),
        ),
        resize,
    ]
}

pub fn settings_placement_dispatches(
    settings: &Settings,
    position: WindowPosition,
    cursor: CursorPos,
) -> Vec<HyprlandDispatch> {
    let dimensions = launcher_window_dimensions(&settings.launcher);
    placement_dispatches_with_cursor_restore(
        "class:larj-rust",
        position,
        cursor,
        dimensions.width,
        dimensions.height,
    )
}

pub fn placement_dispatches(
    selector: &str,
    position: WindowPosition,
    width: u32,
    height: u32,
) -> Vec<HyprlandDispatch> {
    placement_dispatches_without_cursor_restore(selector, position, width, height)
}

pub fn placement_dispatches_with_cursor_restore(
    selector: &str,
    position: WindowPosition,
    cursor: CursorPos,
    width: u32,
    height: u32,
) -> Vec<HyprlandDispatch> {
    let mut dispatches =
        placement_dispatches_without_cursor_restore(selector, position, width, height);
    dispatches.push(HyprlandDispatch::new(
        format!(
            "hl.dsp.cursor.move({{ x = {}, y = {} }})",
            cursor.x, cursor.y
        ),
        "movecursor",
        format!("{} {}", cursor.x, cursor.y),
    ));
    dispatches
}

fn placement_dispatches_without_cursor_restore(
    selector: &str,
    position: WindowPosition,
    width: u32,
    height: u32,
) -> Vec<HyprlandDispatch> {
    let lua_selector = lua_quote(selector);
    vec![
        HyprlandDispatch::new(
            format!(
                "hl.dsp.window.float({{ window = {lua_selector}, action = 'enable' }})"
            ),
            "setfloating",
            selector.to_string(),
        ),
        HyprlandDispatch::new(
            format!(
                "hl.dsp.window.resize({{ window = {lua_selector}, x = {width}, y = {height} }})"
            ),
            "resizewindowpixel",
            format!("exact {width} {height},{selector}"),
        ),
        HyprlandDispatch::new(
            format!(
                "hl.dsp.window.move({{ window = {lua_selector}, x = {}, y = {} }})",
                position.x, position.y
            ),
            "movewindowpixel",
            format!("exact {} {},{selector}", position.x, position.y),
        ),
    ]
}

pub fn target_position(
    cursor: CursorPos,
    monitors: &[MonitorGeometry],
    window_width: i32,
    window_height: i32,
) -> Option<WindowPosition> {
    let monitor = monitors
        .iter()
        .find(|monitor| {
            cursor.x >= monitor.x
                && cursor.x < monitor.x + monitor.width
                && cursor.y >= monitor.y
                && cursor.y < monitor.y + monitor.height
        })
        .or_else(|| monitors.first())?;

    let margin = 18;
    let preferred_x = cursor.x - margin;
    let preferred_y = cursor.y - window_height / 2;
    let min_x = monitor.x + margin;
    let min_y = monitor.y + margin;
    let max_x = monitor.x + monitor.width - window_width - margin;
    let max_y = monitor.y + monitor.height - window_height - margin;

    Some(WindowPosition {
        x: preferred_x.clamp(min_x, max_x.max(min_x)),
        y: preferred_y.clamp(min_y, max_y.max(min_y)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hyprland_cursor_position() {
        let cursor = parse_cursor_pos(r#"{"x":2366,"y":842}"#).unwrap();
        assert_eq!(cursor.x, 2366);
        assert_eq!(cursor.y, 842);
    }

    #[test]
    fn parses_hyprland_monitors() {
        let monitors = parse_monitors(r#"[{"x":1920,"y":0,"width":1920,"height":1080}]"#).unwrap();
        assert_eq!(monitors[0].x, 1920);
        assert_eq!(monitors[0].width, 1920);
        assert_eq!(monitors[0].height, 1080);
    }

    #[test]
    fn parses_active_window_as_panel_by_class_or_title() {
        assert!(parse_active_window_is_panel(
            r#"{"class":"larj-rust","initialClass":"larj-rust","title":"Larj Rust"}"#
        )
        .unwrap());
        assert!(parse_active_window_is_panel(
            r#"{"class":"dev.larj.Panel","initialClass":"app","title":"Larj Rust"}"#
        )
        .unwrap());
    }

    #[test]
    fn parses_active_window_as_external_window() {
        assert!(!parse_active_window_is_panel(
            r#"{"class":"kitty","initialClass":"kitty","title":"Larj-rust"}"#
        )
        .unwrap());
    }

    #[test]
    fn places_window_near_cursor_within_current_monitor() {
        let cursor = CursorPos { x: 2366, y: 842 };
        let monitors = vec![MonitorGeometry {
            x: 1920,
            y: 0,
            width: 1920,
            height: 1080,
        }];

        let position = target_position(cursor, &monitors, 600, 400).unwrap();

        assert!(position.x >= 1920);
        assert!(position.y >= 0);
        assert!(position.x + 600 <= 3840);
        assert!(position.y + 400 <= 1080);
    }

    #[test]
    fn mouse_placement_keeps_cursor_inside_window_when_space_allows() {
        let cursor = CursorPos { x: 1200, y: 620 };
        let monitors = vec![MonitorGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        }];

        let position = target_position(cursor, &monitors, 326, 402).unwrap();

        assert!(cursor.x >= position.x);
        assert!(cursor.x < position.x + 326);
        assert!(cursor.y >= position.y);
        assert!(cursor.y < position.y + 402);
    }

    #[test]
    fn placement_dispatches_set_floating_instead_of_toggling() {
        let dispatches =
            placement_dispatches("class:larj-rust", WindowPosition { x: 20, y: 30 }, 600, 400);

        assert!(dispatches.iter().any(|item| item.action == "setfloating"));
        assert!(!dispatches
            .iter()
            .any(|item| item.action == "togglefloating"));
    }

    #[test]
    fn placement_dispatches_restore_cursor_without_focusing_window() {
        let dispatches = placement_dispatches_with_cursor_restore(
            "class:larj-rust",
            WindowPosition { x: 20, y: 30 },
            CursorPos { x: 1200, y: 800 },
            600,
            400,
        );

        assert!(!dispatches.iter().any(|item| item.action == "focuswindow"));
        let restore = dispatches.last().unwrap();
        assert_eq!(restore.action, "movecursor");
        assert_eq!(restore.arg, "1200 800");
    }

    #[test]
    fn settings_placement_dispatches_use_launcher_layout_dimensions() {
        let mut settings = Settings::default();
        settings.launcher.columns = 3;
        settings.launcher.rows = 2;

        let dispatches = settings_placement_dispatches(
            &settings,
            WindowPosition { x: 20, y: 30 },
            CursorPos { x: 1200, y: 800 },
        );

        assert!(dispatches.iter().any(|item| {
            item.action == "resizewindowpixel" && item.arg == "exact 356 260,class:larj-rust"
        }));
    }

    #[test]
    fn settings_resize_dispatches_use_launcher_layout_without_moving_window() {
        let mut settings = Settings::default();
        settings.launcher.columns = 4;
        settings.launcher.rows = 2;

        let dispatches = settings_resize_dispatches(&settings);

        assert!(dispatches.iter().any(|item| {
            item.action == "resizewindowpixel" && item.arg == "exact 444 260,class:larj-rust"
        }));
        assert!(!dispatches
            .iter()
            .any(|item| item.action == "movewindowpixel"));
    }
}

