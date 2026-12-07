use std::path::Path;

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, Vec2};

use crate::config::{AccentColor, ThemePreset};
use crate::theme::{with_alpha, ThemePalette};

pub fn paint_search_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let ring_center = egui::pos2(center.x - radius * 0.18, center.y - radius * 0.18);
    let r = radius * 0.62;
    painter.circle_stroke(ring_center, r, Stroke::new(1.6, color));
    let handle_start = egui::pos2(ring_center.x + r * 0.72, ring_center.y + r * 0.72);
    let handle_end = egui::pos2(center.x + radius * 0.85, center.y + radius * 0.85);
    painter.line_segment([handle_start, handle_end], Stroke::new(1.8, color));
}

pub fn paint_clipboard_icon(
    painter: &egui::Painter,
    rect: Rect,
    stroke_color: Color32,
    accent: Color32,
) {
    let body = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.center().y + rect.height() * 0.06),
        egui::vec2(rect.width() * 0.62, rect.height() * 0.72),
    );
    painter.rect(
        body,
        Rounding::same(3.5),
        with_alpha(accent, 22),
        Stroke::new(1.5, stroke_color),
    );
    let clip = Rect::from_center_size(
        egui::pos2(body.center().x, body.top()),
        egui::vec2(body.width() * 0.52, body.height() * 0.22),
    );
    painter.rect(clip, Rounding::same(2.0), accent, Stroke::NONE);
    let line_left = body.left() + body.width() * 0.22;
    let line_right = body.right() - body.width() * 0.22;
    let line1_y = body.center().y - body.height() * 0.04;
    let line2_y = body.center().y + body.height() * 0.20;
    painter.line_segment(
        [
            egui::pos2(line_left, line1_y),
            egui::pos2(line_right, line1_y),
        ],
        Stroke::new(1.4, stroke_color),
    );
    painter.line_segment(
        [
            egui::pos2(line_left, line2_y),
            egui::pos2(line_left + (line_right - line_left) * 0.68, line2_y),
        ],
        Stroke::new(1.4, stroke_color),
    );
}

pub fn paint_settings_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let outer = radius * 0.72;
    let inner = radius * 0.34;
    painter.circle_stroke(center, outer * 0.78, Stroke::new(1.55, color));
    painter.circle_stroke(center, inner, Stroke::new(1.3, color));
    for i in 0..6 {
        let angle = (i as f32) * std::f32::consts::TAU / 6.0;
        let cos = angle.cos();
        let sin = angle.sin();
        let p0 = egui::pos2(center.x + cos * outer * 0.75, center.y + sin * outer * 0.75);
        let p1 = egui::pos2(
            center.x + cos * (outer * 1.12),
            center.y + sin * (outer * 1.12),
        );
        painter.line_segment([p0, p1], Stroke::new(1.8, color));
    }
}

pub fn paint_back_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let half = size * 0.36;
    let tip = egui::pos2(center.x - half * 0.75, center.y);
    let top = egui::pos2(center.x + half * 0.25, center.y - half);
    let bottom = egui::pos2(center.x + half * 0.25, center.y + half);
    painter.line_segment([top, tip], Stroke::new(1.8, color));
    painter.line_segment([tip, bottom], Stroke::new(1.8, color));
    painter.line_segment(
        [tip, egui::pos2(center.x + half * 1.05, center.y)],
        Stroke::new(1.7, color),
    );
}

pub fn paint_refresh_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let r = radius * 0.72;
    let segments = 14;
    let start_angle = -std::f32::consts::FRAC_PI_4;
    let sweep = std::f32::consts::TAU * 0.76;
    let mut prev = egui::pos2(
        center.x + r * start_angle.cos(),
        center.y + r * start_angle.sin(),
    );
    for step in 1..=segments {
        let t = step as f32 / segments as f32;
        let angle = start_angle + sweep * t;
        let next = egui::pos2(center.x + r * angle.cos(), center.y + r * angle.sin());
        painter.line_segment([prev, next], Stroke::new(1.55, color));
        prev = next;
    }
    let arrow_tip = egui::pos2(
        center.x + r * start_angle.cos(),
        center.y + r * start_angle.sin(),
    );
    painter.line_segment(
        [arrow_tip, egui::pos2(arrow_tip.x - 4.0, arrow_tip.y - 0.5)],
        Stroke::new(1.55, color),
    );
    painter.line_segment(
        [arrow_tip, egui::pos2(arrow_tip.x - 0.5, arrow_tip.y - 4.0)],
        Stroke::new(1.55, color),
    );
}

