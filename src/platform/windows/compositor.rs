use crate::config::Settings;
use crate::layout::WindowDimensions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPos {
    pub x: i32,
    pub y: i32,
}

pub fn read_startup_cursor_pos() -> Option<CursorPos> {
    None
}

pub fn try_apply_startup_placement(_settings: &Settings, _startup_cursor: Option<CursorPos>) {}

pub fn try_apply_live_layout(_settings: &Settings) {}

pub fn try_apply_view_resize(_settings: &Settings, _dimensions: WindowDimensions) -> bool {
    false
}

pub fn panel_is_active_window() -> bool {
    false
}
