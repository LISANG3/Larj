use eframe::egui::{self, Color32, Rounding, Stroke};

use crate::config::{AccentColor, AppearanceSettings, ThemePreset};

pub const ALL_THEME_PRESETS: [ThemePreset; 5] = [
    ThemePreset::GlassLight,
    ThemePreset::Light,
    ThemePreset::Dark,
    ThemePreset::GlassDark,
    ThemePreset::Catppuccin,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub dark: bool,
    pub corner_radius: u8,
    pub panel_bg: Color32,
    pub panel_border: Color32,
    pub panel_inner_rim: Color32,
    pub surface: Color32,
    pub surface_elevated: Color32,
    pub surface_hover: Color32,
    pub input_bg: Color32,
    pub input_border: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_hover: Color32,
    pub accent_border: Color32,
    pub accent_text: Color32,
    pub danger: Color32,
    pub tile_hover_bg: Color32,
    pub tile_hover_border: Color32,
    pub ghost_bg: Color32,
    pub badge_bg: Color32,
    pub badge_text: Color32,
    pub keycap_bg: Color32,
    pub keycap_border: Color32,
    pub switch_off_bg: Color32,
    pub switch_knob: Color32,
    pub status_bar_bg: Color32,
}

impl ThemePalette {
    pub fn from_appearance(appearance: &AppearanceSettings) -> Self {
        let opacity = appearance.opacity.clamp(60, 100);
        let corner_radius = appearance.corner_radius.clamp(6, 20);
        let (accent, accent_dark_text) = accent_rgb(appearance.accent);

        match appearance.theme {
            ThemePreset::GlassLight => {
                let effective_opacity = opacity.min(86);
                let alpha = percent_to_alpha(effective_opacity);
                let surface_alpha =
                    percent_to_alpha(((u16::from(effective_opacity) * 70) / 100).clamp(38, 72) as u8);
                let elevated_alpha =
                    percent_to_alpha(((u16::from(effective_opacity) * 86) / 100).clamp(52, 86) as u8);
                Self {
                    dark: false,
                    corner_radius,
                    panel_bg: with_alpha(Color32::from_rgb(249, 251, 255), alpha),
                    panel_border: Color32::TRANSPARENT,
                    panel_inner_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 195),
                    surface: Color32::from_rgba_unmultiplied(255, 255, 255, surface_alpha),
                    surface_elevated: Color32::from_rgba_unmultiplied(
                        255,
                        255,
                        255,
                        elevated_alpha,
                    ),
                    surface_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                    input_bg: Color32::from_rgba_unmultiplied(15, 23, 42, 15),
                    input_border: Color32::TRANSPARENT,
                    border: Color32::TRANSPARENT,
                    divider: Color32::from_rgba_unmultiplied(15, 23, 42, 22),
                    text_primary: Color32::from_rgb(15, 23, 42),
                    text_secondary: Color32::from_rgb(71, 85, 105),
                    text_muted: Color32::from_rgb(100, 116, 139),
                    accent,
                    accent_soft: with_alpha(accent, 34),
                    accent_hover: with_alpha(accent, 48),
                    accent_border: with_alpha(accent, 110),
                    accent_text: accent_dark_text,
                    danger: Color32::from_rgb(220, 38, 38),
                    tile_hover_bg: with_alpha(accent, 28),
                    tile_hover_border: Color32::TRANSPARENT,
                    ghost_bg: Color32::from_rgba_unmultiplied(252, 253, 255, 236),
                    badge_bg: with_alpha(accent, 30),
                    badge_text: accent_dark_text,
                    keycap_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 185),
                    keycap_border: Color32::from_rgba_unmultiplied(15, 23, 42, 28),
                    switch_off_bg: Color32::from_rgba_unmultiplied(100, 116, 139, 88),
                    switch_knob: Color32::WHITE,
                    status_bar_bg: Color32::from_rgba_unmultiplied(15, 23, 42, 10),
                }
            }
            ThemePreset::Light => {
                let alpha = percent_to_alpha(opacity);
                let panel_bg = with_alpha(Color32::from_rgb(255, 255, 255), alpha);
                let translucent = opacity < 96;
                let surface = if translucent {
                    Color32::from_rgba_unmultiplied(245, 248, 252, alpha.saturating_sub(18).max(110))
                } else {
                    Color32::from_rgb(245, 248, 252)
                };
                let surface_elevated = if translucent {
                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha.saturating_add(16))
                } else {
                    Color32::from_rgb(255, 255, 255)
                };
                let input_bg = if translucent {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 14)
                } else {
                    Color32::from_rgb(241, 245, 249)
                };
                let status_bar_bg = if translucent {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 9)
                } else {
                    Color32::from_rgb(248, 250, 252)
                };
                Self {
                    dark: false,
                    corner_radius,
                    panel_bg,
                    panel_border: Color32::TRANSPARENT,
                    panel_inner_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                    surface,
                    surface_elevated,
                    surface_hover: if translucent {
                        Color32::from_rgba_unmultiplied(236, 243, 252, 210)
                    } else {
                        Color32::from_rgb(238, 244, 252)
                    },
                    input_bg,
                    input_border: Color32::TRANSPARENT,
                    border: Color32::TRANSPARENT,
                    divider: Color32::from_rgba_unmultiplied(15, 23, 42, 20),
                    text_primary: Color32::from_rgb(15, 23, 42),
                    text_secondary: Color32::from_rgb(71, 85, 105),
                    text_muted: Color32::from_rgb(132, 148, 170),
                    accent,
                    accent_soft: with_alpha(accent, 28),
                    accent_hover: with_alpha(accent, 42),
                    accent_border: with_alpha(accent, 96),
                    accent_text: accent_dark_text,
                    danger: Color32::from_rgb(209, 67, 67),
                    tile_hover_bg: with_alpha(accent, 24),
                    tile_hover_border: Color32::TRANSPARENT,
                    ghost_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 244),
                    badge_bg: with_alpha(accent, 26),
                    badge_text: accent_dark_text,
                    keycap_bg: if translucent {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 185)
                    } else {
                        Color32::from_rgb(241, 245, 250)
                    },
                    keycap_border: Color32::from_rgba_unmultiplied(15, 23, 42, 26),
                    switch_off_bg: Color32::from_rgb(203, 213, 225),
                    switch_knob: Color32::WHITE,
                    status_bar_bg,
                }
            }
            ThemePreset::Dark => {
                let alpha = percent_to_alpha(opacity);
                let base = Color32::from_rgb(20, 24, 33);
                let translucent = opacity < 96;
                Self {
                    dark: true,
                    corner_radius,
                    panel_bg: with_alpha(base, alpha),
                    panel_border: Color32::TRANSPARENT,
                    panel_inner_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                    surface: if translucent {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 16)
                    } else {
                        Color32::from_rgb(31, 38, 52)
                    },
                    surface_elevated: if translucent {
                        Color32::from_rgba_unmultiplied(38, 46, 64, alpha.saturating_add(16))
                    } else {
                        Color32::from_rgb(36, 44, 60)
                    },
                    surface_hover: if translucent {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                    } else {
                        Color32::from_rgb(43, 52, 70)
                    },
                    input_bg: if translucent {
                        Color32::from_rgba_unmultiplied(0, 0, 0, 62)
                    } else {
                        Color32::from_rgb(15, 19, 27)
                    },
                    input_border: Color32::TRANSPARENT,
                    border: Color32::TRANSPARENT,
                    divider: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    text_primary: Color32::from_rgb(236, 241, 249),
                    text_secondary: Color32::from_rgb(160, 173, 194),
                    text_muted: Color32::from_rgb(112, 126, 149),
                    accent,
                    accent_soft: with_alpha(accent, 52),
                    accent_hover: with_alpha(accent, 72),
                    accent_border: with_alpha(lighten(accent, 0.2), 140),
                    accent_text: lighten(accent, 0.35),
                    danger: Color32::from_rgb(248, 113, 113),
                    tile_hover_bg: with_alpha(accent, 42),
                    tile_hover_border: Color32::TRANSPARENT,
                    ghost_bg: Color32::from_rgba_unmultiplied(28, 34, 48, 242),
                    badge_bg: with_alpha(accent, 54),
                    badge_text: lighten(accent, 0.38),
                    keycap_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                    keycap_border: Color32::from_rgba_unmultiplied(255, 255, 255, 32),
                    switch_off_bg: Color32::from_rgb(58, 68, 88),
                    switch_knob: Color32::from_rgb(241, 245, 252),
                    status_bar_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 52),
                }
            }
            ThemePreset::GlassDark => {
                let effective_opacity = opacity.min(84);
                let alpha = percent_to_alpha(effective_opacity);
                let base = Color32::from_rgb(15, 20, 31);
                Self {
                    dark: true,
                    corner_radius,
                    panel_bg: with_alpha(base, alpha),
                    panel_border: Color32::TRANSPARENT,
                    panel_inner_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                    surface: Color32::from_rgba_unmultiplied(255, 255, 255, 17),
                    surface_elevated: Color32::from_rgba_unmultiplied(34, 44, 65, 210),
                    surface_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                    input_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 70),
                    input_border: Color32::TRANSPARENT,
                    border: Color32::TRANSPARENT,
                    divider: Color32::from_rgba_unmultiplied(165, 190, 235, 30),
                    text_primary: Color32::from_rgb(241, 245, 252),
                    text_secondary: Color32::from_rgb(180, 194, 216),
                    text_muted: Color32::from_rgb(127, 145, 173),
                    accent,
                    accent_soft: with_alpha(accent, 56),
                    accent_hover: with_alpha(accent, 76),
                    accent_border: with_alpha(lighten(accent, 0.22), 150),
                    accent_text: lighten(accent, 0.42),
                    danger: Color32::from_rgb(252, 129, 129),
                    tile_hover_bg: with_alpha(accent, 48),
                    tile_hover_border: Color32::TRANSPARENT,
                    ghost_bg: Color32::from_rgba_unmultiplied(20, 27, 42, 236),
                    badge_bg: with_alpha(accent, 54),
                    badge_text: lighten(accent, 0.42),
                    keycap_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    keycap_border: Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                    switch_off_bg: Color32::from_rgba_unmultiplied(148, 163, 184, 74),
                    switch_knob: Color32::from_rgb(248, 250, 255),
                    status_bar_bg: Color32::from_rgba_unmultiplied(6, 10, 18, 92),
                }
            }
            ThemePreset::Catppuccin => {
                let alpha = percent_to_alpha(opacity);
                let base = Color32::from_rgb(30, 30, 46); // Mocha Base
                let translucent = opacity < 96;
                let accent_mocha = match appearance.accent {
                    AccentColor::Blue => Color32::from_rgb(137, 180, 250),
                    AccentColor::Indigo => Color32::from_rgb(180, 190, 254),
                    AccentColor::Emerald => Color32::from_rgb(166, 227, 161),
                    AccentColor::Violet => Color32::from_rgb(203, 166, 247),
                    AccentColor::Rose => Color32::from_rgb(243, 139, 168),
                    AccentColor::Amber => Color32::from_rgb(249, 226, 175),
                };
                Self {
                    dark: true,
                    corner_radius,
                    panel_bg: with_alpha(base, alpha),
                    panel_border: Color32::TRANSPARENT,
                    panel_inner_rim: Color32::from_rgba_unmultiplied(205, 214, 244, 24),
                    surface: if translucent {
                        Color32::from_rgba_unmultiplied(49, 50, 68, 165)
                    } else {
                        Color32::from_rgb(44, 46, 66)
                    },
                    surface_elevated: Color32::from_rgba_unmultiplied(49, 50, 68, 225),
                    surface_hover: if translucent {
                        Color32::from_rgba_unmultiplied(69, 71, 90, 195)
                    } else {
                        Color32::from_rgb(59, 61, 82)
                    },
                    input_bg: Color32::from_rgba_unmultiplied(24, 24, 37, 190),
                    input_border: Color32::TRANSPARENT,
                    border: Color32::TRANSPARENT,
                    divider: Color32::from_rgba_unmultiplied(205, 214, 244, 22),
                    text_primary: Color32::from_rgb(205, 214, 244),
                    text_secondary: Color32::from_rgb(166, 173, 200),
                    text_muted: Color32::from_rgb(127, 132, 156),
                    accent: accent_mocha,
                    accent_soft: with_alpha(accent_mocha, 48),
                    accent_hover: with_alpha(accent_mocha, 68),
                    accent_border: with_alpha(accent_mocha, 135),
                    accent_text: accent_mocha,
                    danger: Color32::from_rgb(243, 139, 168),
                    tile_hover_bg: with_alpha(accent_mocha, 42),
                    tile_hover_border: Color32::TRANSPARENT,
                    ghost_bg: Color32::from_rgba_unmultiplied(36, 39, 58, 242),
                    badge_bg: with_alpha(accent_mocha, 50),
                    badge_text: accent_mocha,
                    keycap_bg: Color32::from_rgb(49, 50, 68),
                    keycap_border: Color32::from_rgb(88, 91, 112),
                    switch_off_bg: Color32::from_rgb(88, 91, 112),
                    switch_knob: Color32::from_rgb(205, 214, 244),
                    status_bar_bg: Color32::from_rgba_unmultiplied(24, 24, 37, 155),
                }
            }
        }
    }

    pub fn theme_label(preset: ThemePreset) -> &'static str {
        match preset {
            ThemePreset::GlassLight => "浅色毛玻璃",
            ThemePreset::Light => "浅色雅白",
            ThemePreset::Dark => "深邃暗黑",
            ThemePreset::GlassDark => "暗夜毛玻璃",
            ThemePreset::Catppuccin => "Catppuccin",
        }
    }

    /// 返回主题缩略预览卡片的（主背景、次级块色、强调条色、是否暗色）。
    pub fn theme_preview_colors(preset: ThemePreset) -> (Color32, Color32, Color32, bool) {
        match preset {
            ThemePreset::GlassLight => (
                Color32::from_rgb(235, 243, 255),
                Color32::from_rgba_unmultiplied(255, 255, 255, 215),
                Color32::from_rgb(59, 130, 246),
                false,
            ),
            ThemePreset::Light => (
                Color32::from_rgb(255, 255, 255),
                Color32::from_rgb(241, 245, 249),
                Color32::from_rgb(59, 130, 246),
                false,
            ),
            ThemePreset::Dark => (
                Color32::from_rgb(20, 24, 33),
                Color32::from_rgb(35, 43, 59),
                Color32::from_rgb(96, 165, 250),
                true,
            ),
            ThemePreset::GlassDark => (
                Color32::from_rgb(17, 24, 39),
                Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                Color32::from_rgb(129, 140, 248),
                true,
            ),
            ThemePreset::Catppuccin => (
                Color32::from_rgb(30, 30, 46),
                Color32::from_rgb(49, 50, 68),
                Color32::from_rgb(137, 180, 250),
                true,
            ),
        }
    }

    pub fn accent_swatch(accent: AccentColor) -> Color32 {
        accent_rgb(accent).0
    }

    pub fn accent_label(accent: AccentColor) -> &'static str {
        match accent {
            AccentColor::Blue => "天空蓝",
            AccentColor::Indigo => "靛蓝紫",
            AccentColor::Emerald => "翠玉绿",
            AccentColor::Violet => "紫罗兰",
            AccentColor::Rose => "玫瑰红",
            AccentColor::Amber => "琥珀橙",
        }
    }

    /// 柔和多彩徽章配色，根据名称哈希稳定分配，在浅色与深色主题下都具高可读性。
    pub fn soft_badge_colors(&self, seed: &str) -> (Color32, Color32) {
        const SEEDS: [Color32; 6] = [
            Color32::from_rgb(14, 165, 233), // sky
            Color32::from_rgb(79, 70, 229),  // indigo
            Color32::from_rgb(16, 185, 129), // emerald
            Color32::from_rgb(168, 85, 247), // purple
            Color32::from_rgb(244, 63, 94),  // rose
            Color32::from_rgb(245, 158, 11), // amber
        ];
        let index = seed
            .bytes()
            .fold(0usize, |acc, byte| acc.wrapping_add(byte as usize))
            % SEEDS.len();
        let base = SEEDS[index];
        if self.dark {
            (with_alpha(base, 48), lighten(base, 0.36))
        } else {
            (tint_over(base, Color32::WHITE, 0.14), darken(base, 0.20))
        }
    }
}