pub fn paint_plus_icon(painter: &egui::Painter, center: Pos2, half_len: f32, color: Color32) {
    painter.line_segment(
        [
            egui::pos2(center.x - half_len, center.y),
            egui::pos2(center.x + half_len, center.y),
        ],
        Stroke::new(1.9, color),
    );
    painter.line_segment(
        [
            egui::pos2(center.x, center.y - half_len),
            egui::pos2(center.x, center.y + half_len),
        ],
        Stroke::new(1.9, color),
    );
}

pub fn paint_folder_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_min_max(
        egui::pos2(rect.left() + 2.0, rect.top() + rect.height() * 0.28),
        egui::pos2(rect.right() - 2.0, rect.bottom() - 2.5),
    );
    let tab = Rect::from_min_max(
        egui::pos2(rect.left() + 2.0, rect.top() + rect.height() * 0.16),
        egui::pos2(rect.left() + rect.width() * 0.48, body.top() + 3.0),
    );
    painter.rect_filled(tab, Rounding::same(2.0), color);
    painter.rect_filled(body, Rounding::same(2.5), color);
}

pub fn paint_copy_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let front = Rect::from_min_size(
        egui::pos2(rect.left() + 4.5, rect.top() + 4.5),
        egui::vec2(rect.width() - 6.5, rect.height() - 6.5),
    );
    let back = Rect::from_min_size(
        egui::pos2(rect.left() + 2.0, rect.top() + 2.0),
        egui::vec2(rect.width() - 6.5, rect.height() - 6.5),
    );
    painter.rect_stroke(
        back,
        Rounding::same(2.0),
        Stroke::new(1.3, with_alpha(color, 150)),
    );
    painter.rect_stroke(front, Rounding::same(2.0), Stroke::new(1.4, color));
}

pub fn paint_trash_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let lid_y = rect.top() + rect.height() * 0.24;
    painter.line_segment(
        [
            egui::pos2(rect.left() + 1.5, lid_y),
            egui::pos2(rect.right() - 1.5, lid_y),
        ],
        Stroke::new(1.4, color),
    );
    let handle = Rect::from_min_max(
        egui::pos2(rect.center().x - rect.width() * 0.18, rect.top() + 1.0),
        egui::pos2(rect.center().x + rect.width() * 0.18, lid_y),
    );
    painter.rect_stroke(handle, Rounding::same(1.5), Stroke::new(1.3, color));
    let body = Rect::from_min_max(
        egui::pos2(rect.left() + 3.0, lid_y + 1.0),
        egui::pos2(rect.right() - 3.0, rect.bottom() - 1.5),
    );
    painter.rect_stroke(body, Rounding::same(2.0), Stroke::new(1.35, color));
}

pub fn paint_check_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let p0 = egui::pos2(center.x - size * 0.42, center.y + size * 0.02);
    let p1 = egui::pos2(center.x - size * 0.10, center.y + size * 0.34);
    let p2 = egui::pos2(center.x + size * 0.44, center.y - size * 0.30);
    painter.line_segment([p0, p1], Stroke::new(1.9, color));
    painter.line_segment([p1, p2], Stroke::new(1.9, color));
}

pub fn paint_pin_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    color: Color32,
    filled: bool,
) {
    let r = size * 0.24;
    let head_center = egui::pos2(center.x, center.y - size * 0.16);
    if filled {
        painter.circle_filled(head_center, r, color);
    } else {
        painter.circle_stroke(head_center, r, Stroke::new(1.5, color));
    }
    painter.line_segment(
        [
            egui::pos2(center.x, head_center.y + r),
            egui::pos2(center.x, center.y + size * 0.42),
        ],
        Stroke::new(1.6, color),
    );
}

