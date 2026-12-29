//! The pages reachable from the sidebar.

pub mod history;
pub mod overview;
pub mod settings;
pub mod status;
pub mod subscriptions;

use egui::{Color32, CornerRadius, Sense};

use crate::i18n::tr;
use crate::theme::Palette;

/// Everything a page needs besides its own state.
pub struct View<'a> {
    pub palette: &'a Palette,
    pub lang: &'a str,
}

impl View<'_> {
    /// Looks up a label in the current language.
    pub fn text(&self, key: &str) -> &'static str {
        tr(self.lang, key)
    }
}

/// Height shared by multi-account balance cards so pairs line up neatly
/// without inflating sparse cards with dead space.
pub const SUMMARY_CARD_HEIGHT: f32 = 106.0;

/// Height of a plan card's heading row (with inline service status and reset day).
pub const SUBSCRIPTION_HEADING_HEIGHT: f32 = 40.0;

/// Height budget for one compact window row inside a plan card (bar row plus
/// optional pace/credits line and spacing).
pub const SUBSCRIPTION_WINDOW_HEIGHT: f32 = 38.0;

/// Height reserved for the embedded cycle chart section inside a plan card.
pub const SUBSCRIPTION_CHART_SECTION_HEIGHT: f32 = 124.0;

/// The height every plan card is drawn at: a heading plus one window per row,
/// counted over the plans on screen.
///
/// This is a minimum and not a fixed height: a card that ever needed more room
/// would take it, and stand taller than its neighbour — visible, rather than
/// clipped to fit.
pub fn subscription_card_height(windows: usize) -> f32 {
    SUBSCRIPTION_HEADING_HEIGHT + windows as f32 * SUBSCRIPTION_WINDOW_HEIGHT
}

/// Panel with the standard card styling, returning the panel's own rectangle
/// so a caller can tell how much room it took.
pub fn card(
    ui: &mut egui::Ui,
    palette: &Palette,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let rect = egui::Frame::NONE
        .fill(palette.bg_panel)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        })
        .response
        .rect;
    ui.add_space(8.0);
    rect
}

/// Compact rounded badge used for platform tags and credential status labels.
pub fn badge(
    ui: &mut egui::Ui,
    label: &str,
    text_color: Color32,
    bg_color: Color32,
) -> egui::Response {
    let font = egui::FontId::proportional(10.5);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), text_color)
        .size()
        .x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(text_w + 12.0, 18.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), bg_color);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
    response
}

/// Friendly empty-state card with an icon, explanation and a button to Settings.
pub fn empty_state(
    ui: &mut egui::Ui,
    view: &View<'_>,
    icon: crate::icons::Icon,
    title: &str,
    body: &str,
    action_label: &str,
) -> bool {
    let mut clicked = false;
    let palette = view.palette;
    card(ui, palette, |ui| {
        ui.add_space(14.0);
        ui.vertical_centered(|ui| {
            let (icon_rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), Sense::hover());
            ui.painter().circle_filled(
                icon_rect.center(),
                18.0,
                palette.accent.gamma_multiply(0.14),
            );
            crate::icons::paint(ui.painter(), icon, icon_rect.center(), 18.0, palette.accent);
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(title)
                    .size(15.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(body)
                    .size(12.0)
                    .color(palette.text_secondary),
            );
            ui.add_space(12.0);
            if crate::icons::labeled_button(
                ui,
                palette,
                crate::icons::Icon::Settings,
                action_label,
                crate::icons::ButtonTone::Primary,
            )
            .clicked()
            {
                clicked = true;
            }
        });
        ui.add_space(14.0);
    });
    clicked
}

/// A 3px progress line, filled up to `fraction`.
pub fn progress_line(ui: &mut egui::Ui, palette: &Palette, fraction: f32, fill: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 3.0), Sense::hover());
    let radius = CornerRadius::same(2);
    ui.painter().rect_filled(rect, radius, palette.bg_input);

    let fraction = fraction.clamp(0.0, 1.0);
    if fraction > 0.0 {
        let filled =
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * fraction, rect.height()));
        ui.painter().rect_filled(filled, radius, fill);
    }
}

/// Colour for a service-health level.
pub fn status_color(palette: &Palette, status: &str) -> Color32 {
    match status {
        "none" => palette.positive,
        "minor" | "maintenance" => palette.warning,
        "major" | "critical" => palette.destructive,
        _ => palette.text_secondary,
    }
}

/// Colour for a quota bar: the accent turns amber past 60% and red past 80%.
pub fn usage_color(palette: &Palette, percent: f32) -> Color32 {
    if percent >= 80.0 {
        palette.destructive
    } else if percent >= 60.0 {
        palette.warning
    } else {
        palette.accent
    }
}

/// A small filled dot, used for health indicators.
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}
