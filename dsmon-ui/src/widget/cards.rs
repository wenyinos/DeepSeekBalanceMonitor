//! The widget's cards: the burn rate, one per subscription, and the two states
//! the panel can be in when there is nothing to show.

use std::collections::BTreeMap;

use dsmon_core::platforms::format_reset_seconds;
use dsmon_core::widget_api::{Day, Platform, Spend};
use egui::{Color32, CornerRadius, FontId, RichText};

use crate::fonts::DIGITS_FAMILY;
use crate::i18n::{status_text, tr};
use crate::theme::Palette;
use crate::views::{status_color, status_dot, usage_color};

use super::charts;

/// What a card is asking the widget to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Ask the application for a poll.
    Refresh,
    /// Start the application, which is not running.
    StartApplication,
    /// Raise the application so its settings page can be reached.
    OpenSettings,
    /// The range button was pressed.
    NextRange,
    /// An activity tab was picked: show that subscription's grid, or every
    /// one of them when it is `None`.
    ShowActivity(Option<String>),
}

/// Everything a card needs besides its own contents.
pub struct Look<'a> {
    pub palette: &'a Palette,
    pub lang: &'a str,
    /// How solid the panel is. Cards sit on it, so they fade with it.
    pub opacity: f32,
    /// Whether the balance curves are drawn at all (`widget_show_trend`).
    pub show_trend: bool,
}

/// What an account's card is called: its own name, which is what tells two
/// keys of the same provider apart.
fn title(platform: &Platform) -> &str {
    if platform.account_name.is_empty() {
        &platform.display
    } else {
        &platform.account_name
    }
}

/// Surface of a card, on top of the panel.
pub fn card(ui: &mut egui::Ui, look: &Look<'_>, contents: impl FnOnce(&mut egui::Ui)) {
    let tint = if look.palette.dark {
        Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 20)
    } else {
        Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 12)
    };
    let mut frame = egui::Frame::NONE
        .fill(tint)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .stroke(egui::Stroke::new(
            1.0,
            if look.palette.dark {
                Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 20)
            } else {
                Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 20)
            },
        ));
    if look.opacity >= 0.98 {
        // Nothing shows through an opaque panel, so the cards have to carry
        // their own surface instead of tinting the desktop.
        frame = frame.fill(look.palette.bg_hover);
    }
    frame.show(ui, |ui| {
        let inner_width = ui.available_width().max(120.0);
        ui.set_min_width(inner_width);
        ui.set_max_width(inner_width);
        contents(ui);
    });
    ui.add_space(6.0);
}

