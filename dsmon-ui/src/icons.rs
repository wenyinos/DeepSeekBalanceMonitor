//! Vector icons and icon buttons painted with egui primitives.
//!
//! Drawn directly with `egui::Painter` so every button looks crisp across
//! Linux and Windows without relying on system symbol fonts that often turn
//! characters like `×`, `☀` or `🌙` into missing-glyph boxes.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke,
};

use crate::theme::Palette;

/// Icons used by the main window chrome and pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Overview,
    Wallet,
    Layers,
    Settings,
    Sun,
    Moon,
    Refresh,
    Export,
    Key,
    Sliders,
    Database,
    Check,
    Restore,
    Plus,
    Play,
    Trash,
    ExternalLink,
    Backup,
    Import,
    Grip,
    ArrowUp,
    ArrowDown,
}

/// Visual emphasis for labeled icon buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Secondary,
    Primary,
    Danger,
}

/// Draws `icon` centred at `center` with approximate bounding box `size`.
pub fn paint(painter: &egui::Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let s = size / 14.0;
    let stroke = Stroke::new((1.5 * s).max(1.2), color);
    let thin = Stroke::new((1.3 * s).max(1.0), color);
    let at = |x: f32, y: f32| center + egui::vec2(x * s, y * s);

    match icon {
        Icon::Overview => {
            let tile = egui::vec2(4.6 * s, 4.6 * s);
            let radius = CornerRadius::same((1.2 * s).max(1.0).round() as u8);
            for (ox, oy) in [(-3.0, -3.0), (3.0, -3.0), (-3.0, 3.0), (3.0, 3.0)] {
                painter.rect_filled(Rect::from_center_size(at(ox, oy), tile), radius, color);
            }
        }
        Icon::Wallet => {
            let body = vec![
                at(-5.2, -3.4),
                at(5.0, -3.4),
                at(5.6, -2.8),
                at(5.6, 3.6),
                at(5.0, 4.2),
                at(-5.2, 4.2),
                at(-5.8, 3.6),
                at(-5.8, -2.8),
                at(-5.2, -3.4),
            ];
            painter.add(egui::epaint::PathShape::line(body, stroke));
            painter.line_segment([at(-4.8, -3.4), at(-2.0, -5.2)], thin);
            painter.line_segment([at(-2.0, -5.2), at(3.8, -3.4)], thin);
            painter.circle_filled(at(3.1, 0.4), (1.15 * s).max(1.0), color);
        }
        Icon::Layers => {
            let r = CornerRadius::same(1);
            painter.rect_filled(Rect::from_min_max(at(-5.6, -4.4), at(1.2, -2.5)), r, color);
            painter.rect_filled(Rect::from_min_max(at(-5.6, -0.95), at(5.6, 0.95)), r, color);
            painter.rect_filled(Rect::from_min_max(at(-5.6, 2.5), at(3.4, 4.4)), r, color);
        }
        Icon::Settings => {
            painter.circle_stroke(center, 3.6 * s, stroke);
            painter.circle_stroke(center, 1.35 * s, thin);
            for step in 0..6 {
                let angle = step as f32 * std::f32::consts::TAU / 6.0;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment(
                    [
                        center + egui::vec2(cos * 3.8 * s, sin * 3.8 * s),
                        center + egui::vec2(cos * 5.9 * s, sin * 5.9 * s),
                    ],
                    Stroke::new((1.7 * s).max(1.3), color),
                );
            }
        }
        Icon::Sun => {
            painter.circle_filled(center, 2.7 * s, color);
            for step in 0..8 {
                let angle = step as f32 * std::f32::consts::TAU / 8.0;
                let (sin, cos) = angle.sin_cos();
                painter.line_segment(
                    [
                        center + egui::vec2(cos * 4.2 * s, sin * 4.2 * s),
                        center + egui::vec2(cos * 6.2 * s, sin * 6.2 * s),
                    ],
                    thin,
                );
            }
        }
        Icon::Moon => {
            // Closed double-arc crescent outline so it never depends on the background fill.
            let outer_r = 5.4 * s;
            let start = -0.35 * std::f32::consts::PI;
            let end = 1.05 * std::f32::consts::PI;
            let mut pts = Vec::with_capacity(30);
            for step in 0..=16 {
                let t = step as f32 / 16.0;
                let angle = start + (end - start) * t;
                let (sin, cos) = angle.sin_cos();
                pts.push(center + egui::vec2(cos * outer_r, sin * outer_r));
            }
            let inner_center = at(2.6, -1.9);
            let inner_r = 4.6 * s;
            let first = pts[0];
            let last = *pts.last().unwrap_or(&first);
            let a_start = (last.y - inner_center.y).atan2(last.x - inner_center.x);
            let mut a_end = (first.y - inner_center.y).atan2(first.x - inner_center.x);
            if a_end > a_start {
                a_end -= std::f32::consts::TAU;
            }
            for step in 1..=12 {
                let t = step as f32 / 12.0;
                let angle = a_start + (a_end - a_start) * t;
                let (sin, cos) = angle.sin_cos();
                pts.push(inner_center + egui::vec2(cos * inner_r, sin * inner_r));
            }
            pts.push(first);
            painter.add(egui::epaint::PathShape::line(pts, stroke));
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..22)
                .map(|step| {
                    let angle = 0.55 + step as f32 * (std::f32::consts::TAU * 0.78) / 21.0;
                    let (sin, cos) = angle.sin_cos();
                    center + egui::vec2(cos * 4.8 * s, sin * 4.8 * s)
                })
                .collect();
            painter.add(egui::epaint::PathShape::line(pts, stroke));
            painter.add(egui::Shape::convex_polygon(
                vec![at(2.4, -6.5), at(6.2, -3.0), at(0.9, -2.1)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Restore => {
            let pts: Vec<Pos2> = (0..22)
                .map(|step| {
                    let angle = std::f32::consts::PI
                        - 0.55
                        - step as f32 * (std::f32::consts::TAU * 0.78) / 21.0;
                    let (sin, cos) = angle.sin_cos();
                    center + egui::vec2(cos * 4.8 * s, sin * 4.8 * s)
                })
                .collect();
            painter.add(egui::epaint::PathShape::line(pts, stroke));
            painter.add(egui::Shape::convex_polygon(
                vec![at(-2.4, -6.5), at(-6.2, -3.0), at(-0.9, -2.1)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Export => {
            painter.line_segment([at(0.0, 1.5), at(0.0, -5.0)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![at(-3.1, -2.1), at(0.0, -5.2), at(3.1, -2.1)],
                stroke,
            ));
            painter.add(egui::epaint::PathShape::line(
                vec![at(-5.0, 1.6), at(-5.0, 4.8), at(5.0, 4.8), at(5.0, 1.6)],
                stroke,
            ));
        }
        Icon::Backup => {
            painter.line_segment([at(0.0, -5.0), at(0.0, 1.6)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![at(-3.1, -1.3), at(0.0, 1.8), at(3.1, -1.3)],
                stroke,
            ));
            painter.add(egui::epaint::PathShape::line(
                vec![at(-5.0, 1.6), at(-5.0, 4.8), at(5.0, 4.8), at(5.0, 1.6)],
                stroke,
            ));
        }
        Icon::Import => {
            painter.add(egui::epaint::PathShape::line(
                vec![at(0.0, -4.8), at(5.0, -4.8), at(5.0, 4.8), at(0.0, 4.8)],
                stroke,
            ));
            painter.line_segment([at(-5.4, 0.0), at(1.8, 0.0)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![at(-1.0, -2.8), at(1.9, 0.0), at(-1.0, 2.8)],
                stroke,
            ));
        }
        Icon::Key => {
            painter.circle_stroke(at(-2.9, 0.0), 2.7 * s, stroke);
            painter.line_segment([at(-0.2, 0.0), at(5.8, 0.0)], stroke);
            painter.line_segment([at(3.4, 0.0), at(3.4, 2.9)], thin);
            painter.line_segment([at(5.6, 0.0), at(5.6, 2.4)], thin);
        }
        Icon::Sliders => {
            painter.line_segment([at(-5.6, -2.8), at(5.6, -2.8)], thin);
            painter.line_segment([at(-5.6, 2.8), at(5.6, 2.8)], thin);
            painter.circle_filled(at(-1.8, -2.8), 2.0 * s, color);
            painter.circle_filled(at(2.0, 2.8), 2.0 * s, color);
        }
        Icon::Database => {
            let ellipse = |cy: f32, full: bool| -> Vec<Pos2> {
                let (start, end, steps) = if full {
                    (0.0, std::f32::consts::TAU, 20)
                } else {
                    (0.0, std::f32::consts::PI, 12)
                };
                (0..=steps)
                    .map(|step| {
                        let angle = start + (end - start) * step as f32 / steps as f32;
                        let (sin, cos) = angle.sin_cos();
                        at(cos * 5.0, cy + sin * 1.8)
                    })
                    .collect()
            };
            painter.add(egui::epaint::PathShape::line(ellipse(-3.6, true), thin));
            painter.add(egui::epaint::PathShape::line(ellipse(0.0, false), thin));
            painter.add(egui::epaint::PathShape::line(ellipse(3.6, false), thin));
            painter.line_segment([at(-5.0, -3.6), at(-5.0, 3.6)], thin);
            painter.line_segment([at(5.0, -3.6), at(5.0, 3.6)], thin);
        }
        Icon::Check => {
            painter.add(egui::epaint::PathShape::line(
                vec![at(-4.8, 0.4), at(-1.4, 3.8), at(5.0, -3.4)],
                Stroke::new((1.8 * s).max(1.4), color),
            ));
        }
        Icon::Plus => {
            painter.line_segment([at(-4.8, 0.0), at(4.8, 0.0)], stroke);
            painter.line_segment([at(0.0, -4.8), at(0.0, 4.8)], stroke);
        }
        Icon::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![at(-3.2, -4.6), at(4.8, 0.0), at(-3.2, 4.6)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Trash => {
            painter.line_segment([at(-5.0, -3.2), at(5.0, -3.2)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![at(-2.2, -3.2), at(-1.6, -5.0), at(1.6, -5.0), at(2.2, -3.2)],
                thin,
            ));
            painter.add(egui::epaint::PathShape::line(
                vec![at(-3.8, -2.6), at(-3.3, 4.8), at(3.3, 4.8), at(3.8, -2.6)],
                thin,
            ));
            painter.line_segment([at(-1.3, -0.6), at(-1.1, 2.8)], thin);
            painter.line_segment([at(1.3, -0.6), at(1.1, 2.8)], thin);
        }
        Icon::ExternalLink => {
            painter.add(egui::epaint::PathShape::line(
                vec![
                    at(-0.5, -4.4),
                    at(-4.8, -4.4),
                    at(-4.8, 4.8),
                    at(4.4, 4.8),
                    at(4.4, 0.5),
                ],
                thin,
            ));
            painter.line_segment([at(-0.4, 0.4), at(4.9, -4.9)], stroke);
            painter.add(egui::epaint::PathShape::line(
                vec![at(1.4, -4.9), at(4.9, -4.9), at(4.9, -1.4)],
                stroke,
            ));
        }
        Icon::Grip => {
            let radius = (1.1 * s).max(1.0);
            for x in [-2.2, 2.2] {
                for y in [-3.8, 0.0, 3.8] {
                    painter.circle_filled(at(x, y), radius, color);
                }
            }
        }
        Icon::ArrowUp => {
            painter.add(egui::epaint::PathShape::line(
                vec![at(-3.8, 1.8), at(0.0, -2.4), at(3.8, 1.8)],
                stroke,
            ));
        }
        Icon::ArrowDown => {
            painter.add(egui::epaint::PathShape::line(
                vec![at(-3.8, -1.8), at(0.0, 2.4), at(3.8, -1.8)],
                stroke,
            ));
        }
    }
}

fn tone_colors(palette: &Palette, tone: ButtonTone, hovered: bool) -> (Color32, Color32) {
    match tone {
        ButtonTone::Primary => {
            let bg = if hovered {
                palette.accent.gamma_multiply(0.88)
            } else {
                palette.accent
            };
            (bg, palette.on_accent)
        }
        ButtonTone::Danger => {
            let bg = palette
                .destructive
                .gamma_multiply(if hovered { 0.26 } else { 0.16 });
            (bg, palette.destructive)
        }
        ButtonTone::Secondary => {
            let bg = if hovered {
                palette.bg_hover
            } else {
                palette.bg_input
            };
            (bg, palette.text_primary)
        }
    }
}

struct ButtonMetrics {
    height: f32,
    font_size: f32,
    icon_size: f32,
    gap: f32,
    pad_x: f32,
    radius: u8,
}

const STANDARD_BUTTON: ButtonMetrics = ButtonMetrics {
    height: 28.0,
    font_size: 13.0,
    icon_size: 13.0,
    gap: 6.0,
    pad_x: 10.0,
    radius: 8,
};

const COMPACT_BUTTON: ButtonMetrics = ButtonMetrics {
    height: 24.0,
    font_size: 12.0,
    icon_size: 11.5,
    gap: 5.0,
    pad_x: 7.0,
    radius: 6,
};

fn paint_button_contents(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    tone: ButtonTone,
    m: ButtonMetrics,
) -> Response {
    let font = FontId::proportional(m.font_size);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette.text_primary)
        .size()
        .x;
    let width = m.pad_x * 2.0 + m.icon_size + m.gap + text_w;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, m.height), Sense::click());
    let (bg, fg) = tone_colors(palette, tone, response.hovered());

    ui.painter()
        .rect_filled(rect, CornerRadius::same(m.radius), bg);
    let icon_center = egui::pos2(rect.left() + m.pad_x + m.icon_size * 0.5, rect.center().y);
    paint(ui.painter(), icon, icon_center, m.icon_size, fg);
    ui.painter().text(
        egui::pos2(rect.left() + m.pad_x + m.icon_size + m.gap, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// Standard button with a leading vector icon.
pub fn labeled_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    tone: ButtonTone,
) -> Response {
    paint_button_contents(ui, palette, icon, label, tone, STANDARD_BUTTON)
}

/// Compact button for card headers and account rows.
pub fn compact_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    tone: ButtonTone,
) -> Response {
    paint_button_contents(ui, palette, icon, label, tone, COMPACT_BUTTON)
}

/// Full-width icon button, used for the sidebar theme switch.
pub fn full_width_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), Sense::click());
    let bg = if response.hovered() {
        palette.bg_hover
    } else {
        palette.bg_input
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    let icon_size = 14.0;
    let gap = 7.0;
    let font = FontId::proportional(13.0);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette.text_primary)
        .size()
        .x;
    let start_x = rect.center().x - (icon_size + gap + text_w) * 0.5;
    paint(
        ui.painter(),
        icon,
        egui::pos2(start_x + icon_size * 0.5, rect.center().y),
        icon_size,
        palette.text_primary,
    );
    ui.painter().text(
        egui::pos2(start_x + icon_size + gap, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        palette.text_primary,
    );

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// Square icon-only button with a hover wash and tooltip.
pub fn icon_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    tooltip: &str,
    danger: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), Sense::click());
    let hovered = response.hovered();
    let bg = if hovered {
        if danger {
            palette.destructive.gamma_multiply(0.18)
        } else {
            palette.bg_hover
        }
    } else {
        Color32::TRANSPARENT
    };
    let fg = if danger && hovered {
        palette.destructive
    } else if hovered {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    paint(ui.painter(), icon, rect.center(), 13.0, fg);

    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.on_hover_text(tooltip)
}

/// Compact square icon button that visually dims and ignores clicks when disabled.
pub fn mini_icon_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    tooltip: &str,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), sense);
    let hovered = enabled && response.hovered();
    let bg = if hovered {
        palette.bg_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if !enabled {
        palette.text_secondary.gamma_multiply(0.35)
    } else if hovered {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    paint(ui.painter(), icon, rect.center(), 12.0, fg);

    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.on_hover_text(tooltip)
}

/// Segmented tab button with a leading vector icon.
pub fn tab_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    selected: bool,
) -> Response {
    let font = FontId::proportional(13.0);
    let icon_size = 13.0;
    let gap = 6.0;
    let pad_x = 11.0;
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette.text_primary)
        .size()
        .x;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(pad_x * 2.0 + icon_size + gap + text_w, 30.0),
        Sense::click(),
    );
    let bg = if selected {
        palette.accent
    } else if response.hovered() {
        palette.bg_hover
    } else {
        Color32::TRANSPARENT
    };
    let fg = if selected {
        palette.on_accent
    } else {
        palette.text_primary
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    paint(
        ui.painter(),
        icon,
        egui::pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
        icon_size,
        fg,
    );
    ui.painter().text(
        egui::pos2(rect.left() + pad_x + icon_size + gap, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}
