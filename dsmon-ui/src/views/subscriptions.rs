//! Subscriptions page: compact unified cards pairing each plan's quota windows
//! with its billing-cycle usage bar chart and manual reset-day selector.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use dsmon_core::catalog::{self, window_label_key, Mode, PlatformMeta};
use dsmon_core::config::MAX_BILLING_DAY;
use dsmon_core::history::{cycle_usages, CycleUsage};
use dsmon_core::model::{PackageQuota, SubscriptionPoint};
use dsmon_core::monitor::{Snapshot, Subscription};
use dsmon_core::platforms::format_reset_seconds;
use dsmon_core::storage;
use egui::{Align2, CornerRadius, CursorIcon, FontId, RichText, Sense, Stroke};

use super::{badge, card, status_color, status_dot, usage_color, View};
use crate::fonts::DIGITS_FAMILY;
use crate::icons::{self, ButtonTone, Icon};
use crate::theme::Palette;

/// How far back each plan's cycle history is loaded (clamped by retention).
const HISTORY_DAYS: u64 = 180;

/// What the page asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A subscription account's monthly reset/billing day was edited.
    BillingDay(String, u8),
    /// Re-read the quotas, leaving balances alone.
    Refresh,
    /// Jump to Settings to add a subscription account.
    OpenSettings,
}

/// Page state, owned by the application.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// Logged readings per account id for the primary window.
    pub history: BTreeMap<String, Vec<SubscriptionPoint>>,
    /// Legacy fallback billing day for Command Code when an account has none.
    pub billing_day: u8,
    /// Per-account chart mode: `false` = daily bars in selected cycle,
    /// `true` = total usage per billing cycle.
    pub show_cycles: BTreeMap<String, bool>,
    /// Per-account cycle offset back from the current cycle (`0` = latest).
    pub cycle_offset: BTreeMap<String, usize>,
}

impl State {
    pub fn new(billing_day: u8) -> Self {
        Self {
            billing_day,
            ..Default::default()
        }
    }

    /// Reloads every subscription account's primary-window readings.
    ///
    /// Prefers the catalog priority order (`total` -> `monthly` ->
    /// `monthly_code` -> `weekly` -> `5h`) and falls back to the first window
    /// that actually has logged points so plans without a weekly/monthly bucket
    /// still display charts.
    pub fn reload(&mut self, accounts: &[dsmon_core::config::AccountConfig]) {
        const PRIORITY: [&str; 5] = ["total", "monthly", "monthly_code", "weekly", "5h"];
        self.history = accounts
            .iter()
            .filter_map(|account| {
                let meta =
                    catalog::find(&account.platform).filter(|meta| meta.mode == Mode::Package)?;
                let mut found = Vec::new();
                for window in PRIORITY {
                    if !meta.windows.contains(&window) {
                        continue;
                    }
                    let points = storage::subscription_usage_history(
                        &account.id,
                        &account.platform,
                        window,
                        HISTORY_DAYS,
                    )
                    .unwrap_or_default();
                    if !points.is_empty() {
                        found = points;
                        break;
                    }
                }
                Some((account.id.clone(), found))
            })
            .collect();
    }
}

