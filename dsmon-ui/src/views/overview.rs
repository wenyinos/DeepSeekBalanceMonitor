//! Every account at a glance: totals per currency and compact cards per
//! account, ordered with the ones closest to their line first.

use std::collections::BTreeMap;

use dsmon_core::catalog::{self, Mode};
use dsmon_core::config::{AccountConfig, AppConfig};
use dsmon_core::history::{format_amount, format_percent};
use dsmon_core::model::preferred_balance;
use dsmon_core::monitor::{Snapshot, Subscription};
use egui::{Align2, CornerRadius, FontId, RichText, Sense};

use super::{badge, card, status_color, status_dot, usage_color, View};
use crate::fonts::DIGITS_FAMILY;
use crate::icons::{self, ButtonTone, Icon};
use crate::notify::format::format_busy_hours;

/// What the page asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Open the account's platform page, with this account selected.
    Open { platform: String, account: String },
    /// Open the subscriptions page for a package account.
    OpenSubscriptions,
    /// Trigger an immediate refresh across configured accounts.
    Refresh,
    /// Open the settings page to configure accounts.
    OpenSettings,
}

/// Draws the page.
pub fn show(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    config: &AppConfig,
    configured: &std::collections::BTreeSet<String>,
) -> Option<Action> {
    let mut action = None;
    let accounts: Vec<&AccountConfig> = dsmon_core::accounts::all(config)
        .filter(|account| configured.contains(&account.id))
        .collect();

    if accounts.is_empty() {
        if super::empty_state(
            ui,
            view,
            Icon::Overview,
            view.text("overview_no_accounts"),
            view.text("guide_step_1"),
            view.text("go_to_settings"),
        ) {
            return Some(Action::OpenSettings);
        }
        return None;
    }

    if totals_header(ui, view, snapshot, &accounts) {
        action = Some(Action::Refresh);
    }

    let mut ordered = accounts;
    ordered.sort_by(|left, right| {
        risk(left, snapshot, config)
            .partial_cmp(&risk(right, snapshot, config))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Adaptive column count eliminates dead horizontal space for single
    // accounts and fills wide windows evenly.
    let cols = if ordered.len() == 1 {
        1
    } else if ordered.len() >= 3 && ui.available_width() >= 700.0 {
        3
    } else {
        2
    };

    if cols == 1 {
        if let Some(chosen) = account_card(ui, view, snapshot, config, ordered[0]) {
            action = Some(chosen);
        }
    } else {
        for chunk in ordered.chunks(cols) {
            ui.columns(cols, |columns| {
                for (slot, account) in chunk.iter().enumerate() {
                    if let Some(chosen) =
                        account_card(&mut columns[slot], view, snapshot, config, account)
                    {
                        action = Some(chosen);
                    }
                }
            });
        }
    }

    action
}

/// A figure no reading can be compared against sorts to the end.
fn risk(account: &AccountConfig, snapshot: &Snapshot, config: &AppConfig) -> f64 {
    if snapshot.balance_errors.contains_key(&account.id) {
        return -1.0;
    }

    let Some(meta) = catalog::find(&account.platform) else {
        return 2.0;
    };
    match meta.mode {
        Mode::Payg => {
            let Some(balances) = snapshot.balances.get(&account.id) else {
                return 2.0;
            };
            let Some((_, balance)) = preferred_balance(balances) else {
                return 2.0;
            };
            let line = if account.alert_threshold > 0.0 {
                account.alert_threshold
            } else if account.platform == dsmon_core::storage::KEY_DEEPSEEK {
                config.threshold_yuan
            } else {
                0.0
            };
            if line > 0.0 {
                balance.total_balance / line
            } else {
                1.0
            }
        }
        Mode::Package => match snapshot.packages.get(&account.id) {
            Some(Subscription::Loaded(quota)) => quota
                .values()
                .map(|window| window.percent_remaining)
                .fold(f64::INFINITY, f64::min),
            Some(Subscription::Failed(_)) => -1.0,
            _ => 2.0,
        },
    }
}

/// Compact header strip with per-currency totals, last check time and refresh.
/// Returns `true` when the refresh button is clicked.
fn totals_header(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    accounts: &[&AccountConfig],
) -> bool {
    let palette = view.palette;
    let mut refresh = false;

    let mut sums: BTreeMap<String, f64> = BTreeMap::new();
    for account in accounts {
        if !catalog::find(&account.platform).is_some_and(|meta| meta.mode == Mode::Payg) {
            continue;
        }
        let Some(balances) = snapshot.balances.get(&account.id) else {
            continue;
        };
        let Some((currency, balance)) = preferred_balance(balances) else {
            continue;
        };
        *sums.entry(currency.clone()).or_default() += balance.total_balance;
    }

    card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("overview_tab"))
                    .size(16.0)
                    .strong()
                    .color(palette.text_primary),
            );
            badge(
                ui,
                &format!("{} {}", accounts.len(), view.text("accounts_count")),
                palette.text_secondary,
                palette.bg_input,
            );
            if !sums.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(view.text("overview_total"))
                        .color(palette.text_secondary)
                        .size(12.0),
                );
                for (currency, total) in sums {
                    ui.label(
                        RichText::new(format_amount(total))
                            .font(FontId::new(
                                16.0,
                                egui::FontFamily::Name(DIGITS_FAMILY.into()),
                            ))
                            .color(palette.text_primary),
                    );
                    ui.label(
                        RichText::new(currency)
                            .size(11.0)
                            .color(palette.text_secondary),
                    );
                }
            }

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

    refresh
}