pub fn apply_palette_to_egui(ctx: &egui::Context, palette: &ThemePalette, input_rounding: f32) {
    let mut visuals = if palette.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = palette.panel_bg;
    visuals.window_fill = palette.ghost_bg;
    visuals.window_stroke = Stroke::NONE;
    visuals.window_rounding = Rounding::same(11.0);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 8.0),
        blur: 22.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if palette.dark { 120 } else { 36 }),
    };
    visuals.extreme_bg_color = palette.input_bg;
    visuals.faint_bg_color = palette.surface;
    visuals.override_text_color = Some(palette.text_primary);
    visuals.selection.bg_fill = palette.accent;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    // 全面去框：静息态控件取消生硬描边，依赖柔和底色区分层级
    visuals.widgets.noninteractive.bg_fill = palette.surface;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text_secondary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.rounding = Rounding::same(input_rounding);

    visuals.widgets.inactive.bg_fill = palette.input_bg;
    visuals.widgets.inactive.weak_bg_fill = palette.surface;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.rounding = Rounding::same(input_rounding);

    visuals.widgets.hovered.bg_fill = palette.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.surface_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.rounding = Rounding::same(input_rounding);

    visuals.widgets.active.bg_fill = palette.accent_soft;
    visuals.widgets.active.weak_bg_fill = palette.accent_soft;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, palette.accent_text);
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.rounding = Rounding::same(input_rounding);

    visuals.widgets.open.bg_fill = palette.surface_elevated;
    visuals.widgets.open.weak_bg_fill = palette.surface_elevated;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.open.bg_stroke = Stroke::NONE;
    visuals.widgets.open.rounding = Rounding::same(input_rounding);

    ctx.set_visuals(visuals);

    // 纤细浮动滚动条 + 柔和交互间距，去掉老式厚重滚动槽
    ctx.style_mut(|style| {
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 4.5,
            floating_width: 2.5,
            floating_allocated_width: 0.0,
            bar_inner_margin: 2.0,
            bar_outer_margin: 2.0,
            ..egui::style::ScrollStyle::default()
        };
        style.interaction.tooltip_delay = 0.35;
    });
}

