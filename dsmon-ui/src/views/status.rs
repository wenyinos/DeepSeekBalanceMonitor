//! Status page: balance, service health and the balance trend.
//!
//! Single-account views stack health and trend summary beside the balance card
//! so no column sits half-empty, leaving maximum vertical room for the chart.

use chrono::{Datelike, Local, NaiveDate};
use dsmon_core::config::AppConfig;
use dsmon_core::model::preferred_balance;
use dsmon_core::monitor::Snapshot;
use egui::{FontId, RichText};

use super::{card, history, status_color, status_dot, View};
use crate::fonts::DIGITS_FAMILY;
use crate::icons::{self, ButtonTone, Icon};
use crate::notify::format::format_busy_hours;

/// What the page asks the application to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Poll the APIs again.
    Refresh,
    /// Reload the chart data for the current filters.
    ReloadHistory,
    /// Write the visible records to a CSV file.
    ExportHistory,
}

/// Draws the page.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    history: &mut history::State,
    platform: &str,
    accounts: &[dsmon_core::config::AccountConfig],
    configured: &std::collections::BTreeSet<String>,
    config: &AppConfig,
) -> Option<Action> {
    let mut refresh = false;
    let mut history_action = None;

    let of_platform: Vec<&dsmon_core::config::AccountConfig> = accounts
        .iter()
        .filter(|account| account.platform == platform && configured.contains(&account.id))
        .collect();
    if !of_platform
        .iter()
        .any(|account| account.id == history.account)
    {
        history.account = of_platform
            .first()
            .map(|account| account.id.clone())
            .unwrap_or_default();
    }

    if of_platform.len() == 1 {
        let account = of_platform[0];
        ui.columns(2, |columns| {
            balance_card(
                &mut columns[0],
                view,
                snapshot,
                config,
                account,
                0.0,
                &mut refresh,
            );
            if platform == dsmon_core::storage::KEY_DEEPSEEK {
                health_card(&mut columns[1], view, snapshot, 0.0);
            } else {
                let ids = [account.id.as_str()];
                connection_card(&mut columns[1], view, snapshot, &ids, 0.0);
            }
            history::show_summary(&mut columns[1], view, history, 0.0);
        });
    } else {
        for chunk in of_platform.chunks(2) {
            if chunk.len() == 1 {
                balance_card(ui, view, snapshot, config, chunk[0], 0.0, &mut refresh);
            } else {
                ui.columns(2, |columns| {
                    for (slot, account) in chunk.iter().enumerate() {
                        balance_card(
                            &mut columns[slot],
                            view,
                            snapshot,
                            config,
                            account,
                            super::SUMMARY_CARD_HEIGHT,
                            &mut refresh,
                        );
                    }
                });
            }
        }

        ui.columns(2, |columns| {
            history::show_summary(&mut columns[0], view, history, 68.0);
            if platform == dsmon_core::storage::KEY_DEEPSEEK {
                health_card(&mut columns[1], view, snapshot, 68.0);
            } else {
                let ids: Vec<&str> = of_platform
                    .iter()
                    .map(|account| account.id.as_str())
                    .collect();
                connection_card(&mut columns[1], view, snapshot, &ids, 68.0);
            }
        });
    }

    if let Some(action) = history::show_chart(ui, view, history, &of_platform) {
        history_action = Some(action);
    }

    if refresh {
        return Some(Action::Refresh);
    }
    history_action.map(|action| match action {
        history::Action::Reload => Action::ReloadHistory,
        history::Action::Export => Action::ExportHistory,
    })
}