/// Draws the page.
pub fn show(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    state: &mut State,
    accounts: &[dsmon_core::config::AccountConfig],
    configured: &std::collections::BTreeSet<String>,
) -> Option<Action> {
    let palette = view.palette;
    let mut refresh = false;
    let mut billing_day = None;

    let configured: Vec<(&PlatformMeta, &dsmon_core::config::AccountConfig)> = accounts
        .iter()
        .filter(|account| configured.contains(&account.id))
        .filter_map(|account| {
            catalog::find(&account.platform)
                .filter(|meta| meta.mode == Mode::Package)
                .map(|meta| (meta, account))
        })
        .collect();

    if configured.is_empty() {
        if super::empty_state(
            ui,
            view,
            Icon::Layers,
            view.text("no_subscriptions"),
            view.text("package_accounts_hint"),
            view.text("go_to_settings"),
        ) {
            return Some(Action::OpenSettings);
        }
        return None;
    }

    card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("subscription_tab"))
                    .size(16.0)
                    .strong()
                    .color(palette.text_primary),
            );
            badge(
                ui,
                &format!("{} {}", configured.len(), view.text("accounts_count")),
                palette.text_secondary,
                palette.bg_input,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if snapshot.checking {
                    view.text("checking")
                } else {
                    view.text("refresh")
                };
                if icons::compact_button(ui, palette, Icon::Refresh, label, ButtonTone::Secondary)
                    .clicked()
                {
                    refresh = true;
                }
                if let Some(checked) = snapshot.last_check {
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            view.text("last_check"),
                            dsmon_core::time::format_local(checked)
                        ))
                        .size(11.5)
                        .color(palette.text_secondary),
                    );
                }
            });
        });
    });

    let max_windows = configured
        .iter()
        .map(|(meta, _)| meta.windows.len())
        .max()
        .unwrap_or(2);
    let any_loaded = configured.iter().any(|(_, account)| {
        matches!(
            snapshot.packages.get(&account.id),
            Some(Subscription::Loaded(_))
        )
    });
    let paired_height = plan_card_height(max_windows, any_loaded);
    let today = Local::now().date_naive();

    for chunk in configured.chunks(2) {
        let row_height = if chunk.len() == 2 { paired_height } else { 0.0 };
        ui.columns(2, |columns| {
            for (slot, (meta, account)) in chunk.iter().enumerate() {
                if let Some(edited) = plan_card(
                    &mut columns[slot],
                    view,
                    snapshot,
                    state,
                    meta,
                    account,
                    row_height,
                    today,
                ) {
                    billing_day = Some((account.id.clone(), edited));
                }
            }
        });
    }

    if refresh {
        return Some(Action::Refresh);
    }
    billing_day.map(|(account, day)| Action::BillingDay(account, day))
}

fn account_title(meta: &PlatformMeta, account: &dsmon_core::config::AccountConfig) -> String {
    if account.name.trim().is_empty() {
        meta.display_name.to_owned()
    } else {
        account.name.clone()
    }
}

/// Resolves the monthly reset/billing day for one account:
/// manual setting -> monthly API reset date -> legacy Command Code fallback -> 1.
fn effective_billing_day(
    account: &dsmon_core::config::AccountConfig,
    snapshot: &Snapshot,
    fallback_day: u8,
) -> u8 {
    if let Some(day) = account.billing_day {
        return day.clamp(1, MAX_BILLING_DAY);
    }
    if let Some(Subscription::Loaded(quota)) = snapshot.packages.get(&account.id) {
        if let Some(monthly) = quota.get("monthly") {
            if monthly.reset_in_sec > 0 {
                let target =
                    (Local::now() + ChronoDuration::seconds(monthly.reset_in_sec)).date_naive();
                return target.day().clamp(1, u32::from(MAX_BILLING_DAY)) as u8;
            }
        }
    }
    if account.platform == storage::KEY_COMMAND_CODE {
        fallback_day.clamp(1, MAX_BILLING_DAY)
    } else {
        1
    }
}

fn plan_card_height(windows: usize, has_chart: bool) -> f32 {
    super::subscription_card_height(windows)
        + if has_chart {
            super::SUBSCRIPTION_CHART_SECTION_HEIGHT
        } else {
            0.0
        }
}