fn account_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    config: &AppConfig,
    account: &AccountConfig,
) -> Option<Action> {
    let palette = view.palette;
    let meta = catalog::find(&account.platform)?;
    let error = snapshot.balance_errors.get(&account.id);
    let failed = error.is_some()
        || matches!(
            snapshot.packages.get(&account.id),
            Some(Subscription::Failed(_))
        );
    let dot = if failed {
        palette.destructive
    } else if low(account, snapshot, config) {
        palette.warning
    } else {
        palette.positive
    };

    let panel = card(ui, palette, |ui| {
        ui.set_min_height(104.0);
        ui.horizontal(|ui| {
            status_dot(ui, dot);
            ui.add(
                egui::Label::new(
                    RichText::new(account.label())
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                )
                .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                badge(
                    ui,
                    meta.display_name,
                    palette.text_secondary,
                    palette.bg_input,
                );
            });
        });
        ui.add_space(6.0);

        match meta.mode {
            Mode::Payg => payg_body(ui, view, snapshot, account),
            Mode::Package => package_body(ui, view, snapshot, meta, account),
        }

        if let Some(error) = error {
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(RichText::new(error).color(palette.destructive).size(11.0))
                    .truncate(),
            )
            .on_hover_text(error);
        }
    });

    let response = ui.interact(
        panel,
        ui.make_persistent_id(("overview-card", &account.id)),
        Sense::click(),
    );
    if response.clicked() {
        return Some(match meta.mode {
            Mode::Package => Action::OpenSubscriptions,
            Mode::Payg => Action::Open {
                platform: account.platform.clone(),
                account: account.id.clone(),
            },
        });
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    None
}

fn payg_body(ui: &mut egui::Ui, view: &View<'_>, snapshot: &Snapshot, account: &AccountConfig) {
    let palette = view.palette;
    let preferred = snapshot
        .balances
        .get(&account.id)
        .and_then(preferred_balance);
    let (amount, currency) = preferred
        .map(|(currency, balance)| (format_amount(balance.total_balance), currency.as_str()))
        .unwrap_or_else(|| ("--.--".to_owned(), "---"));

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(amount)
                .font(FontId::new(
                    22.0,
                    egui::FontFamily::Name(DIGITS_FAMILY.into()),
                ))
                .color(if preferred.is_some() {
                    palette.text_primary
                } else {
                    palette.text_secondary
                }),
        );
        ui.label(
            RichText::new(currency)
                .size(11.5)
                .color(palette.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.vertical(|ui| {
                if let Some((spend_currency, spent)) = snapshot.today_spend.get(&account.id) {
                    ui.label(
                        RichText::new(format!(
                            "{} {} {spend_currency}",
                            view.text("widget_today_spend"),
                            format_amount(*spent)
                        ))
                        .size(11.0)
                        .color(palette.text_secondary),
                    );
                }
                if let Some(rate) = snapshot.consumption_rates.get(&account.id) {
                    ui.label(
                        RichText::new(format!(
                            "{}/h · {}",
                            format_amount(rate.hourly_rate),
                            format_busy_hours(rate.busy_hours_left)
                        ))
                        .size(11.0)
                        .color(palette.text_secondary),
                    );
                }
            });
        });
    });

    ui.add_space(4.0);
    if let Some((_, balance)) = preferred {
        ui.label(
            RichText::new(format!(
                "{} {} · {} {}",
                view.text("topped_up"),
                format_amount(balance.topped_up_balance),
                view.text("granted"),
                format_amount(balance.granted_balance),
            ))
            .size(11.0)
            .color(palette.text_secondary),
        );
    } else {
        ui.label(
            RichText::new(view.text("not_checked"))
                .size(11.0)
                .color(palette.text_secondary),
        );
    }
}