/// One balance provider's card: what is left, how fast it is going, and the
/// curve both come from.
///
/// There is one per configured provider, the same rule the subscription cards
/// follow: a panel that showed only the first one would quietly hide every
/// other account the application is polling.
pub fn balance_card(
    ui: &mut egui::Ui,
    look: &Look<'_>,
    platform: &Platform,
    range: u64,
    with_range: bool,
    spend: Option<&Spend>,
) -> Option<Action> {
    let mut action = None;

    card(ui, look, |ui| {
        // Row 1: the account and its health, with the shared range switch on
        // the first card. The status rides beside the title instead of taking
        // a row of its own.
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(title(platform))
                        .size(12.5)
                        .strong()
                        .color(look.palette.text_primary),
                )
                .truncate(),
            );
            if let Some(status) = &platform.service_status {
                ui.add_space(4.0);
                status_dot(ui, status_color(look.palette, status));
                ui.label(
                    RichText::new(status_text(look.lang, status))
                        .size(10.0)
                        .color(look.palette.text_secondary),
                );
            }
            if with_range {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if pill(ui, look, &format!("{range}d")).clicked() {
                        action = Some(Action::NextRange);
                    }
                });
            }
        });

        // Row 2: the balance on the left; today's spend and the burn rate as
        // two compact lines on the right. A narrow panel drops the labels
        // rather than letting them collide.
        let card_width = ui.available_width();
        let compact = card_width < 300.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(balance) = platform.balances.first() {
                ui.label(
                    RichText::new(format_amount(balance.total_balance))
                        .font(FontId::new(
                            19.0,
                            egui::FontFamily::Name(DIGITS_FAMILY.into()),
                        ))
                        .color(look.palette.text_primary),
                );
                ui.label(
                    RichText::new(&balance.currency)
                        .size(10.0)
                        .color(look.palette.text_secondary),
                );
            } else {
                ui.label(
                    RichText::new("--.--")
                        .font(FontId::new(
                            19.0,
                            egui::FontFamily::Name(DIGITS_FAMILY.into()),
                        ))
                        .color(look.palette.text_secondary),
                );
            }

            let rate = platform.rate.as_ref();
            let currency = rate
                .map(|rate| rate.currency.as_str())
                .or_else(|| {
                    platform
                        .balances
                        .first()
                        .map(|balance| balance.currency.as_str())
                })
                .unwrap_or("");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    if let Some(spend) = spend {
                        ui.add(
                            egui::Label::new(
                                RichText::new(if compact {
                                    format!("{} {}", format_amount(spend.amount), spend.currency)
                                } else {
                                    format!(
                                        "{} {} {}",
                                        tr(look.lang, "widget_today_spend"),
                                        format_amount(spend.amount),
                                        spend.currency
                                    )
                                })
                                .size(9.5)
                                .color(look.palette.text_secondary),
                            )
                            .truncate(),
                        );
                    }
                    match rate {
                        Some(rate) => ui.add(
                            egui::Label::new(
                                RichText::new(if compact {
                                    format!(
                                        "{} /h {currency} · {}",
                                        format_amount(rate.hourly_rate),
                                        format_busy_hours(rate.busy_hours_left)
                                    )
                                } else {
                                    format!(
                                        "{} /h {currency} · {} {}",
                                        format_amount(rate.hourly_rate),
                                        tr(look.lang, "estimated_remaining"),
                                        format_busy_hours(rate.busy_hours_left)
                                    )
                                })
                                .size(9.5)
                                .color(look.palette.text_secondary),
                            )
                            .truncate(),
                        ),
                        None => ui.add(
                            egui::Label::new(
                                RichText::new(tr(look.lang, "not_enough_data"))
                                    .size(9.5)
                                    .color(look.palette.text_secondary),
                            )
                            .truncate(),
                        ),
                    };
                });
            });
        });

        // `widget_show_trend` is what this setting is for: a panel that wants
        // only the figures can drop the curve without giving up the card.
        if look.show_trend {
            charts::balance_curve(ui, look.palette, &platform.series);
        }
    });

    action
}