fn accent_rgb(accent: AccentColor) -> (Color32, Color32) {
    match accent {
        AccentColor::Blue => (
            Color32::from_rgb(59, 130, 246),
            Color32::from_rgb(37, 99, 235),
        ),
        AccentColor::Indigo => (
            Color32::from_rgb(99, 102, 241),
            Color32::from_rgb(67, 56, 202),
        ),
        AccentColor::Emerald => (
            Color32::from_rgb(16, 185, 129),
            Color32::from_rgb(5, 150, 105),
        ),
        AccentColor::Violet => (
            Color32::from_rgb(139, 92, 246),
            Color32::from_rgb(109, 40, 217),
        ),
        AccentColor::Rose => (
            Color32::from_rgb(244, 63, 94),
            Color32::from_rgb(190, 18, 60),
        ),
        AccentColor::Amber => (
            Color32::from_rgb(245, 158, 11),
            Color32::from_rgb(180, 83, 9),
        ),
    }
}

fn percent_to_alpha(percent: u8) -> u8 {
    ((u16::from(percent.clamp(0, 100)) * 255 + 50) / 100) as u8
}

pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn tint_over(fg: Color32, bg: Color32, ratio: f32) -> Color32 {
    let mix = |a: u8, b: u8| -> u8 {
        (f32::from(a) * ratio + f32::from(b) * (1.0 - ratio))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

fn lighten(color: Color32, amount: f32) -> Color32 {
    tint_over(Color32::WHITE, color, amount)
}

fn darken(color: Color32, amount: f32) -> Color32 {
    tint_over(Color32::BLACK, color, amount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_light_palette_has_solid_white_panel() {
        let palette = ThemePalette::from_appearance(&AppearanceSettings::default());
        assert!(!palette.dark);
        assert_eq!(palette.panel_bg, Color32::from_rgb(255, 255, 255));
        assert_eq!(palette.panel_border, Color32::TRANSPARENT);
    }

    #[test]
    fn glass_light_palette_is_light_and_translucent() {
        let palette = ThemePalette::from_appearance(&AppearanceSettings {
            theme: ThemePreset::GlassLight,
            accent: AccentColor::Blue,
            opacity: 96,
            corner_radius: 14,
        });
        assert!(!palette.dark);
        assert!(palette.panel_bg.a() < 230);
        assert!(palette.surface.a() < 200);
        assert_eq!(palette.panel_border, Color32::TRANSPARENT);
    }

    #[test]
    fn glass_dark_palette_is_dark_and_translucent() {
        let palette = ThemePalette::from_appearance(&AppearanceSettings {
            theme: ThemePreset::GlassDark,
            accent: AccentColor::Violet,
            opacity: 96,
            corner_radius: 16,
        });
        assert!(palette.dark);
        assert!(palette.panel_bg.a() < 230);
        assert_eq!(palette.corner_radius, 16);
    }

    #[test]
    fn catppuccin_palette_respects_accent_choice() {
        let blue = ThemePalette::from_appearance(&AppearanceSettings {
            theme: ThemePreset::Catppuccin,
            accent: AccentColor::Blue,
            ..Default::default()
        });
        let rose = ThemePalette::from_appearance(&AppearanceSettings {
            theme: ThemePreset::Catppuccin,
            accent: AccentColor::Rose,
            ..Default::default()
        });
        assert_ne!(blue.accent, rose.accent);
    }

    #[test]
    fn all_theme_presets_are_borderless_across_opacity_range() {
        for preset in ALL_THEME_PRESETS {
            for opacity in [60u8, 69, 85, 100] {
                let palette = ThemePalette::from_appearance(&AppearanceSettings {
                    theme: preset,
                    accent: AccentColor::Blue,
                    opacity,
                    corner_radius: 12,
                });
                assert_eq!(palette.panel_border, Color32::TRANSPARENT);
                assert_eq!(palette.border, Color32::TRANSPARENT);
                assert_eq!(palette.input_border, Color32::TRANSPARENT);
                assert_eq!(palette.tile_hover_border, Color32::TRANSPARENT);
            }
        }
    }
}