/// One unified card containing quota bars and the embedded billing-cycle chart.
/// Returns the newly edited billing day when the user adjusts it.
#[allow(clippy::too_many_arguments)]
fn plan_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    state: &mut State,
    meta: &PlatformMeta,
    account: &dsmon_core::config::AccountConfig,
    height: f32,
    today: NaiveDate,
) -> Option<u8> {
    let palette = view.palette;
    let reading = snapshot.packages.get(&account.id);
    let title = account_title(meta, account);
    let active_day = effective_billing_day(account, snapshot, state.billing_day);
    let mut edited_day = None;

    card(ui, palette, |ui| {
        if height > 0.0 {
            ui.set_min_height(height);
        }

        // Heading row: title + optional inline status + per-account reset day.
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(14.5)
                            .color(palette.text_primary)
                            .strong(),
                    )
                    .truncate(),
                );
                if let Some(status) = snapshot.platform_status.get(meta.key) {
                    status_dot(ui, status_color(palette, status));
                    ui.label(
                        RichText::new(crate::i18n::status_text(view.lang, status))
                            .size(11.0)
                            .color(palette.text_secondary),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut day = active_day;
                    if ui
                        .add(
                            egui::DragValue::new(&mut day)
                                .range(1..=MAX_BILLING_DAY)
                                .speed(0.2),
                        )
                        .on_hover_text(view.text("billing_day_tip"))
                        .changed()
                    {
                        edited_day = Some(day);
                    }
                    ui.label(
                        RichText::new(view.text("billing_day_label"))
                            .size(11.0)
                            .color(palette.text_secondary),
                    )
                    .on_hover_text(view.text("billing_day_tip"));
                });
            },
        );
        ui.add_space(2.0);

        match reading {
            Some(Subscription::Loaded(quota)) => {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for name in meta.windows {
                        let usage = usage_of(quota, name);
                        if usage.is_none() {
                            continue;
                        }
                        let mut detail = pace_line(view, palette, snapshot, &account.id, name);
                        if matches!(
                            meta.key,
                            "codearts"
                                | "mimo_token_plan"
                                | "stepfun_plan_cn"
                                | "stepfun_plan_global"
                        ) {
                            if let Some(window) = quota.get(*name) {
                                if let (Some(used), Some(cap)) = (window.used, window.cap) {
                                    let credits = format!(
                                        "{} {:.0} / {:.0}",
                                        view.text("credits_left"),
                                        (cap - used).max(0.0),
                                        cap
                                    );
                                    detail = Some(match detail {
                                        Some((pace, color)) => {
                                            (format!("{pace} · {credits}"), color)
                                        }
                                        None => (credits, palette.text_secondary),
                                    });
                                }
                            }
                        }
                        window_row(
                            ui,
                            palette,
                            view.text(window_label_key(name)),
                            usage,
                            detail,
                        );
                    }
                });

                // Embedded cycle usage chart inside the same card.
                embedded_chart_section(ui, view, state, meta, &account.id, active_day, today);
            }
            Some(Subscription::Failed(error)) => {
                let message = format!("{} {error}", view.text("package_refresh_failed"));
                ui.add(
                    egui::Label::new(RichText::new(message).color(palette.destructive).size(12.0))
                        .truncate(),
                )
                .on_hover_text(error);
            }
            _ => {
                ui.label(
                    RichText::new(view.text("package_not_configured"))
                        .color(palette.text_secondary)
                        .size(12.0),
                );
            }
        }
    });

    edited_day
}

/// The used share of one window, absent when the plan does not report it.
fn usage_of(quota: &PackageQuota, name: &str) -> Option<(f64, i64)> {
    quota
        .get(name)
        .map(|window| (window.usage_percent, window.reset_in_sec))
}