pub fn paint_plugin_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.center().y + rect.height() * 0.06),
        egui::vec2(rect.width() * 0.62, rect.height() * 0.62),
    );
    painter.rect_stroke(body, Rounding::same(3.0), Stroke::new(1.55, color));
    let knob_r = rect.width() * 0.13;
    painter.circle_filled(egui::pos2(body.center().x, body.top()), knob_r, color);
    painter.circle_filled(egui::pos2(body.right(), body.center().y), knob_r, color);
}

pub fn paint_spark_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let r = radius * 0.85;
    let inner = r * 0.35;
    let pts = [
        egui::pos2(center.x, center.y - r),
        egui::pos2(center.x + inner, center.y - inner),
        egui::pos2(center.x + r, center.y),
        egui::pos2(center.x + inner, center.y + inner),
        egui::pos2(center.x, center.y + r),
        egui::pos2(center.x - inner, center.y + inner),
        egui::pos2(center.x - r, center.y),
        egui::pos2(center.x - inner, center.y - inner),
    ];
    for idx in 0..pts.len() {
        let next = pts[(idx + 1) % pts.len()];
        painter.line_segment([pts[idx], next], Stroke::new(1.4, color));
    }
}

pub fn paint_window_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = rect.shrink(1.5);
    painter.rect_stroke(body, Rounding::same(2.5), Stroke::new(1.4, color));
    let bar_y = body.top() + body.height() * 0.32;
    painter.line_segment(
        [egui::pos2(body.left(), bar_y), egui::pos2(body.right(), bar_y)],
        Stroke::new(1.3, color),
    );
}

pub fn paint_keyboard_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let body = Rect::from_center_size(
        rect.center(),
        egui::vec2(rect.width() - 2.0, rect.height() * 0.68),
    );
    painter.rect_stroke(body, Rounding::same(2.5), Stroke::new(1.4, color));
    let y1 = body.center().y - body.height() * 0.14;
    let y2 = body.center().y + body.height() * 0.18;
    painter.line_segment(
        [
            egui::pos2(body.left() + 3.5, y1),
            egui::pos2(body.right() - 3.5, y1),
        ],
        Stroke::new(1.3, with_alpha(color, 180)),
    );
    painter.line_segment(
        [
            egui::pos2(body.left() + 5.0, y2),
            egui::pos2(body.right() - 5.0, y2),
        ],
        Stroke::new(1.4, color),
    );
}

/// 无框幽灵图标按钮：静息态零边框零底框，悬停或激活时平滑浮现柔光底色。
pub fn icon_action_button(
    ui: &mut egui::Ui,
    id_salt: &str,
    size: Vec2,
    tooltip: &str,
    active: bool,
    palette: &ThemePalette,
    paint_glyph: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui.ctx().animate_bool_with_time(
        ui.make_persistent_id(id_salt),
        response.hovered() || active,
        0.12,
    );

    if ui.is_rect_visible(rect) {
        if hover_t > 0.01 {
            let fill = with_alpha(
                palette.accent_soft,
                (f32::from(palette.accent_soft.a()) * hover_t.max(if active { 1.0 } else { 0.0 }))
                    as u8,
            );
            ui.painter().rect_filled(rect, Rounding::same(8.5), fill);
        }
        let glyph_color = lerp_color(palette.text_secondary, palette.accent_text, hover_t);
        paint_glyph(ui.painter(), rect.shrink((size.x * 0.24).clamp(6.0, 9.0)), glyph_color);
    }

    response.on_hover_text(tooltip)
}

/// 无框柔和按钮：主按钮用主题强调色实底，次按钮用半透明柔底，零外边框。
pub fn styled_button(
    ui: &mut egui::Ui,
    id_salt: &str,
    size: [f32; 2],
    label: &str,
    primary: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size[0], size[1]), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui.ctx().animate_bool_with_time(
        ui.make_persistent_id(id_salt),
        response.hovered(),
        0.12,
    );

    if ui.is_rect_visible(rect) {
        let (fill, text_color) = if primary {
            (
                lerp_color(palette.accent, palette.accent_hover, hover_t * 0.25),
                Color32::WHITE,
            )
        } else {
            (
                lerp_color(palette.surface_elevated, palette.accent_soft, hover_t),
                lerp_color(palette.text_primary, palette.accent_text, hover_t * 0.75),
            )
        };
        ui.painter()
            .rect_filled(rect, Rounding::same(9.0), fill);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.5),
            text_color,
        );
    }

    response
}