/// One subscription's card: one compact row per quota window.
pub fn subscription(ui: &mut egui::Ui, look: &Look<'_>, platform: &Platform) {
    card(ui, look, |ui| {
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(title(platform))
                        .size(12.5)
                        .strong()
                        .color(look.palette.text_primary),
                )
                .truncate(),
            );
            if let Some(status) = &platform.service_status {
                ui.add_space(4.0);
                status_dot(ui, status_color(look.palette, status));
                ui.label(
                    RichText::new(status_text(look.lang, status))
                        .size(10.0)
                        .color(look.palette.text_secondary),
                );
            }
        });

        if platform.windows.is_empty() && platform.daily.is_empty() {
            ui.label(
                RichText::new(tr(look.lang, "package_refresh_failed"))
                    .size(10.0)
                    .color(look.palette.text_secondary),
            );
            return;
        }

        let row_width = ui.available_width();
        let last_index = platform.windows.len().saturating_sub(1);
        for (index, window) in platform.windows.iter().enumerate() {
            // Paint each window into a fixed-width row rect so long names or
            // decimal percentages (`93.34%`) can never push the card wider.
            let (row_rect, response) =
                ui.allocate_exact_size(egui::vec2(row_width, 18.0), egui::Sense::hover());
            let has_reset = window.reset_in_sec > 0;
            let label_w = 38.0_f32;
            let gap = 6.0_f32;
            let percent_w = 48.0_f32;
            let reset_w = if has_reset { 44.0 } else { 0.0 };

            let label_rect = egui::Rect::from_min_max(
                row_rect.min,
                egui::pos2(
                    (row_rect.left() + label_w).min(row_rect.right()),
                    row_rect.bottom(),
                ),
            );
            let reset_left = row_rect.right() - reset_w;
            let percent_right = if has_reset {
                reset_left - gap
            } else {
                row_rect.right()
            };
            let percent_left = (percent_right - percent_w).max(label_rect.right() + gap);
            let percent_rect = egui::Rect::from_min_max(
                egui::pos2(percent_left, row_rect.top()),
                egui::pos2(percent_right, row_rect.bottom()),
            );

            let bar_left = label_rect.right() + gap;
            let bar_right = (percent_rect.left() - gap).max(bar_left + 12.0);
            let bar_rect = egui::Rect::from_center_size(
                egui::pos2((bar_left + bar_right) * 0.5, row_rect.center().y),
                egui::vec2((bar_right - bar_left).max(0.0), 6.0),
            );

            ui.painter().with_clip_rect(label_rect).text(
                egui::pos2(label_rect.left(), row_rect.center().y),
                egui::Align2::LEFT_CENTER,
                short_window_label(look.lang, &window.name_key),
                crate::fonts::ui_font(10.0),
                look.palette.text_secondary,
            );

            if bar_rect.width() > 0.0 {
                let radius = CornerRadius::same(3);
                ui.painter()
                    .rect_filled(bar_rect, radius, look.palette.bg_input);
                let fraction = (window.usage_percent / 100.0).clamp(0.0, 1.0) as f32;
                let filled = egui::Rect::from_min_size(
                    bar_rect.min,
                    egui::vec2(bar_rect.width() * fraction, bar_rect.height()),
                );
                ui.painter().rect_filled(
                    filled,
                    radius,
                    usage_color(look.palette, window.usage_percent as f32),
                );
            }

            ui.painter().with_clip_rect(percent_rect).text(
                egui::pos2(percent_rect.right(), row_rect.center().y),
                egui::Align2::RIGHT_CENTER,
                dsmon_core::history::format_percent(window.usage_percent),
                FontId::new(12.0, egui::FontFamily::Name(DIGITS_FAMILY.into())),
                look.palette.text_primary,
            );

            if has_reset {
                let reset_rect =
                    egui::Rect::from_min_max(egui::pos2(reset_left, row_rect.top()), row_rect.max);
                ui.painter().with_clip_rect(reset_rect).text(
                    egui::pos2(reset_rect.right(), row_rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format_reset_seconds(window.reset_in_sec),
                    crate::fonts::ui_font(9.5),
                    look.palette.text_secondary,
                );
            }

            response.on_hover_text(format!(
                "{} · {}{}",
                tr(look.lang, &window.name_key),
                dsmon_core::history::format_percent(window.usage_percent),
                if has_reset {
                    format!(
                        " · {} {}",
                        tr(look.lang, "widget_reset_label"),
                        format_reset_seconds(window.reset_in_sec)
                    )
                } else {
                    String::new()
                }
            ));
            if index < last_index {
                ui.add_space(3.0);
            }
        }

        if platform.kind == "package" && platform.windows.is_empty() {
            ui.label(
                RichText::new(tr(look.lang, "widget_provider_note"))
                    .size(9.5)
                    .color(look.palette.text_secondary),
            );
        }
    });
}

fn short_window_label(lang: &str, name_key: &str) -> &'static str {
    let key = match name_key {
        "window_5h" => "widget_win_5h",
        "window_weekly" => "widget_win_weekly",
        "window_monthly" => "widget_win_monthly",
        "window_monthly_code" => "widget_win_monthly_code",
        "window_total" => "widget_win_total",
        "window_basic" => "widget_win_basic",
        "window_on_demand" => "widget_win_on_demand",
        "window_bonus" => "widget_win_bonus",
        "window_unknown" => "widget_win_unknown",
        other => other,
    };
    let text = tr(lang, key);
    if text.is_empty() {
        tr(lang, name_key)
    } else {
        text
    }
}