fn package_body(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    meta: &catalog::PlatformMeta,
    account: &AccountConfig,
) {
    let palette = view.palette;
    let Some(Subscription::Loaded(quota)) = snapshot.packages.get(&account.id) else {
        ui.label(
            RichText::new(view.text("not_checked"))
                .size(11.5)
                .color(palette.text_secondary),
        );
        return;
    };

    let mut shown = 0usize;
    for name in meta.windows {
        let Some(entry) = quota.get(*name) else {
            continue;
        };
        if shown >= 3 {
            break;
        }
        compact_window_bar(ui, view, name, entry.usage_percent, palette.text_secondary);
        shown += 1;
    }

    if shown == 0 {
        for (name, entry) in quota.iter().take(3) {
            compact_window_bar(ui, view, name, entry.usage_percent, palette.text_secondary);
        }
    }

    if let Some(status) = snapshot.platform_status.get(meta.key) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            status_dot(ui, status_color(palette, status));
            ui.label(
                RichText::new(crate::i18n::status_text(view.lang, status))
                    .size(11.0)
                    .color(palette.text_secondary),
            );
        });
    }
}

fn compact_window_bar(
    ui: &mut egui::Ui,
    view: &View<'_>,
    window: &str,
    usage_percent: f64,
    label_color: egui::Color32,
) {
    let palette = view.palette;
    let width = ui.available_width();
    let (row_rect, _) = ui.allocate_exact_size(egui::vec2(width, 18.0), Sense::hover());
    let label_w = 52.0_f32;
    let pct_w = 46.0_f32;
    let gap = 6.0_f32;

    let label_rect = egui::Rect::from_min_max(
        row_rect.min,
        egui::pos2(
            (row_rect.left() + label_w).min(row_rect.right()),
            row_rect.bottom(),
        ),
    );
    let pct_rect = egui::Rect::from_min_max(
        egui::pos2(
            (row_rect.right() - pct_w).max(label_rect.right() + gap),
            row_rect.top(),
        ),
        row_rect.max,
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
        view.text(catalog::window_label_key(window)),
        FontId::proportional(11.0),
        label_color,
    );
    ui.painter()
        .rect_filled(bar_rect, CornerRadius::same(3), palette.bg_input);
    let fraction = (usage_percent as f32 / 100.0).clamp(0.0, 1.0);
    if fraction > 0.0 {
        let filled = egui::Rect::from_min_size(
            bar_rect.min,
            egui::vec2(bar_rect.width() * fraction, bar_rect.height()),
        );
        ui.painter().rect_filled(
            filled,
            CornerRadius::same(3),
            usage_color(palette, usage_percent as f32),
        );
    }
    ui.painter().text(
        egui::pos2(pct_rect.right(), row_rect.center().y),
        Align2::RIGHT_CENTER,
        format_percent(usage_percent),
        FontId::new(11.5, egui::FontFamily::Name(DIGITS_FAMILY.into())),
        palette.text_primary,
    );
}

/// Whether the account sits below its line, which is what turns the dot amber.
fn low(account: &AccountConfig, snapshot: &Snapshot, config: &AppConfig) -> bool {
    let Some(meta) = catalog::find(&account.platform) else {
        return false;
    };
    match meta.mode {
        Mode::Payg => {
            let Some((_, balance)) = snapshot
                .balances
                .get(&account.id)
                .and_then(preferred_balance)
            else {
                return false;
            };
            let line = if account.alert_threshold > 0.0 {
                account.alert_threshold
            } else if account.platform == dsmon_core::storage::KEY_DEEPSEEK {
                config.threshold_yuan
            } else {
                0.0
            };
            account.alert_enabled && line > 0.0 && balance.total_balance < line
        }
        Mode::Package => snapshot
            .packages
            .get(&account.id)
            .and_then(|reading| match reading {
                Subscription::Loaded(quota) => quota
                    .values()
                    .map(|window| window.percent_remaining)
                    .fold(None, |lowest: Option<f64>, remaining| {
                        Some(lowest.map_or(remaining, |value| value.min(remaining)))
                    }),
                _ => None,
            })
            .is_some_and(|remaining| {
                account.alert_enabled
                    && remaining
                        < if account.alert_threshold > 0.0 {
                            account.alert_threshold
                        } else {
                            config.threshold_package_percent
                        }
            }),
    }
}