/// 无框胶囊筛选按钮（用于搜索范围筛选、剪贴板类型筛选）。
pub fn filter_pill(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    count: Option<usize>,
    active: bool,
    palette: &ThemePalette,
) -> egui::Response {
    let text = match count {
        Some(n) => format!("{label} {n}"),
        None => label.to_string(),
    };
    let font = FontId::proportional(11.0);
    let text_w = ui.fonts(|f| f.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE).rect.width());
    let width = (text_w + 18.0).max(42.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui.ctx().animate_bool_with_time(
        ui.make_persistent_id(id_salt),
        response.hovered(),
        0.11,
    );

    if ui.is_rect_visible(rect) {
        let (fill, fg) = if active {
            (palette.accent_soft, palette.accent_text)
        } else {
            (
                lerp_color(palette.surface, palette.surface_hover, hover_t),
                lerp_color(palette.text_secondary, palette.text_primary, hover_t),
            )
        };
        ui.painter().rect_filled(rect, Rounding::same(12.0), fill);
        ui.painter()
            .text(rect.center(), egui::Align2::CENTER_CENTER, text, font, fg);
    }

    response
}

/// 在给定右侧锚点 `right_x` 处从右向左绘制一个机械键帽 + 可选右侧说明文字，返回消耗的总宽度。
pub fn paint_keycap_hint_rtl(
    ui: &egui::Ui,
    right_x: f32,
    center_y: f32,
    key_label: &str,
    caption: &str,
    palette: &ThemePalette,
) -> f32 {
    let cap_font = FontId::proportional(10.0);
    let key_font = FontId::proportional(9.5);
    let cap_w = if caption.is_empty() {
        0.0
    } else {
        ui.fonts(|f| {
            f.layout_no_wrap(caption.to_string(), cap_font.clone(), Color32::WHITE)
                .rect
                .width()
        })
    };
    let key_text_w = ui.fonts(|f| {
        f.layout_no_wrap(key_label.to_string(), key_font.clone(), Color32::WHITE)
            .rect
            .width()
    });
    let key_w = (key_text_w + 10.0).max(18.0);
    let gap = if caption.is_empty() { 0.0 } else { 4.0 };
    let total_w = key_w + gap + cap_w;

    let painter = ui.painter();
    if !caption.is_empty() {
        painter.text(
            egui::pos2(right_x, center_y),
            egui::Align2::RIGHT_CENTER,
            caption,
            cap_font,
            palette.text_muted,
        );
    }
    let key_rect = Rect::from_center_size(
        egui::pos2(right_x - cap_w - gap - key_w * 0.5, center_y),
        egui::vec2(key_w, 16.5),
    );
    painter.rect_filled(key_rect, Rounding::same(4.5), palette.keycap_bg);
    painter.text(
        key_rect.center(),
        egui::Align2::CENTER_CENTER,
        key_label,
        key_font,
        palette.text_secondary,
    );

    total_w
}

/// 内联键帽标签（用于设置页热键展示与搜索行 `↵` 提示）。
pub fn keycap_badge(ui: &mut egui::Ui, label: &str, highlight: bool, palette: &ThemePalette) {
    let font = FontId::proportional(10.5);
    let text_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE)
            .rect
            .width()
    });
    let (rect, _) = ui.allocate_exact_size(egui::vec2((text_w + 12.0).max(22.0), 20.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let (bg, fg) = if highlight {
            (palette.accent_soft, palette.accent_text)
        } else {
            (palette.keycap_bg, palette.text_secondary)
        };
        ui.painter().rect_filled(rect, Rounding::same(5.5), bg);
        ui.painter()
            .text(rect.center(), egui::Align2::CENTER_CENTER, label, font, fg);
    }
}