/// The activity card: one grid, for every subscription or for one of them.
///
/// It sits at the bottom, under every subscription. The tabs beside the title
/// pick which grid is on screen: "all" is what it opens with, because the sum
/// is the figure somebody paying for several plans is after, and a single plan
/// is one click away when a busy week has to be traced back to whoever caused
/// it.
pub fn activity_card(
    ui: &mut egui::Ui,
    look: &Look<'_>,
    platforms: &[Platform],
    chosen: Option<&str>,
) -> Option<Action> {
    let mut action = None;
    let plans: Vec<&Platform> = platforms
        .iter()
        .filter(|platform| platform.kind == "package")
        .collect();
    // A subscription that is no longer configured falls back to all of them,
    // rather than leaving the card looking empty and blaming nobody.
    let chosen = chosen.filter(|key| plans.iter().any(|plan| plan.account_id == *key));

    card(ui, look, |ui| {
        let card_width = ui.available_width();
        let compact = card_width < 300.0;
        let chart_width = if compact { 78.0 } else { 88.0 };
        let col_gap = 10.0_f32;
        let left_width = (card_width - chart_width - col_gap).max(80.0);
        let merged = chosen.is_none().then(|| merged_days(platforms));
        let days: &[Day] = match chosen {
            Some(key) => plans
                .iter()
                .find(|plan| plan.account_id == key)
                .map(|plan| plan.daily.as_slice())
                .unwrap_or(&[]),
            None => merged.as_deref().unwrap_or(&[]),
        };
        let active = days.iter().filter(|day| day.used > 0.0).count();
        let peak = days
            .iter()
            .max_by(|left, right| {
                left.used
                    .partial_cmp(&right.used)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .filter(|day| day.used > 0.0)
            .map(|day| day.date.get(5..10).unwrap_or(&day.date))
            .unwrap_or("-");

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(look.lang, "widget_activity"))
                    .size(10.5)
                    .strong()
                    .color(look.palette.text_primary),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(tr(look.lang, "widget_activity_span"))
                    .size(9.5)
                    .color(look.palette.text_secondary),
            );
        });
        ui.add_space(3.0);

        // Wrap tabs explicitly by measured pixel width rather than relying on
        // `horizontal_wrapped`, which lays out custom-sized rects past the edge.
        let tab_gap = 4.0_f32;
        let mut rows: Vec<Vec<TabEntry<'_>>> = vec![Vec::new()];
        let mut row_x = 0.0_f32;
        for (id, label, selected) in
            std::iter::once((None, tr(look.lang, "widget_tab_all"), chosen.is_none())).chain(
                plans.iter().copied().map(|plan| {
                    (
                        Some(plan.account_id.clone()),
                        title(plan),
                        chosen == Some(plan.account_id.as_str()),
                    )
                }),
            )
        {
            let width = tab_width(ui, look, label).min(card_width);
            let need = if rows.last().is_some_and(Vec::is_empty) {
                width
            } else {
                tab_gap + width
            };
            if row_x + need > card_width && rows.last().is_some_and(|r| !r.is_empty()) {
                rows.push(Vec::new());
                row_x = width;
            } else {
                row_x += need;
            }
            if let Some(last_row) = rows.last_mut() {
                last_row.push(TabEntry {
                    id,
                    label,
                    selected,
                    width,
                });
            }
        }
        let row_count = rows.len();
        for (row_index, tab_row) in rows.into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(tab_gap, 3.0);
                for entry in tab_row {
                    let response = tab(ui, look, entry.label, entry.selected, entry.width);
                    if response.clicked() {
                        action = Some(Action::ShowActivity(entry.id));
                    }
                    response.on_hover_text(entry.label);
                }
            });
            if row_index + 1 < row_count {
                ui.add_space(2.0);
            }
        }
        ui.add_space(4.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(left_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(left_width);
                    ui.set_max_width(left_width);
                    ui.label(
                        RichText::new(format!(
                            "{} {active}/35d",
                            tr(look.lang, "widget_activity_active")
                        ))
                        .size(10.0)
                        .color(look.palette.text_secondary),
                    );
                    ui.label(
                        RichText::new(format!("{} {peak}", tr(look.lang, "widget_activity_peak")))
                            .size(10.0)
                            .color(look.palette.text_secondary),
                    );
                    ui.add_space(6.0);
                    let (legend_rect, _) = ui.allocate_exact_size(
                        egui::vec2(5.0 * 7.0 + 4.0 * 3.0, 7.0),
                        egui::Sense::hover(),
                    );
                    let colours = [
                        look.palette.bg_input,
                        look.palette.accent.gamma_multiply(0.22),
                        look.palette.accent.gamma_multiply(0.42),
                        look.palette.accent.gamma_multiply(0.68),
                        look.palette.accent,
                    ];
                    for (step, colour) in colours.into_iter().enumerate() {
                        let cell = egui::Rect::from_min_size(
                            legend_rect.min + egui::vec2(step as f32 * 10.0, 0.0),
                            egui::vec2(7.0, 7.0),
                        );
                        ui.painter()
                            .rect_filled(cell, CornerRadius::same(2), colour);
                    }
                },
            );
            ui.add_space(col_gap);
            charts::activity_grid(ui, look.palette, days, compact);
        });
    });

    action
}

