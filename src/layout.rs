use crate::config::LauncherSettings;

pub const MIN_LAUNCHER_COLUMNS: usize = 3;
pub const MAX_LAUNCHER_COLUMNS: usize = 8;
pub const MIN_LAUNCHER_ROWS: usize = 1;
pub const MAX_LAUNCHER_ROWS: usize = 6;

pub const LAUNCHER_TILE_WIDTH: u32 = 91;
pub const LAUNCHER_CARD_HEIGHT: u32 = 76;
pub const LAUNCHER_HORIZONTAL_SPACING: u32 = 4;
pub const LAUNCHER_VERTICAL_SPACING: u32 = 6;
pub const WINDOW_HORIZONTAL_CHROME: u32 = 29;
pub const WINDOW_VERTICAL_CHROME: u32 = 80;
pub const MIN_WINDOW_WIDTH: u32 = 326;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowDimensions {
    pub width: u32,
    pub height: u32,
}

pub fn normalized_launcher_columns(columns: usize) -> usize {
    columns.clamp(MIN_LAUNCHER_COLUMNS, MAX_LAUNCHER_COLUMNS)
}

pub fn normalized_launcher_rows(rows: usize) -> usize {
    rows.clamp(MIN_LAUNCHER_ROWS, MAX_LAUNCHER_ROWS)
}

pub fn launcher_window_dimensions(settings: &LauncherSettings) -> WindowDimensions {
    let columns = normalized_launcher_columns(settings.columns) as u32;
    let rows = normalized_launcher_rows(settings.rows) as u32;
    let width = WINDOW_HORIZONTAL_CHROME
        + columns * LAUNCHER_TILE_WIDTH
        + columns.saturating_sub(1) * LAUNCHER_HORIZONTAL_SPACING;
    let grid_height =
        rows * LAUNCHER_CARD_HEIGHT + rows.saturating_sub(1) * LAUNCHER_VERTICAL_SPACING;

    WindowDimensions {
        width: width.max(MIN_WINDOW_WIDTH),
        height: WINDOW_VERTICAL_CHROME + grid_height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_launcher_grid_maps_to_window_dimensions() {
        let dimensions = launcher_window_dimensions(&LauncherSettings::default());

        assert_eq!(
            dimensions,
            WindowDimensions {
                width: 500,
                height: 320
            }
        );
    }

    #[test]
    fn launcher_grid_dimensions_are_clamped_to_supported_range() {
        let dimensions = launcher_window_dimensions(&LauncherSettings {
            columns: 1,
            rows: 99,
        });

        assert_eq!(
            dimensions,
            WindowDimensions {
                width: MIN_WINDOW_WIDTH,
                height: WINDOW_VERTICAL_CHROME
                    + MAX_LAUNCHER_ROWS as u32 * LAUNCHER_CARD_HEIGHT
                    + (MAX_LAUNCHER_ROWS as u32 - 1) * LAUNCHER_VERTICAL_SPACING
            }
        );
    }
}
