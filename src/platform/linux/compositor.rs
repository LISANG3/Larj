use std::process::Command;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::config::{CompositorIntegration, Settings, WindowPlacement};
use crate::layout::launcher_window_dimensions;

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
    pub action: &'static str,
    pub arg: String,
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
    let Ok(output) = Command::new("hyprctl")
        .args(["activewindow", "-j"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let Ok(raw) = String::from_utf8(output.stdout) else {
        return false;
    };
    parse_active_window_is_panel(&raw).unwrap_or(false)
}

pub fn read_startup_cursor_pos() -> Option<CursorPos> {
    read_hyprland_cursor_pos().ok()
}

pub fn try_apply_startup_placement(settings: &Settings, startup_cursor: Option<CursorPos>) {
    if !should_try_hyprland_placement(settings) {
        return;
    }

    let settings = settings.clone();
    thread::spawn(move || {
        let mut last_error = None;
        for delay in startup_placement_retry_delays() {
            thread::sleep(delay);
            match apply_hyprland_startup_placement(&settings, startup_cursor) {
                Ok(()) => return,
                Err(err) => last_error = Some(err),
            }
        }
        if let Some(err) = last_error {
            tracing::warn!("Hyprland 窗口定位增强不可用，已降级：{err}");
        }
    });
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
            let _ = Command::new("hyprctl")
                .args(["dispatch", dispatch.action, &dispatch.arg])
                .output();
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
    let monitors_raw = String::from_utf8(
        Command::new("hyprctl")
            .args(["monitors", "-j"])
            .output()
            .context("读取 Hyprland 显示器列表")?
            .stdout,
    )
    .context("Hyprland 显示器列表不是 UTF-8")?;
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
        let _ = Command::new("hyprctl")
            .args(["dispatch", dispatch.action, &dispatch.arg])
            .output();
    }

    Ok(())
}

fn read_hyprland_cursor_pos() -> Result<CursorPos> {
    let cursor_raw = String::from_utf8(
        Command::new("hyprctl")
            .args(["cursorpos", "-j"])
            .output()
            .context("读取 Hyprland 鼠标位置")?
            .stdout,
    )
    .context("Hyprland 鼠标位置不是 UTF-8")?;
    parse_cursor_pos(&cursor_raw)
}

fn hyprctl_available() -> Result<bool> {
    Ok(Command::new("hyprctl")
        .arg("version")
        .output()
        .context("运行 hyprctl version")?
        .status
        .success())
}

pub fn settings_resize_dispatches(settings: &Settings) -> Vec<HyprlandDispatch> {
    let dimensions = launcher_window_dimensions(&settings.launcher);
    vec![
        HyprlandDispatch {
            action: "setfloating",
            arg: "class:larj-rust".to_string(),
        },
        HyprlandDispatch {
            action: "resizewindowpixel",
            arg: format!(
                "exact {} {},class:larj-rust",
                dimensions.width, dimensions.height
            ),
        },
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
    dispatches.push(HyprlandDispatch {
        action: "movecursor",
        arg: format!("{} {}", cursor.x, cursor.y),
    });
    dispatches
}

fn placement_dispatches_without_cursor_restore(
    selector: &str,
    position: WindowPosition,
    width: u32,
    height: u32,
) -> Vec<HyprlandDispatch> {
    vec![
        HyprlandDispatch {
            action: "setfloating",
            arg: selector.to_string(),
        },
        HyprlandDispatch {
            action: "resizewindowpixel",
            arg: format!("exact {width} {height},{selector}"),
        },
        HyprlandDispatch {
            action: "movewindowpixel",
            arg: format!("exact {} {},{selector}", position.x, position.y),
        },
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
            item.action == "resizewindowpixel" && item.arg == "exact 326 238,class:larj-rust"
        }));
    }

    #[test]
    fn settings_resize_dispatches_use_launcher_layout_without_moving_window() {
        let mut settings = Settings::default();
        settings.launcher.columns = 4;
        settings.launcher.rows = 2;

        let dispatches = settings_resize_dispatches(&settings);

        assert!(dispatches.iter().any(|item| {
            item.action == "resizewindowpixel" && item.arg == "exact 405 238,class:larj-rust"
        }));
        assert!(!dispatches
            .iter()
            .any(|item| item.action == "movewindowpixel"));
    }
}