fn balance_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    config: &AppConfig,
    account: &dsmon_core::config::AccountConfig,
    min_height: f32,
    refresh: &mut bool,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        if min_height > 0.0 {
            ui.set_min_height(min_height);
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(account.label())
                        .size(15.5)
                        .color(palette.text_primary)
                        .strong(),
                )
                .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if snapshot.checking {
                    view.text("checking")
                } else {
                    view.text("check_now")
                };
                if icons::compact_button(ui, palette, Icon::Refresh, label, ButtonTone::Secondary)
                    .clicked()
                {
                    *refresh = true;
                }
            });
        });

        let balances = snapshot.balances.get(&account.id);
        let preferred = balances.and_then(preferred_balance);
        let amount = preferred
            .map(|(_, balance)| dsmon_core::history::format_amount(balance.total_balance))
            .unwrap_or_else(|| "--.--".to_owned());
        let currency = preferred
            .map(|(currency, _)| currency.clone())
            .unwrap_or_else(|| "---".to_owned());

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(amount)
                    .font(FontId::new(
                        24.0,
                        egui::FontFamily::Name(DIGITS_FAMILY.into()),
                    ))
                    .color(if preferred.is_some() {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    }),
            );
            ui.add_space(4.0);
            ui.label(RichText::new(currency).color(palette.text_secondary));
        });

        let (topped, granted) = preferred
            .map(|(_, balance)| {
                (
                    dsmon_core::history::format_amount(balance.topped_up_balance),
                    dsmon_core::history::format_amount(balance.granted_balance),
                )
            })
            .unwrap_or_else(|| ("--".to_owned(), "--".to_owned()));
        ui.label(
            RichText::new(format!(
                "{} {} · {} {}",
                view.text("topped_up"),
                topped,
                view.text("granted"),
                granted,
            ))
            .color(palette.text_secondary)
            .size(12.0),
        );

        if let Some(rate) = snapshot.consumption_rates.get(&account.id) {
            ui.label(
                RichText::new(format!(
                    "{} {}/h · {} {}",
                    view.text("daily_rate"),
                    dsmon_core::history::format_amount(rate.hourly_rate),
                    view.text("estimated_remaining"),
                    format_busy_hours(rate.busy_hours_left)
                ))
                .color(palette.text_secondary)
                .size(11.0),
            );
            if let Some((_, balance)) = preferred {
                let line = if account.alert_threshold > 0.0 {
                    Some(account.alert_threshold)
                } else if account.platform == dsmon_core::storage::KEY_DEEPSEEK {
                    Some(config.threshold_yuan)
                } else {
                    None
                };
                if let Some(line) = line {
                    if rate.hourly_rate > 0.0 && balance.total_balance > line {
                        let hours = (balance.total_balance - line) / rate.hourly_rate;
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                view.text("threshold_crossing"),
                                format_busy_hours(hours)
                            ))
                            .color(palette.text_secondary)
                            .size(11.0),
                        );
                    }
                }
            }
        }

        if account.monthly_budget > 0.0 {
            let spent = snapshot
                .monthly_spend
                .get(&account.id)
                .copied()
                .unwrap_or(0.0);
            let over = spent >= account.monthly_budget;
            ui.label(
                RichText::new(format!(
                    "{} {} / {} {}",
                    view.text("budget_spent"),
                    dsmon_core::history::format_amount(spent),
                    view.text("budget_label"),
                    dsmon_core::history::format_amount(account.monthly_budget)
                ))
                .color(if over {
                    palette.warning
                } else {
                    palette.text_secondary
                })
                .size(11.0),
            );
            if let Some(rate) = snapshot.consumption_rates.get(&account.id) {
                let now = Local::now();
                let first = NaiveDate::from_ymd_opt(now.year(), now.month(), 1)
                    .unwrap_or_else(|| now.date_naive());
                let next = if now.month() == 12 {
                    NaiveDate::from_ymd_opt(now.year() + 1, 1, 1)
                } else {
                    NaiveDate::from_ymd_opt(now.year(), now.month() + 1, 1)
                }
                .unwrap_or(first);
                let days = (next - first).num_days() - i64::from(now.day()) + 1;
                let projected = spent + rate.hourly_rate * 24.0 * days as f64;
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        view.text("forecast_label"),
                        dsmon_core::history::format_amount(projected)
                    ))
                    .color(if projected > account.monthly_budget {
                        palette.warning
                    } else {
                        palette.text_secondary
                    })
                    .size(11.0),
                );
            }
        }

        ui.label(
            RichText::new(match &snapshot.last_check {
                Some(checked) => format!(
                    "{} {}",
                    view.text("last_check"),
                    dsmon_core::time::format_local(*checked)
                ),
                None => view.text("not_checked").to_owned(),
            })
            .color(palette.text_secondary)
            .size(11.5),
        );

        let failure =
            snapshot
                .balance_errors
                .get(&account.id)
                .or(if snapshot.balances.is_empty() {
                    snapshot.last_error.as_ref()
                } else {
                    None
                });
        if let Some(error) = failure {
            ui.label(RichText::new(error).color(palette.destructive).size(11.5));
        }
    });
}

/// Whether the provider could be reached on the last poll.
fn connection_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    snapshot: &Snapshot,
    accounts: &[&str],
    min_height: f32,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        if min_height > 0.0 {
            ui.set_min_height(min_height);
        }
        let error = accounts
            .iter()
            .find_map(|account| snapshot.balance_errors.get(*account));

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("connection_status"))
                    .size(14.5)
                    .color(palette.text_primary)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(view.text(if error.is_some() {
                        "connection_failed"
                    } else {
                        "connection_ok"
                    }))
                    .size(12.0)
                    .color(palette.text_primary),
                );
                status_dot(
                    ui,
                    if error.is_some() {
                        palette.destructive
                    } else {
                        palette.positive
                    },
                );
            });
        });

        match error {
            Some(error) => {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(RichText::new(error).color(palette.destructive).size(11.5))
                        .truncate(),
                )
                .on_hover_text(error);
            }
            None => {
                if let Some(checked) = snapshot.last_check {
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!(
                            "{} {}",
                            view.text("last_check"),
                            dsmon_core::time::format_local(checked)
                        ))
                        .color(palette.text_secondary)
                        .size(11.5),
                    );
                }
            }
        }
    });
}

fn health_card(ui: &mut egui::Ui, view: &View<'_>, snapshot: &Snapshot, min_height: f32) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        if min_height > 0.0 {
            ui.set_min_height(min_height);
        }
        let status = if snapshot.service_status.is_empty() {
            "unknown"
        } else {
            snapshot.service_status.as_str()
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("service_status"))
                    .size(14.5)
                    .color(palette.text_primary)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(crate::i18n::status_text(view.lang, status))
                        .size(12.0)
                        .color(palette.text_primary),
                );
                status_dot(ui, status_color(palette, status));
            });
        });

        if let Some(checked) = snapshot.last_check {
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    view.text("last_check"),
                    dsmon_core::time::format_local(checked)
                ))
                .color(palette.text_secondary)
                .size(11.5),
            );
        }
    });
}