/// One compact quota window row with deterministic heights across fonts.
fn window_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    window: Option<(f64, i64)>,
    pace: Option<(String, egui::Color32)>,
) {
    let width = ui.available_width();
    let (row_rect, response) = ui.allocate_exact_size(egui::vec2(width, 18.0), Sense::hover());
    let reset_text = window
        .filter(|(_, reset)| *reset > 0)
        .map(|(_, reset)| format_reset_seconds(reset));
    let has_reset = reset_text.is_some();
    let reset_font = FontId::proportional(10.5);
    let label_w = 58.0_f32;
    let pct_w = 50.0_f32;
    let reset_w = reset_text
        .as_deref()
        .map(|text| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), reset_font.clone(), palette.text_secondary)
                .size()
                .x
                .ceil()
                .clamp(44.0, 84.0)
        })
        .unwrap_or(0.0);
    let gap = 6.0_f32;

    let label_rect = egui::Rect::from_min_max(
        row_rect.min,
        egui::pos2(
            (row_rect.left() + label_w).min(row_rect.right()),
            row_rect.bottom(),
        ),
    );
    let reset_left = row_rect.right() - reset_w;
    let pct_right = if has_reset {
        reset_left - gap
    } else {
        row_rect.right()
    };
    let pct_left = (pct_right - pct_w).max(label_rect.right() + gap);
    let pct_rect = egui::Rect::from_min_max(
        egui::pos2(pct_left, row_rect.top()),
        egui::pos2(pct_right, row_rect.bottom()),
    );
    let bar_left = label_rect.right() + gap;
    let bar_right = (pct_rect.left() - gap).max(bar_left + 12.0);
    let bar_rect = egui::Rect::from_center_size(
        egui::pos2((bar_left + bar_right) * 0.5, row_rect.center().y),
        egui::vec2((bar_right - bar_left).max(0.0), 5.0),
    );

    ui.painter().with_clip_rect(label_rect).text(
        egui::pos2(label_rect.left(), row_rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        palette.text_secondary,
    );

    let (percent, _reset_in_sec) = window.unwrap_or((0.0, 0));
    ui.painter()
        .rect_filled(bar_rect, CornerRadius::same(3), palette.bg_input);
    let fraction = (percent / 100.0).clamp(0.0, 1.0) as f32;
    if fraction > 0.0 {
        let filled = egui::Rect::from_min_size(
            bar_rect.min,
            egui::vec2(bar_rect.width() * fraction, bar_rect.height()),
        );
        ui.painter().rect_filled(
            filled,
            CornerRadius::same(3),
            usage_color(palette, percent as f32),
        );
    }

    let pct_text = match window {
        Some((p, _)) => dsmon_core::history::format_percent(p),
        None => "--".to_owned(),
    };
    ui.painter().text(
        egui::pos2(pct_rect.right(), row_rect.center().y),
        Align2::RIGHT_CENTER,
        pct_text,
        FontId::new(11.5, egui::FontFamily::Name(DIGITS_FAMILY.into())),
        palette.text_primary,
    );

    if let Some(text) = reset_text {
        let reset_rect =
            egui::Rect::from_min_max(egui::pos2(reset_left, row_rect.top()), row_rect.max);
        ui.painter().with_clip_rect(reset_rect).text(
            egui::pos2(reset_rect.right(), row_rect.center().y),
            Align2::RIGHT_CENTER,
            text,
            reset_font,
            palette.text_secondary,
        );
    }

    if let Some((text, color)) = pace {
        let (pace_rect, _) = ui.allocate_exact_size(egui::vec2(width, 13.0), Sense::hover());
        ui.painter().with_clip_rect(pace_rect).text(
            egui::pos2(pace_rect.left(), pace_rect.center().y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(10.5),
            color,
        );
    }

    if let Some((p, reset)) = window {
        let tip = if reset > 0 {
            format!(
                "{label}: {} · {}",
                dsmon_core::history::format_percent(p),
                format_reset_seconds(reset)
            )
        } else {
            format!("{label}: {}", dsmon_core::history::format_percent(p))
        };
        response.on_hover_text(tip);
    }
}

/// The pace of one window of one plan, for the line under its bar.
fn pace_line(
    view: &View<'_>,
    palette: &Palette,
    snapshot: &Snapshot,
    platform: &str,
    window: &str,
) -> Option<(String, egui::Color32)> {
    let rate = snapshot.window_rates.get(platform)?.get(window)?;
    let pace = format!(
        "{} {}",
        view.text("pace_per_day"),
        dsmon_core::history::format_percent(rate.percent_per_day())
    );

    Some(if rate.runs_out_first() {
        (
            format!("{pace} · {}", view.text("quota_runs_out")),
            palette.destructive,
        )
    } else {
        (pace, palette.text_secondary)
    })
}

/// Compact billing-cycle usage chart embedded at the bottom of a plan card.
fn embedded_chart_section(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    meta: &PlatformMeta,
    account_id: &str,
    billing_day: u8,
    today: NaiveDate,
) {
    let palette = view.palette;
    let (cycles, unit) = {
        let points = state
            .history
            .get(account_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let uses_raw = points
            .last()
            .is_some_and(|p| (p.cap - 100.0).abs() > 0.01 && p.cap > 0.0);
        let is_credits = uses_raw
            && matches!(
                meta.key,
                "codearts" | "mimo_token_plan" | "stepfun_plan_cn" | "stepfun_plan_global"
            );
        let unit = if is_credits {
            view.text("credits_unit")
        } else if uses_raw {
            ""
        } else {
            "%"
        };
        (cycle_usages(points, billing_day, today), unit)
    };
    let show_cycles = state.show_cycles.get(account_id).copied().unwrap_or(false);
    let max_offset = cycles.len().saturating_sub(1);
    let offset = state
        .cycle_offset
        .get(account_id)
        .copied()
        .unwrap_or(0)
        .min(max_offset);

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;

        let (div_rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().line_segment(
            [div_rect.left_center(), div_rect.right_center()],
            Stroke::new(1.0, palette.border),
        );

        let header_h = 20.0;
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(width, header_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if cycles.is_empty() {
                    ui.label(
                        RichText::new(view.text("daily_usage"))
                            .size(11.0)
                            .color(palette.text_secondary),
                    );
                    return;
                }

                let selected_index = cycles.len() - 1 - offset;
                let selected = &cycles[selected_index];
                let summary = if show_cycles {
                    format!(
                        "{} · {} {}",
                        view.text("cycle_view_cycles"),
                        view.text("cycle_total_label"),
                        format_value(selected.total, unit)
                    )
                } else {
                    format!(
                        "{}-{} · {} {}",
                        selected.start.format("%m/%d"),
                        selected.end.format("%m/%d"),
                        view.text("cycle_total_label"),
                        format_value(selected.total, unit)
                    )
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(summary)
                            .size(11.0)
                            .color(palette.text_secondary),
                    )
                    .truncate(),
                );

                if cycles.len() > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let toggle_label = if show_cycles {
                            view.text("cycle_view_daily")
                        } else {
                            view.text("cycle_view_cycles")
                        };
                        if mini_pill(ui, palette, toggle_label).clicked() {
                            state
                                .show_cycles
                                .insert(account_id.to_owned(), !show_cycles);
                        }
                        if !show_cycles {
                            let can_next = offset > 0;
                            if arrow_button(ui, palette, true, can_next)
                                .on_hover_text(view.text("cycle_next_tip"))
                                .clicked()
                                && can_next
                            {
                                state.cycle_offset.insert(account_id.to_owned(), offset - 1);
                            }
                            let can_prev = offset < max_offset;
                            if arrow_button(ui, palette, false, can_prev)
                                .on_hover_text(view.text("cycle_prev_tip"))
                                .clicked()
                                && can_prev
                            {
                                state.cycle_offset.insert(account_id.to_owned(), offset + 1);
                            }
                        }
                    });
                }
            },
        );

        if cycles.is_empty() {
            let (msg_rect, _) = ui.allocate_exact_size(egui::vec2(width, 20.0), Sense::hover());
            ui.painter().with_clip_rect(msg_rect).text(
                egui::pos2(msg_rect.left(), msg_rect.center().y),
                Align2::LEFT_CENTER,
                view.text("trend_needs_data"),
                FontId::proportional(11.0),
                palette.text_secondary,
            );
            return;
        }

        if show_cycles {
            draw_cycle_bars(ui, palette, account_id, &cycles, unit);
        } else {
            let selected_index = cycles.len() - 1 - offset;
            draw_daily_bars(ui, palette, account_id, &cycles[selected_index], unit);
        }
    });
}