struct TabEntry<'a> {
    id: Option<String>,
    label: &'a str,
    selected: bool,
    width: f32,
}

fn tab_width(ui: &egui::Ui, look: &Look<'_>, text: &str) -> f32 {
    let font = crate::fonts::ui_font(9.5);
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, look.palette.text_primary)
        .size()
        .x
        + 12.0
}

/// One of the activity card's tabs. The chosen one is filled, so which grid is
/// on screen is readable without reading the labels twice.
fn tab(
    ui: &mut egui::Ui,
    look: &Look<'_>,
    text: &str,
    selected: bool,
    width: f32,
) -> egui::Response {
    let font = crate::fonts::ui_font(9.5);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::click());

    let fill = if selected {
        look.palette.accent
    } else if response.hovered() {
        ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.5)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    ui.painter()
        .with_clip_rect(rect.shrink2(egui::vec2(4.0, 0.0)))
        .text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            font,
            if selected {
                crate::theme::readable_on(look.palette.accent)
            } else {
                look.palette.text_secondary
            },
        );
    response
}

/// Every subscription's days added up, one entry per date.
///
/// The payload carries one series per platform, so the total is worked out
/// here: adding them needs nothing from the application, and a client that
/// wants the same figure can do the same sum.
fn merged_days(platforms: &[Platform]) -> Vec<Day> {
    let mut totals: BTreeMap<&str, f64> = BTreeMap::new();
    for platform in platforms.iter().filter(|p| p.kind == "package") {
        for day in &platform.daily {
            *totals.entry(day.date.as_str()).or_default() += day.used;
        }
    }

    totals
        .into_iter()
        .map(|(date, used)| Day {
            date: date.to_owned(),
            used,
            // The grid works the weekday out from the date itself.
            weekday: 0,
        })
        .collect()
}

/// The strip that says the readings on screen are old.
pub fn offline_banner(ui: &mut egui::Ui, look: &Look<'_>) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(9),
        Color32::from_rgba_unmultiplied(
            look.palette.warning.r(),
            look.palette.warning.g(),
            look.palette.warning.b(),
            0xE6,
        ),
    );
    ui.painter().circle_filled(
        rect.left_center() + egui::vec2(14.0, 0.0),
        3.5,
        look.palette.warning,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(24.0, 0.0),
        egui::Align2::LEFT_CENTER,
        tr(look.lang, "widget_offline_stale"),
        crate::fonts::ui_font(10.5),
        look.palette.text_primary,
    );
    ui.add_space(10.0);
}

/// The strip that says the application speaks a payload this widget does not
/// know.
///
/// The contract asks for exactly this: a client that cannot read the format
/// says so, rather than showing whatever happened to parse and letting the
/// missing half look like an empty account.
pub fn version_banner(ui: &mut egui::Ui, look: &Look<'_>) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(9),
        Color32::from_rgba_unmultiplied(
            look.palette.destructive.r(),
            look.palette.destructive.g(),
            look.palette.destructive.b(),
            0xE6,
        ),
    );
    ui.painter().circle_filled(
        rect.left_center() + egui::vec2(14.0, 0.0),
        3.5,
        look.palette.destructive,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(24.0, 0.0),
        egui::Align2::LEFT_CENTER,
        tr(look.lang, "widget_version_mismatch"),
        crate::fonts::ui_font(10.5),
        look.palette.text_primary,
    );
    ui.add_space(10.0);
}

/// The card that stands in for everything while the application is away.
pub fn not_connected(ui: &mut egui::Ui, look: &Look<'_>) -> Option<Action> {
    let mut action = None;
    card(ui, look, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr(look.lang, "widget_offline_title"))
                    .size(13.0)
                    .strong()
                    .color(look.palette.text_primary),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr(look.lang, "widget_offline_body"))
                    .size(10.0)
                    .color(look.palette.text_secondary),
            );
            ui.label(
                RichText::new(tr(look.lang, "widget_offline_hint"))
                    .size(9.5)
                    .color(look.palette.text_secondary),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 10.0) / 2.0;
                if filled_button(ui, look, width, tr(look.lang, "widget_start_app")).clicked() {
                    action = Some(Action::StartApplication);
                }
                if plain_button(ui, look, width, tr(look.lang, "widget_retry")).clicked() {
                    action = Some(Action::Refresh);
                }
            });
        });
    });
    action
}