/// 命令栏内嵌的插件域 Scope Chip（如 `[📋 剪贴板 ×]`、`[📷 截图 ×]`）。
pub fn scope_chip(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    is_clipboard: bool,
    palette: &ThemePalette,
) -> (egui::Response, bool) {
    let font = FontId::proportional(11.5);
    let text_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE)
            .rect
            .width()
    });
    let width = (text_w + 42.0).clamp(62.0, 140.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 24.0), Sense::hover());
    let mut closed = false;

    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, Rounding::same(7.0), palette.accent_soft);
        let icon_rect = Rect::from_center_size(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            egui::vec2(12.0, 12.0),
        );
        if is_clipboard {
            paint_clipboard_icon(ui.painter(), icon_rect, palette.accent_text, palette.accent);
        } else {
            paint_plugin_icon(ui.painter(), icon_rect, palette.accent_text);
        }

        let max_text_w = (rect.width() - 38.0).max(16.0);
        let elided = elide_text_to_width(ui, label, &font, max_text_w);
        ui.painter().text(
            egui::pos2(rect.left() + 21.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            elided,
            font,
            palette.accent_text,
        );

        let close_rect = Rect::from_center_size(
            egui::pos2(rect.right() - 10.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        );
        let close_resp = ui
            .interact(
                close_rect,
                ui.make_persistent_id(format!("{id_salt}-close")),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("退出插件域 (Backspace)");
        if close_resp.clicked() {
            closed = true;
        }
        ui.painter().text(
            close_rect.center(),
            egui::Align2::CENTER_CENTER,
            "×",
            FontId::proportional(13.0),
            if close_resp.hovered() {
                palette.text_primary
            } else {
                palette.accent_text
            },
        );
    }

    (response, closed)
}

/// 可视化主题缩略预览卡片（用于设置页外观主题选择）。
pub fn theme_preview_card(
    ui: &mut egui::Ui,
    preset: ThemePreset,
    selected: bool,
    width: f32,
    palette: &ThemePalette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 72.0), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("theme-card-hover"),
        response.hovered(),
        0.12,
    );

    if ui.is_rect_visible(rect) {
        let card_bg = if selected {
            palette.accent_soft
        } else {
            lerp_color(palette.surface, palette.surface_hover, hover_t)
        };
        ui.painter()
            .rect_filled(rect, Rounding::same(11.0), card_bg);

        let (bg, sub, accent, dark) = ThemePalette::theme_preview_colors(preset);
        let swatch = Rect::from_min_max(
            egui::pos2(rect.left() + 7.0, rect.top() + 7.0),
            egui::pos2(rect.right() - 7.0, rect.top() + 45.0),
        );
        ui.painter().rect_filled(swatch, Rounding::same(7.0), bg);
        // 顶部极简搜索条缩略
        let top_bar = Rect::from_min_size(
            egui::pos2(swatch.left() + 6.0, swatch.top() + 6.0),
            egui::vec2((swatch.width() - 12.0) * 0.56, 4.5),
        );
        ui.painter().rect_filled(
            top_bar,
            Rounding::same(2.0),
            if dark {
                Color32::from_rgba_unmultiplied(255, 255, 255, 70)
            } else {
                Color32::from_rgba_unmultiplied(15, 23, 42, 42)
            },
        );
        // 底部三枚迷你磁贴缩略
        let tile_gap = 4.0;
        let tile_w = (swatch.width() - 12.0 - tile_gap * 2.0) / 3.0;
        for idx in 0..3 {
            let x = swatch.left() + 6.0 + idx as f32 * (tile_w + tile_gap);
            let mini = Rect::from_min_size(egui::pos2(x, swatch.bottom() - 18.0), egui::vec2(tile_w, 12.0));
            ui.painter().rect_filled(
                mini,
                Rounding::same(3.5),
                if idx == 0 && selected {
                    with_alpha(accent, 110)
                } else {
                    sub
                },
            );
        }

        let label = ThemePalette::theme_label(preset);
        ui.painter().text(
            egui::pos2(rect.left() + 9.0, rect.bottom() - 13.0),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.0),
            if selected {
                palette.accent_text
            } else {
                palette.text_primary
            },
        );
        if selected {
            let dot = egui::pos2(rect.right() - 12.0, rect.bottom() - 13.0);
            ui.painter().circle_filled(dot, 3.5, palette.accent);
        }
    }

    response
}