fn draw_daily_bars(
    ui: &mut egui::Ui,
    palette: &Palette,
    account_id: &str,
    cycle: &CycleUsage,
    unit: &str,
) {
    let entries: Vec<(String, f64, String)> = cycle
        .days
        .iter()
        .map(|day| {
            let short = day.date.get(5..).unwrap_or(&day.date).replace('-', "/");
            let tip = format!("{} · {}", day.date, format_value(day.used, unit));
            (short, day.used, tip)
        })
        .collect();
    draw_bar_chart(ui, palette, ("cycle-daily", account_id), &entries, unit);
}

fn draw_cycle_bars(
    ui: &mut egui::Ui,
    palette: &Palette,
    account_id: &str,
    cycles: &[CycleUsage],
    unit: &str,
) {
    let entries: Vec<(String, f64, String)> = cycles
        .iter()
        .map(|cycle| {
            let label = format!(
                "{}-{}",
                cycle.start.format("%m/%d"),
                cycle.end.format("%m/%d")
            );
            let tip = format!("{label} · {}", format_value(cycle.total, unit));
            (label, cycle.total, tip)
        })
        .collect();
    draw_bar_chart(ui, palette, ("cycle-totals", account_id), &entries, unit);
}

fn draw_bar_chart(
    ui: &mut egui::Ui,
    palette: &Palette,
    id_salt: (&str, &str),
    entries: &[(String, f64, String)],
    unit: &str,
) {
    let width = ui.available_width();
    let (chart_rect, _) = ui.allocate_exact_size(egui::vec2(width, 76.0), Sense::hover());
    if entries.is_empty() {
        return;
    }

    let max_val = entries
        .iter()
        .map(|(_, value, _)| *value)
        .fold(0.0_f64, f64::max);
    let top_y = chart_rect.top() + 13.0;
    let bottom_y = chart_rect.bottom() - 15.0;
    let plot_h = (bottom_y - top_y).max(16.0);

    // Subtle baseline and midpoint guide.
    ui.painter().line_segment(
        [
            egui::pos2(chart_rect.left(), bottom_y),
            egui::pos2(chart_rect.right(), bottom_y),
        ],
        Stroke::new(1.0, palette.border),
    );
    ui.painter().line_segment(
        [
            egui::pos2(chart_rect.left(), top_y + plot_h * 0.5),
            egui::pos2(chart_rect.right(), top_y + plot_h * 0.5),
        ],
        Stroke::new(0.8, palette.border.gamma_multiply(0.5)),
    );

    ui.painter().text(
        egui::pos2(chart_rect.right(), chart_rect.top() + 6.0),
        Align2::RIGHT_CENTER,
        format!("max {}", format_value(max_val, unit)),
        FontId::proportional(9.5),
        palette.text_secondary,
    );

    let count = entries.len();
    let slot_w = chart_rect.width() / count as f32;
    let gap = if count > 18 { 2.0 } else { 4.0 };
    let bar_w = (slot_w - gap).clamp(3.0, 28.0);
    let last_index = count - 1;

    for (index, (_, value, tip)) in entries.iter().enumerate() {
        let cx = chart_rect.left() + slot_w * (index as f32 + 0.5);
        let hit_rect = egui::Rect::from_min_max(
            egui::pos2(cx - slot_w * 0.5, top_y),
            egui::pos2(cx + slot_w * 0.5, bottom_y),
        );
        let response = ui.interact(
            hit_rect,
            ui.make_persistent_id((id_salt, index)),
            Sense::hover(),
        );
        let hovered = response.hovered();

        let (bar_h, color) = if max_val > 0.0 && *value > 0.0 {
            let h = ((*value / max_val) as f32 * plot_h).max(3.0);
            let c = if hovered || index == last_index {
                palette.accent
            } else {
                palette.accent.gamma_multiply(0.75)
            };
            (h, c)
        } else {
            (2.0, palette.bg_input)
        };
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(cx - bar_w * 0.5, bottom_y - bar_h),
            egui::pos2(cx + bar_w * 0.5, bottom_y),
        );
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(2), color);

        if hovered {
            response.on_hover_text(tip);
        }
    }

    // X-axis edge and midpoint labels without overlapping.
    let axis_y = chart_rect.bottom() - 6.0;
    let axis_font = FontId::proportional(9.5);
    ui.painter().text(
        egui::pos2(chart_rect.left(), axis_y),
        Align2::LEFT_CENTER,
        &entries[0].0,
        axis_font.clone(),
        palette.text_secondary,
    );
    if count >= 3 {
        let mid = count / 2;
        ui.painter().text(
            egui::pos2(chart_rect.center().x, axis_y),
            Align2::CENTER_CENTER,
            &entries[mid].0,
            axis_font.clone(),
            palette.text_secondary,
        );
    }
    if count >= 2 {
        ui.painter().text(
            egui::pos2(chart_rect.right(), axis_y),
            Align2::RIGHT_CENTER,
            &entries[last_index].0,
            axis_font,
            palette.text_secondary,
        );
    }
}