/// Shown when the application is there but holds no key at all.
pub fn nothing_configured(ui: &mut egui::Ui, look: &Look<'_>) -> Option<Action> {
    let mut action = None;
    card(ui, look, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr(look.lang, "widget_no_platforms"))
                    .size(11.0)
                    .color(look.palette.text_secondary),
            );
            ui.add_space(10.0);
            if filled_button(
                ui,
                look,
                ui.available_width() - 40.0,
                tr(look.lang, "widget_open_settings"),
            )
            .clicked()
            {
                action = Some(Action::OpenSettings);
            }
        });
    });
    action
}

/// A rounded label, as the platform and range pickers are drawn.
fn pill(ui: &mut egui::Ui, look: &Look<'_>, text: &str) -> egui::Response {
    let font = crate::fonts::ui_font(10.0);
    let width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), look.palette.text_primary)
        .size()
        .x
        + 24.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 20.0), egui::Sense::click());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(10),
        ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.5),
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        look.palette.text_primary,
    );
    response
}

fn filled_button(ui: &mut egui::Ui, look: &Look<'_>, width: f32, text: &str) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width.max(60.0), 26.0), egui::Sense::click());
    let colour = if response.hovered() {
        look.palette.accent.gamma_multiply(0.85)
    } else {
        look.palette.accent
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), colour);
    // Black or white on the accent, decided by the fill's own brightness — the
    // rule the icon renderer has always used.
    let ink = crate::theme::readable_on(colour);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        crate::fonts::ui_font(10.0),
        ink,
    );
    response
}

fn plain_button(ui: &mut egui::Ui, look: &Look<'_>, width: f32, text: &str) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width.max(60.0), 26.0), egui::Sense::click());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(8),
        ui.visuals().widgets.inactive.bg_fill.gamma_multiply(0.6),
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        crate::fonts::ui_font(10.0),
        look.palette.text_primary,
    );
    response
}

/// Amounts as the rest of the interface writes them.
fn format_amount(value: f64) -> String {
    dsmon_core::history::format_amount(value)
}

/// "12d 3h", the way the status page writes the estimate.
fn format_busy_hours(hours: f64) -> String {
    crate::notify::format::format_busy_hours(hours)
}