pub fn toggle_switch(
    ui: &mut egui::Ui,
    value: &mut bool,
    palette: &ThemePalette,
) -> egui::Response {
    let desired_size = egui::vec2(38.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    let how_on = ui.ctx().animate_bool_with_time(response.id, *value, 0.14);
    if ui.is_rect_visible(rect) {
        let radius = rect.height() * 0.5;
        let bg = lerp_color(palette.switch_off_bg, palette.accent, how_on);
        ui.painter()
            .rect_filled(rect, Rounding::same(radius), bg);

        let knob_radius = radius - 3.0;
        let center_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_center = egui::pos2(center_x, rect.center().y);
        ui.painter().circle_filled(
            egui::pos2(knob_center.x, knob_center.y + 0.8),
            knob_radius,
            Color32::from_black_alpha(32),
        );
        ui.painter()
            .circle_filled(knob_center, knob_radius, palette.switch_knob);
    }
    response
}

pub fn stepper_control(
    ui: &mut egui::Ui,
    id_salt: &str,
    value: &mut usize,
    min: usize,
    max: usize,
    step: usize,
    palette: &ThemePalette,
) -> bool {
    let mut changed = false;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(106.0, 28.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), palette.input_bg);
    }

    let minus_rect = Rect::from_min_size(rect.min, egui::vec2(28.0, rect.height()));
    let plus_rect = Rect::from_min_size(
        egui::pos2(rect.right() - 28.0, rect.top()),
        egui::vec2(28.0, rect.height()),
    );
    let can_dec = *value > min;
    let can_inc = *value < max;

    let minus_resp = ui.interact(
        minus_rect,
        ui.make_persistent_id(format!("{id_salt}-minus")),
        Sense::click(),
    );
    let plus_resp = ui.interact(
        plus_rect,
        ui.make_persistent_id(format!("{id_salt}-plus")),
        Sense::click(),
    );
    let minus_resp = if can_dec {
        minus_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        minus_resp
    };
    let plus_resp = if can_inc {
        plus_resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        plus_resp
    };

    if minus_resp.clicked() && can_dec {
        *value = value.saturating_sub(step).max(min);
        changed = true;
    }
    if plus_resp.clicked() && can_inc {
        *value = value.saturating_add(step).min(max);
        changed = true;
    }

    if ui.is_rect_visible(rect) {
        if can_dec && minus_resp.hovered() {
            ui.painter().rect_filled(
                minus_rect.shrink(2.0),
                Rounding::same(6.0),
                palette.surface_hover,
            );
        }
        if can_inc && plus_resp.hovered() {
            ui.painter().rect_filled(
                plus_rect.shrink(2.0),
                Rounding::same(6.0),
                palette.surface_hover,
            );
        }
        ui.painter().text(
            minus_rect.center(),
            egui::Align2::CENTER_CENTER,
            "−",
            FontId::proportional(14.0),
            if can_dec {
                palette.text_primary
            } else {
                palette.text_muted
            },
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            value.to_string(),
            FontId::proportional(12.5),
            palette.text_primary,
        );
        ui.painter().text(
            plus_rect.center(),
            egui::Align2::CENTER_CENTER,
            "+",
            FontId::proportional(14.0),
            if can_inc {
                palette.text_primary
            } else {
                palette.text_muted
            },
        );
    }

    changed
}

pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    current: &mut T,
    options: &[(T, &str)],
    width: f32,
    palette: &ThemePalette,
) -> bool {
    let mut changed = false;
    let count = options.len().max(1);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), palette.input_bg);
    }
    let item_width = (rect.width() - 4.0) / count as f32;
    for (index, (option, label)) in options.iter().enumerate() {
        let item_rect = Rect::from_min_size(
            egui::pos2(rect.left() + 2.0 + index as f32 * item_width, rect.top() + 2.0),
            egui::vec2(item_width, rect.height() - 4.0),
        );
        let resp = ui
            .interact(
                item_rect,
                ui.make_persistent_id(format!("{id_salt}-{index}")),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = *current == *option;
        if resp.clicked() && !selected {
            *current = *option;
            changed = true;
        }
        if ui.is_rect_visible(item_rect) {
            if selected {
                ui.painter()
                    .rect_filled(item_rect, Rounding::same(6.5), palette.accent_soft);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(item_rect, Rounding::same(6.5), palette.surface_hover);
            }
            ui.painter().text(
                item_rect.center(),
                egui::Align2::CENTER_CENTER,
                *label,
                FontId::proportional(11.5),
                if selected {
                    palette.accent_text
                } else {
                    palette.text_secondary
                },
            );
        }
    }
    changed
}