fn format_value(value: f64, unit: &str) -> String {
    if unit == "%" {
        dsmon_core::history::format_percent(value)
    } else if unit.is_empty() {
        format!("{value:.1}")
    } else if (value - value.round()).abs() < 0.05 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn mini_pill(ui: &mut egui::Ui, palette: &Palette, text: &str) -> egui::Response {
    let font = FontId::proportional(10.0);
    let w = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), palette.text_primary)
        .size()
        .x
        + 10.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(w, 18.0), Sense::click());
    let bg = if response.hovered() {
        palette.bg_hover
    } else {
        palette.bg_input
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        palette.text_primary,
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

fn arrow_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    right: bool,
    enabled: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::click());
    let bg = if enabled && response.hovered() {
        palette.bg_hover
    } else {
        palette
            .bg_input
            .gamma_multiply(if enabled { 1.0 } else { 0.45 })
    };
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.text_secondary.gamma_multiply(0.45)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    let c = rect.center();
    let pts = if right {
        vec![
            c + egui::vec2(-2.2, -3.5),
            c + egui::vec2(2.8, 0.0),
            c + egui::vec2(-2.2, 3.5),
        ]
    } else {
        vec![
            c + egui::vec2(2.2, -3.5),
            c + egui::vec2(-2.8, 0.0),
            c + egui::vec2(2.2, 3.5),
        ]
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card_height(plan: &str, rows: usize, with_history: bool) -> f32 {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let custom = BTreeMap::new();
        crate::theme::install(&context, Default::default(), &custom);
        crate::theme::set_mode(&context, crate::theme::ThemeMode::Dark);
        let palette = crate::theme::Palette::new(egui::Theme::Dark, Default::default(), &custom);
        let view = View {
            palette: &palette,
            lang: "zh",
        };
        let meta = catalog::find(plan).expect("the plan is in the catalog");

        let mut package = PackageQuota::new();
        let mut rates = BTreeMap::new();
        for name in meta.windows {
            package.insert(
                (*name).to_owned(),
                dsmon_core::model::QuotaWindow::from_percent(20.0, 3 * 3600),
            );
            rates.insert(
                (*name).to_owned(),
                dsmon_core::model::WindowRate {
                    percent_per_hour: 0.2,
                    hours_left: Some(30.0),
                    reset_in_sec: 3 * 3600,
                },
            );
        }

        let mut snapshot = Snapshot::default();
        if meta.key.starts_with("minimax_") {
            snapshot
                .platform_status
                .insert(meta.key.to_owned(), "none".to_owned());
        }
        snapshot
            .packages
            .insert(plan.to_owned(), Subscription::Loaded(package));
        snapshot.window_rates.insert(plan.to_owned(), rates);

        let mut state = State::new(1);
        let today = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        if with_history {
            state.history.insert(
                plan.to_owned(),
                vec![
                    SubscriptionPoint {
                        timestamp: "2026-12-18 10:00:00".to_owned(),
                        used: 10.0,
                        cap: 100.0,
                    },
                    SubscriptionPoint {
                        timestamp: "2026-12-20 10:00:00".to_owned(),
                        used: 24.0,
                        cap: 100.0,
                    },
                ],
            );
        }

        let height = plan_card_height(rows, with_history);
        let account = dsmon_core::config::AccountConfig {
            id: plan.to_owned(),
            platform: plan.to_owned(),
            name: meta.display_name.to_owned(),
            billing_day: Some(1),
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        };

        let mut measured = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let mut output = context.run_ui(input.clone(), |ui| {
                let _ = plan_card(
                    ui, &view, &snapshot, &mut state, meta, &account, height, today,
                );
                // `card()` appends 8pt of bottom spacing after the frame rect.
                measured = (ui.min_rect().height() - 8.0).max(0.0);
            });
            output.textures_delta.clear();
        }
        measured
    }

    #[test]
    fn a_card_takes_the_height_the_page_gives_it() {
        let page_chart = plan_card_height(3, true);
        let natural_chart = card_height("opencode_go", 0, true);
        assert!(
            page_chart + 24.0 >= natural_chart,
            "three windows with chart need {natural_chart} but the page gives {}",
            page_chart + 24.0
        );
        assert!(
            card_height("opencode_go", 3, true) >= page_chart + 24.0,
            "full unified card honors the paired floor height"
        );
        assert!(
            card_height("minimax_token_cn", 3, true) >= page_chart + 24.0,
            "a plan with inline service status fits the same height"
        );
    }

    #[test]
    fn a_missing_window_reads_as_nothing() {
        let mut quota = PackageQuota::new();
        quota.insert(
            "5h".to_owned(),
            dsmon_core::model::QuotaWindow::from_percent(25.0, 60),
        );

        assert_eq!(usage_of(&quota, "5h"), Some((25.0, 60)));
        assert_eq!(usage_of(&quota, "weekly"), None, "a window the plan omits");
    }
}