/// The platform's own status page, as one line: a dot in the health colour and
/// the indicator word — what the status page draws in its third card, in the
/// compact form the panel has room for.
#[allow(dead_code)]
fn status_line(ui: &mut egui::Ui, look: &Look<'_>, status: &str) {
    ui.horizontal(|ui| {
        status_dot(ui, status_color(look.palette, status));
        ui.label(
            RichText::new(status_text(look.lang, status))
                .size(10.5)
                .color(look.palette.text_primary),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsmon_core::widget_api::{BalanceEntry, Point, Rate, Window};

    fn sample_platforms() -> Vec<Platform> {
        let mut days = Vec::new();
        for offset in 0_u32..35 {
            days.push(Day {
                date: format!("2026-12-{:02}", (offset % 28) + 1),
                used: f64::from((offset * 3) % 10),
                weekday: offset % 7,
            });
        }

        vec![
            Platform {
                key: "deepseek".to_owned(),
                account_id: "deepseek".to_owned(),
                account_name: "DeepSeek".to_owned(),
                display: "DeepSeek".to_owned(),
                kind: "payg".to_owned(),
                balances: vec![BalanceEntry {
                    currency: "CNY".to_owned(),
                    total_balance: 1234.56,
                    topped_up_balance: 1200.0,
                    granted_balance: 34.56,
                }],
                rate: Some(Rate {
                    hourly_rate: 12.34,
                    busy_hours_left: 100.0,
                    currency: "CNY".to_owned(),
                }),
                windows: Vec::new(),
                service_status: Some("none".to_owned()),
                series: vec![Point { t: 1, v: 1240.0 }, Point { t: 2, v: 1234.56 }],
                daily: Vec::new(),
                today_spend: Some(Spend {
                    platform: "deepseek".to_owned(),
                    account_id: "deepseek".to_owned(),
                    currency: "CNY".to_owned(),
                    amount: 56.78,
                }),
            },
            Platform {
                key: "opencode_go".to_owned(),
                account_id: "opencode_go".to_owned(),
                account_name: "OpenCode Go".to_owned(),
                display: "OpenCode Go".to_owned(),
                kind: "package".to_owned(),
                balances: Vec::new(),
                rate: None,
                windows: vec![
                    Window {
                        name_key: "window_5h".to_owned(),
                        usage_percent: 42.5,
                        reset_in_sec: 7200,
                    },
                    Window {
                        name_key: "window_weekly".to_owned(),
                        usage_percent: 86.0,
                        reset_in_sec: 86400,
                    },
                ],
                service_status: None,
                series: Vec::new(),
                daily: days.clone(),
                today_spend: None,
            },
            Platform {
                key: "codearts".to_owned(),
                account_id: "codearts".to_owned(),
                account_name: "Huawei CodeArts".to_owned(),
                display: "Huawei CodeArts".to_owned(),
                kind: "package".to_owned(),
                balances: Vec::new(),
                rate: None,
                windows: vec![
                    Window {
                        name_key: "window_total".to_owned(),
                        usage_percent: 93.34,
                        reset_in_sec: 0,
                    },
                    Window {
                        name_key: "window_basic".to_owned(),
                        usage_percent: 56.36,
                        reset_in_sec: 0,
                    },
                    Window {
                        name_key: "window_bonus".to_owned(),
                        usage_percent: 100.0,
                        reset_in_sec: 0,
                    },
                ],
                service_status: None,
                series: Vec::new(),
                daily: days.clone(),
                today_spend: None,
            },
            Platform {
                key: "codearts".to_owned(),
                account_id: "codearts-2".to_owned(),
                account_name: "Huawei CodeArts-2".to_owned(),
                display: "Huawei CodeArts".to_owned(),
                kind: "package".to_owned(),
                balances: Vec::new(),
                rate: None,
                windows: vec![
                    Window {
                        name_key: "window_total".to_owned(),
                        usage_percent: 85.27,
                        reset_in_sec: 0,
                    },
                    Window {
                        name_key: "window_on_demand".to_owned(),
                        usage_percent: 71.08,
                        reset_in_sec: 0,
                    },
                ],
                service_status: None,
                series: Vec::new(),
                daily: days,
                today_spend: None,
            },
        ]
    }

    #[test]
    fn cards_fit_locked_widget_widths_without_overflow() {
        let custom = BTreeMap::new();
        let palette = crate::theme::Palette::new(egui::Theme::Dark, Default::default(), &custom);
        let platforms = sample_platforms();

        for body_width in [350.0_f32, 290.0_f32] {
            for lang in ["zh", "en"] {
                let context = egui::Context::default();
                crate::fonts::install(&context);
                crate::theme::install(&context, Default::default(), &custom);
                crate::theme::set_mode(&context, crate::theme::ThemeMode::Dark);
                let look = Look {
                    palette: &palette,
                    lang,
                    opacity: 0.9,
                    show_trend: true,
                };
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(body_width, 900.0),
                    )),
                    ..Default::default()
                };
                let mut measured_width = 0.0_f32;
                for _ in 0..2 {
                    let mut output = context.run_ui(input.clone(), |ui| {
                        ui.set_min_width(body_width);
                        ui.set_max_width(body_width);
                        for platform in &platforms {
                            ui.push_id(&platform.account_id, |ui| {
                                if platform.kind == "payg" {
                                    balance_card(
                                        ui,
                                        &look,
                                        platform,
                                        7,
                                        true,
                                        platform.today_spend.as_ref(),
                                    );
                                } else {
                                    subscription(ui, &look, platform);
                                }
                            });
                        }
                        activity_card(ui, &look, &platforms, None);
                        measured_width = ui.min_rect().width();
                    });
                    output.textures_delta.clear();
                }
                assert!(
                    measured_width <= body_width + 0.5,
                    "overflow at body_width={body_width} lang={lang}: measured={measured_width}"
                );
            }
        }
    }

    #[test]
    fn short_window_labels_answer_every_catalog_key() {
        for lang in ["zh", "en"] {
            for key in [
                "window_5h",
                "window_weekly",
                "window_monthly",
                "window_monthly_code",
                "window_total",
                "window_basic",
                "window_on_demand",
                "window_bonus",
                "window_unknown",
            ] {
                assert!(!short_window_label(lang, key).is_empty());
            }
        }
    }
}