pub fn accent_swatch_picker(
    ui: &mut egui::Ui,
    current: &mut AccentColor,
    palette: &ThemePalette,
) -> bool {
    const ALL: [AccentColor; 6] = [
        AccentColor::Blue,
        AccentColor::Indigo,
        AccentColor::Emerald,
        AccentColor::Violet,
        AccentColor::Rose,
        AccentColor::Amber,
    ];
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for accent in ALL {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::click());
            let resp = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(ThemePalette::accent_label(accent));
            let selected = *current == accent;
            if resp.clicked() && !selected {
                *current = accent;
                changed = true;
            }
            if ui.is_rect_visible(rect) {
                let swatch = ThemePalette::accent_swatch(accent);
                if selected {
                    ui.painter()
                        .circle_stroke(rect.center(), 10.5, Stroke::new(1.8, swatch));
                } else if resp.hovered() {
                    ui.painter().circle_stroke(
                        rect.center(),
                        10.0,
                        Stroke::new(1.2, palette.divider),
                    );
                }
                ui.painter().circle_filled(rect.center(), 7.5, swatch);
                if selected {
                    paint_check_icon(ui.painter(), rect.center(), 9.0, Color32::WHITE);
                }
            }
        }
    });
    changed
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (f32::from(x) + (f32::from(y) - f32::from(x)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// 按真实渲染像素宽度裁剪单行文本，解决中英文等宽假设导致的卡片文字溢出。
pub fn elide_text_to_width(
    ui: &egui::Ui,
    text: &str,
    font_id: &FontId,
    max_width: f32,
) -> String {
    if max_width <= 8.0 {
        return String::new();
    }
    let full_width = ui.fonts(|fonts| {
        fonts
            .layout_no_wrap(text.to_string(), font_id.clone(), Color32::WHITE)
            .rect
            .width()
    });
    if full_width <= max_width {
        return text.to_string();
    }

    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        let width = ui.fonts(|fonts| {
            fonts
                .layout_no_wrap(candidate, font_id.clone(), Color32::WHITE)
                .rect
                .width()
        });
        if width <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

/// 生成带关键字高亮的 `LayoutJob`，用于搜索结果文件名与应用名命中着色。
pub fn highlighted_layout_job(
    text: &str,
    query: &str,
    font_id: FontId,
    normal_color: Color32,
    highlight_color: Color32,
    highlight_bg: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        job.append(text, 0.0, egui::TextFormat::simple(font_id, normal_color));
        return job;
    }

    let spans = find_case_insensitive_spans(text, &needle);
    if spans.is_empty() {
        job.append(text, 0.0, egui::TextFormat::simple(font_id, normal_color));
        return job;
    }

    let mut cursor = 0usize;
    for (start, end) in spans {
        if start > cursor {
            job.append(
                &text[cursor..start],
                0.0,
                egui::TextFormat::simple(font_id.clone(), normal_color),
            );
        }
        job.append(
            &text[start..end],
            0.0,
            egui::TextFormat {
                font_id: font_id.clone(),
                color: highlight_color,
                background: highlight_bg,
                ..Default::default()
            },
        );
        cursor = end;
    }
    if cursor < text.len() {
        job.append(
            &text[cursor..],
            0.0,
            egui::TextFormat::simple(font_id, normal_color),
        );
    }
    job
}

pub fn find_case_insensitive_spans(text: &str, needle_lower: &str) -> Vec<(usize, usize)> {
    if needle_lower.is_empty() {
        return Vec::new();
    }
    let needle_chars: Vec<char> = needle_lower.chars().collect();
    let text_chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i + needle_chars.len() <= text_chars.len() {
        let matched = needle_chars.iter().enumerate().all(|(offset, expected)| {
            text_chars[i + offset]
                .1
                .to_lowercase()
                .next()
                .is_some_and(|ch| ch == *expected)
        });
        if matched {
            let start = text_chars[i].0;
            let end = if i + needle_chars.len() < text_chars.len() {
                text_chars[i + needle_chars.len()].0
            } else {
                text.len()
            };
            spans.push((start, end));
            i += needle_chars.len();
        } else {
            i += 1;
        }
    }
    spans
}

/// 折叠 `$HOME` 为 `~`，并在路径过长时做中间省略以保留顶层上下文和尾段目录。
pub fn compact_display_path(path: &str, home: Option<&str>, max_chars: usize) -> String {
    let display = match home.filter(|h| !h.is_empty()) {
        Some(home) if path == home => "~".to_string(),
        Some(home) => match path.strip_prefix(home) {
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_string(),
        },
        None => path.to_string(),
    };
    let chars: Vec<char> = display.chars().collect();
    if chars.len() <= max_chars || max_chars < 10 {
        return display;
    }
    let head = max_chars / 3;
    let tail = max_chars.saturating_sub(head + 1);
    let prefix: String = chars[..head].iter().collect();
    let suffix: String = chars[chars.len() - tail..].iter().collect();
    format!("{prefix}…{suffix}")
}

/// 为搜索结果提供分类色彩徽章（文件夹 / 代码 / 文档 / 图片 / 压缩包 / 配置 / 通用）。
pub fn file_category_style(path: &str, palette: &ThemePalette) -> (bool, String, Color32, Color32) {
    let p = Path::new(path);
    let is_dir = p.is_dir();
    if is_dir {
        let base = Color32::from_rgb(245, 158, 11);
        let (bg, fg) = category_tint(base, palette.dark);
        return (true, "DIR".to_string(), bg, fg);
    }

    let ext_raw = p
        .extension()
        .and_then(|v| v.to_str())
        .filter(|v| !v.is_empty())
        .unwrap_or("FILE");
    let ext_lower = ext_raw.to_ascii_lowercase();
    let label: String = ext_raw
        .chars()
        .take(3)
        .flat_map(char::to_uppercase)
        .collect();

    let base = match ext_lower.as_str() {
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "go" | "c" | "cpp" | "h" | "java" | "sh"
        | "fish" | "zsh" | "lua" => Color32::from_rgb(59, 130, 246),
        "md" | "txt" | "pdf" | "doc" | "docx" | "org" | "rst" => Color32::from_rgb(16, 185, 129),
        "png" | "jpg" | "jpeg" | "webp" | "svg" | "ico" | "bmp" | "gif" => {
            Color32::from_rgb(168, 85, 247)
        }
        "toml" | "json" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "xml" => {
            Color32::from_rgb(14, 165, 233)
        }
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" => Color32::from_rgb(244, 63, 94),
        _ => Color32::from_rgb(100, 116, 139),
    };
    let (bg, fg) = category_tint(base, palette.dark);
    (false, label, bg, fg)
}

fn category_tint(base: Color32, dark: bool) -> (Color32, Color32) {
    if dark {
        (with_alpha(base, 42), lerp_color(base, Color32::WHITE, 0.36))
    } else {
        (
            lerp_color(Color32::WHITE, base, 0.14),
            lerp_color(base, Color32::BLACK, 0.18),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_spans_find_non_overlapping_matches() {
        let spans = find_case_insensitive_spans("Google Chrome chrome", "chrome");
        assert_eq!(spans, vec![(7, 13), (14, 20)]);
    }

    #[test]
    fn compact_display_path_folds_home_and_elides_middle() {
        assert_eq!(
            compact_display_path("/home/lis/Projects/Larj", Some("/home/lis"), 40),
            "~/Projects/Larj"
        );
        let short = compact_display_path(
            "/home/lis/very/deep/nested/directory/structure/config.toml",
            Some("/home/lis"),
            28,
        );
        assert!(short.starts_with("~/"));
        assert!(short.contains('…'));
        assert!(short.ends_with("config.toml"));
    }
}
