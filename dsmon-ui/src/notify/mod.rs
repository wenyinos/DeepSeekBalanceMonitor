//! System notifications.
//!
//! The four occasions the previous build raised one, with the policy that stood
//! behind each: a low balance per the alert mode, a service status that moved,
//! a start with nothing configured, and a database that had to be recreated.
//!
//! What is said and when is decided here, in a form that can be tested; how it
//! is delivered belongs to the platform modules.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
pub(crate) mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "windows")]
use windows as platform;

use chrono::{DateTime, Local, Timelike};

use dsmon_core::catalog;
use dsmon_core::config::AppConfig;
use dsmon_core::history::format_amount;
use dsmon_core::model::{preferred_balance, Balance, ConsumptionRate, WindowRate};
use dsmon_core::monitor::Snapshot;
use dsmon_core::platforms::format_reset_seconds;
use dsmon_core::storage;

use crate::i18n::{status_text, tr};

/// One notification, ready to hand to the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub body: String,
}

/// Hands a message to the desktop without holding up the interface: a
/// notification service that stops answering must not freeze the window. One
/// persistent worker drains a bounded queue; Windows balloons are serialised,
/// so a burst cannot cover the previous balloon.
pub fn send(message: Message) {
    static QUEUE: std::sync::OnceLock<std::sync::mpsc::SyncSender<Message>> =
        std::sync::OnceLock::new();
    let sender = QUEUE.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Message>(16);
        let _ = std::thread::Builder::new()
            .name("dsmon-notify".to_owned())
            .spawn(move || {
                while let Ok(message) = receiver.recv() {
                    if let Err(error) = platform::send(&message) {
                        let _ = storage::log_line(&format!("Notification failed: {error}"));
                    }
                }
            });
        sender
    });
    let _ = sender.send(message);
}

/// What the last reading left behind, so the next one can tell what changed.
#[derive(Debug, Default, Clone)]
pub struct Watch {
    /// The accounts whose low balance has been reported and has stayed low.
    low_balance_reported: std::collections::BTreeSet<String>,
    /// The service status of the previous reading.
    service_status: Option<String>,
    /// The reading the last judgement was passed on, so redrawing the window
    /// does not repeat a notification.
    judged: Option<DateTime<Local>>,
    /// The day each account's brisk spending was reported, so a day is only
    /// said once per account.
    brisk_reported_on: std::collections::BTreeMap<String, chrono::NaiveDate>,
    /// Whether the off-peak discount was in force at the last judgement, so a
    /// phase change is noticed once and only once.
    off_peak: Option<bool>,
    /// The plan windows already reported as running out before their reset, so
    /// each is said once while it stays that way.
    quota_reported: std::collections::BTreeSet<String>,
    /// The version whose release has been announced, so one release is one
    /// notification however long the program runs.
    update_reported: Option<String>,
    /// `account month` pairs whose monthly budget has already been reported.
    budget_reported: std::collections::BTreeSet<String>,
    /// Accounts whose repeated failures have already been reported.
    account_failures_reported: std::collections::BTreeSet<String>,
    /// Package accounts whose window is below its line.
    package_low_reported: std::collections::BTreeSet<String>,
}

impl Watch {
    /// What this snapshot calls for, or nothing when nothing has moved.
    pub fn judge(&mut self, snapshot: &Snapshot, config: &AppConfig, lang: &str) -> Vec<Message> {
        let mut messages = Vec::new();

        // Quiet hours leave the judgement's memory alone: a balance that is
        // still low when the window ends should speak then, not vanish.
        if quiet_now(config) {
            return messages;
        }

        // One judgement per reading. This runs on every frame otherwise.
        let Some(checked) = snapshot.last_check else {
            return messages;
        };
        if self.judged == Some(checked) {
            return messages;
        }
        self.judged = Some(checked);

        if snapshot.demo {
            return messages;
        }

        if let Some(status) = self.service_status_message(snapshot, config, lang) {
            messages.push(status);
        }
        if let Some(balance) = self.low_balance_message(snapshot, config, lang) {
            messages.extend(balance);
        }
        if let Some(budget) = self.budget_message(snapshot, config, lang) {
            messages.push(budget);
        }
        if let Some(failure) = self.failure_message(snapshot, config, lang) {
            messages.push(failure);
        }
        if let Some(package) = self.package_low_message(snapshot, config, lang) {
            messages.extend(package);
        }
        if let Some(brisk) = self.brisk_message(snapshot, config, lang) {
            messages.extend(brisk);
        }
        if let Some(peak) = self.peak_message(config, lang) {
            messages.push(peak);
        }
        messages.extend(self.quota_messages(snapshot, config, lang));
        if let Some(update) = self.update_message(snapshot, config, lang) {
            messages.push(update);
        }

        messages
    }

    /// A status page that moved from one known state to another, when alerts
    /// for it are on. "unknown" is not a move: it only means the page could not
    /// be read this time.
    fn service_status_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Option<Message> {
        let status = snapshot.service_status.as_str();
        if status.is_empty() || status == "unknown" {
            // A page that could not be read this time says nothing about a
            // move: keep the last known status instead of overwriting it.
            return None;
        }
        let previous = self.service_status.replace(status.to_owned())?;

        if !config.api_alert_enabled
            || previous.is_empty()
            || previous == "unknown"
            || status == previous
        {
            return None;
        }

        Some(if is_degraded(status) {
            Message {
                title: tr(lang, "api_degraded_title").to_owned(),
                body: format!(
                    "{}{}",
                    tr(lang, "api_degraded_msg"),
                    status_text(lang, status)
                ),
            }
        } else {
            Message {
                title: tr(lang, "api_recovered_title").to_owned(),
                body: tr(lang, "api_recovered_msg").to_owned(),
            }
        })
    }

    /// DeepSeek's off-peak discount starting or ending, said once each way.
    ///
    /// The previous build tied this to its "preferred platform" being DeepSeek;
    /// there is no preferred platform here, so it speaks whenever the discount
    /// changes phase — which is a fact about the vendor's clock, not about any
    /// account.
    fn peak_message(&mut self, config: &AppConfig, lang: &str) -> Option<Message> {
        if !config.peak_alert_enabled {
            return None;
        }

        let off_peak = dsmon_core::time::is_off_peak();
        let previous = self.off_peak.replace(off_peak)?;
        if previous == off_peak {
            return None;
        }

        Some(if off_peak {
            Message {
                title: tr(lang, "off_peak_title").to_owned(),
                body: tr(lang, "off_peak_body").to_owned(),
            }
        } else {
            Message {
                title: tr(lang, "peak_title").to_owned(),
                body: tr(lang, "peak_body").to_owned(),
            }
        })
    }

    /// A newer release than the one running, said once.
    ///
    /// A program installed from a package has no update channel of its own, so
    /// this is the only word it gets about a version that has moved on — which
    /// is worth one notification per release, and no more.
    fn update_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Option<Message> {
        if !config.update_check_enabled {
            return None;
        }
        let latest = snapshot.newer_version.as_ref()?;
        if self.update_reported.as_ref() == Some(latest) {
            return None;
        }
        self.update_reported = Some(latest.clone());

        Some(Message {
            title: tr(lang, "update_available_title").to_owned(),
            body: format!("v{} → v{latest}", dsmon_core::VERSION),
        })
    }

    /// Every plan window being spent faster than its clock runs, said once.
    ///
    /// The memory is the set of windows currently warned about: one that stops
    /// running out — a quieter day, a plan upgrade — is forgotten, so a later
    /// cycle speaks again. Once per window rather than once per reading is the
    /// point: a warning that repeats every poll is one nobody reads.
    fn quota_messages(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Vec<Message> {
        let mut warned = std::collections::BTreeSet::new();
        let mut messages = Vec::new();

        if config.quota_alert_enabled {
            for (account, windows) in &snapshot.window_rates {
                for (window, rate) in windows {
                    if !rate.runs_out_first() {
                        continue;
                    }
                    let key = format!("{account} {window}");
                    if !self.quota_reported.contains(&key) {
                        messages.extend(Self::quota_message(config, account, window, rate, lang));
                    }
                    warned.insert(key);
                }
            }
        }

        self.quota_reported = warned;
        messages
    }

    /// A day whose spending passed a line, said once for that day.
    ///
    /// The memory is the date, so a new day speaks on its own; a day that
    /// never crosses a line clears it, in case the line was lowered since.
    /// The balance figure speaks first; a package plan's day is judged too.
    fn brisk_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Vec<Message> {
        let today = Local::now().date_naive();
        let mut messages = Vec::new();

        if snapshot.spending_is_brisk(config) {
            for (account, (currency, spent)) in &snapshot.today_spend {
                if dsmon_core::accounts::platform(config, account) != Some(storage::KEY_DEEPSEEK)
                    || *spent < config.brisk_threshold_yuan
                    || self.brisk_reported_on.get(account) == Some(&today)
                {
                    continue;
                }
                self.brisk_reported_on.insert(account.clone(), today);
                messages.push(Message {
                    title: tr(lang, "brisk_title").to_owned(),
                    body: format!(
                        "{} · {} {} {}, {} {} {}",
                        dsmon_core::accounts::label(config, account),
                        tr(lang, "brisk_body"),
                        format_amount(*spent),
                        currency,
                        tr(lang, "threshold"),
                        format_amount(config.brisk_threshold_yuan),
                        currency,
                    ),
                });
            }
        }

        if snapshot.package_spending_is_brisk(config) {
            for (account, (window, spent)) in &snapshot.package_day_spend {
                if *spent < config.brisk_package_percent
                    || self.brisk_reported_on.get(account) == Some(&today)
                {
                    continue;
                }
                let Some(platform) = dsmon_core::accounts::platform(config, account) else {
                    continue;
                };
                let Some(meta) = catalog::find(platform) else {
                    continue;
                };
                self.brisk_reported_on.insert(account.clone(), today);
                messages.push(Message {
                    title: tr(lang, "brisk_title").to_owned(),
                    body: format!(
                        "{} · {} {}% · {} {}, {} {}%",
                        dsmon_core::accounts::label(config, account),
                        tr(lang, "brisk_body"),
                        format_amount(*spent),
                        meta.display_name,
                        tr(lang, catalog::window_label_key(window)),
                        tr(lang, "threshold"),
                        format_amount(config.brisk_package_percent),
                    ),
                });
            }
        }

        // A day that no longer crosses a line forgets its record, in case the
        // line was lowered since.
        self.brisk_reported_on.retain(|account, _| {
            snapshot
                .today_spend
                .get(account)
                .is_some_and(|(_, spent)| *spent >= config.brisk_threshold_yuan)
                || snapshot
                    .package_day_spend
                    .get(account)
                    .is_some_and(|(_, spent)| *spent >= config.brisk_package_percent)
        });
        messages
    }

    /// One plan's window, said to be running out before it resets.
    fn quota_message(
        config: &AppConfig,
        account: &str,
        window: &str,
        rate: &WindowRate,
        lang: &str,
    ) -> Option<Message> {
        let platform = dsmon_core::accounts::platform(config, account)?;
        let meta = catalog::find(platform)?;
        let hours = rate.hours_left?;

        Some(Message {
            title: tr(lang, "quota_alert_title").to_owned(),
            body: format!(
                "{} · {} {} · {} {} · {} {}",
                dsmon_core::accounts::label(config, account),
                meta.display_name,
                tr(lang, catalog::window_label_key(window)),
                tr(lang, "estimated_remaining"),
                crate::views::status::format_busy_hours(hours),
                tr(lang, "resets_in"),
                format_reset_seconds(rate.reset_in_sec),
            ),
        })
    }

    /// A balance under the alert line, as often as the alert mode asks for.
    ///
    /// Each account is judged on its own: two keys of the same provider are
    /// two balances, and one being low says nothing about the other.
    fn low_balance_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Vec<Message> {
        let low: Vec<(String, String, f64, f64)> = dsmon_core::accounts::all(config)
            .filter(|account| account.alert_enabled)
            .filter_map(|account| {
                if !catalog::find(&account.platform)
                    .is_some_and(|meta| meta.mode == catalog::Mode::Payg)
                {
                    return None;
                }
                let line = if account.alert_threshold > 0.0 {
                    account.alert_threshold
                } else if account.platform == storage::KEY_DEEPSEEK {
                    config.threshold_yuan
                } else {
                    0.0
                };
                if line <= 0.0 {
                    return None;
                }
                let (currency, balance) = snapshot
                    .balances
                    .get(&account.id)
                    .and_then(preferred_balance)?;
                (balance.total_balance < line).then(|| {
                    (
                        account.id.clone(),
                        currency.clone(),
                        balance.total_balance,
                        line,
                    )
                })
            })
            .collect();

        if low.is_empty() {
            self.low_balance_reported.clear();
            return Vec::new();
        }
        self.low_balance_reported
            .retain(|account| low.iter().any(|(id, _, _, _)| id == account));

        if config.alert_mode == "never" {
            return Vec::new();
        }

        let mut messages = Vec::new();
        for (account, currency, total, line) in &low {
            if config.alert_mode != "always" && self.low_balance_reported.contains(account) {
                continue;
            }
            self.low_balance_reported.insert(account.clone());
            messages.push(Message {
                title: tr(lang, "low_balance_title").to_owned(),
                body: format!(
                    "{} · {} {} {}, {} {} {}",
                    dsmon_core::accounts::label(config, account),
                    tr(lang, "low_balance_body"),
                    format_amount(*total),
                    currency,
                    tr(lang, "threshold"),
                    format_amount(*line),
                    currency,
                ),
            });
        }
        messages
    }

    /// A package window below its account's line, once while it stays there.
    fn package_low_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Vec<Message> {
        let mut reported = std::collections::BTreeSet::new();
        let mut messages = Vec::new();

        for account in dsmon_core::accounts::all(config) {
            if !account.alert_enabled {
                continue;
            }
            if !catalog::find(&account.platform)
                .is_some_and(|meta| meta.mode == catalog::Mode::Package)
            {
                continue;
            }
            let line = if account.alert_threshold > 0.0 {
                account.alert_threshold
            } else {
                config.threshold_package_percent
            };
            if line <= 0.0 {
                continue;
            }
            let Some(dsmon_core::monitor::Subscription::Loaded(quota)) =
                snapshot.packages.get(&account.id)
            else {
                continue;
            };
            let Some(window) = dsmon_core::model::main_window(quota) else {
                continue;
            };
            let Some(entry) = quota.get(window) else {
                continue;
            };
            if entry.percent_remaining >= line {
                continue;
            }
            reported.insert(account.id.clone());
            if !self.package_low_reported.contains(&account.id) {
                messages.push(Message {
                    title: tr(lang, "package_low_title").to_owned(),
                    body: format!(
                        "{} · {} {} {:.0}%, {} {:.0}%",
                        dsmon_core::accounts::label(config, &account.id),
                        tr(lang, catalog::window_label_key(window)),
                        tr(lang, "package_low_body"),
                        entry.percent_remaining,
                        tr(lang, "threshold"),
                        line,
                    ),
                });
            }
        }

        self.package_low_reported = reported;
        messages
    }

    /// An account that has failed repeatedly, said once per episode.
    fn failure_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Option<Message> {
        self.account_failures_reported
            .retain(|id| snapshot.account_failures.get(id).copied().unwrap_or(0) > 0);

        for account in dsmon_core::accounts::all(config) {
            let failures = snapshot
                .account_failures
                .get(&account.id)
                .copied()
                .unwrap_or(0);
            if failures < 3 || self.account_failures_reported.contains(&account.id) {
                continue;
            }
            let reason = snapshot
                .balance_errors
                .get(&account.id)
                .cloned()
                .or_else(|| match snapshot.packages.get(&account.id) {
                    Some(dsmon_core::monitor::Subscription::Failed(error)) => Some(error.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "the provider did not answer".to_owned());
            self.account_failures_reported.insert(account.id.clone());
            return Some(Message {
                title: tr(lang, "account_failure_title").to_owned(),
                body: format!(
                    "{} · {} ({}×) · {reason}",
                    dsmon_core::accounts::label(config, &account.id),
                    tr(lang, "account_failure_body"),
                    failures
                ),
            });
        }
        None
    }

    /// A month whose spending has reached its budget, once per account.
    fn budget_message(
        &mut self,
        snapshot: &Snapshot,
        config: &AppConfig,
        lang: &str,
    ) -> Option<Message> {
        let month = Local::now().format("%Y-%m").to_string();
        self.budget_reported.retain(|key| key.ends_with(&month));

        for account in dsmon_core::accounts::all(config) {
            if !account.alert_enabled || account.monthly_budget <= 0.0 {
                continue;
            }
            if !catalog::find(&account.platform)
                .is_some_and(|meta| meta.mode == catalog::Mode::Payg)
            {
                continue;
            }
            let spent = snapshot
                .monthly_spend
                .get(&account.id)
                .copied()
                .unwrap_or(0.0);
            if spent < account.monthly_budget {
                continue;
            }
            let key = format!("{} {month}", account.id);
            if self.budget_reported.contains(&key) {
                continue;
            }
            let Some((currency, _)) = snapshot
                .balances
                .get(&account.id)
                .and_then(preferred_balance)
            else {
                continue;
            };
            self.budget_reported.insert(key);
            return Some(Message {
                title: tr(lang, "budget_title").to_owned(),
                body: format!(
                    "{} {} {} {}, {} {} {}",
                    dsmon_core::accounts::label(config, &account.id),
                    tr(lang, "budget_body"),
                    format_amount(spent),
                    currency,
                    tr(lang, "budget_label"),
                    format_amount(account.monthly_budget),
                    currency,
                ),
            });
        }
        None
    }
}

/// Whether the configured quiet window contains the current hour.
fn quiet_now(config: &AppConfig) -> bool {
    if !config.quiet_hours_enabled {
        return false;
    }
    let hour = Local::now().hour() as u8;
    let start = config.quiet_hours_start.min(23);
    let end = config.quiet_hours_end.min(23);
    if start == end {
        false
    } else if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

/// The summary the previous build raised when the tray icon was clicked: what
/// the balance is, how fast it is going, how the service is and how old the
/// reading is.
pub fn balance_message(snapshot: &Snapshot, config: &AppConfig, lang: &str) -> Message {
    let separator = if lang == "en" { ": " } else { "：" };
    let mut lines = Vec::new();

    for account in dsmon_core::accounts::all(config) {
        let Some((currency, balance)) = snapshot
            .balances
            .get(&account.id)
            .and_then(preferred_balance)
        else {
            continue;
        };
        lines.push(format!(
            "💰 {} · {}",
            dsmon_core::accounts::label(config, &account.id),
            balance_line(lang, currency, balance)
        ));
        if let Some(rate) = snapshot.consumption_rates.get(&account.id) {
            lines.push(format!("📊 {}", rate_line(lang, rate)));
        }
    }

    let status = if snapshot.service_status.is_empty() {
        "unknown"
    } else {
        snapshot.service_status.as_str()
    };
    // The previous build ran the state straight into the label here while the
    // line below it kept its separator; one of the two had to give.
    lines.push(format!(
        "📡 {}{separator}{}",
        tr(lang, "service_status"),
        status_label(lang, status)
    ));

    if let Some(error) = &snapshot.last_error {
        lines.push(format!("🕐 {}{separator}{error}", tr(lang, "query_error")));
    } else if let Some(checked) = snapshot.last_check {
        lines.push(format!(
            "🕐 {}{separator}{}",
            tr(lang, "last_check"),
            relative_time(lang, checked, Local::now())
        ));
    } else {
        lines.push(format!("🕐 {}", tr(lang, "not_checked")));
    }

    Message {
        title: tr(lang, "bal_title").to_owned(),
        body: lines.join("\n"),
    }
}

/// The balance as one line, with what it is made of.
fn balance_line(lang: &str, currency: &str, balance: &Balance) -> String {
    if lang == "en" {
        format!(
            "{} {} (Topped {}, Granted {})",
            format_amount(balance.total_balance),
            currency,
            format_amount(balance.topped_up_balance),
            format_amount(balance.granted_balance)
        )
    } else {
        format!(
            "{} {}（充值 {}，赠送 {}）",
            format_amount(balance.total_balance),
            currency,
            format_amount(balance.topped_up_balance),
            format_amount(balance.granted_balance)
        )
    }
}

/// How fast the balance is going and how long it lasts at that rate.
fn rate_line(lang: &str, rate: &ConsumptionRate) -> String {
    let days = (rate.busy_hours_left / 24.0).floor() as i64;
    let hours = (rate.busy_hours_left % 24.0).floor() as i64;

    if lang == "en" {
        format!(
            "Busy: {:.2}/hr | Est. {}d {}h remaining",
            rate.hourly_rate, days, hours
        )
    } else {
        format!(
            "忙时消耗 {:.2}/小时 | 预计可用 {} 天 {} 小时",
            rate.hourly_rate, days, hours
        )
    }
}

/// The service state as a lamp and its words.
fn status_label(lang: &str, status: &str) -> String {
    let lamp = match status {
        "none" => "🟢",
        "minor" | "maintenance" => "🟡",
        "major" => "🟠",
        "critical" => "🔴",
        _ => "⚪",
    };
    format!("{lamp} {}", status_text(lang, status))
}

/// How long ago a reading was taken, in words rather than a timestamp.
fn relative_time(lang: &str, value: DateTime<Local>, now: DateTime<Local>) -> String {
    let seconds = (now - value).num_seconds().max(0);
    let chinese = lang != "en";

    if seconds < 60 {
        return if chinese { "刚刚" } else { "just now" }.to_owned();
    }

    let (count, unit, english_unit) = if seconds < 3600 {
        (seconds / 60, "分钟", "minutes")
    } else if seconds < 86400 {
        (seconds / 3600, "小时", "hours")
    } else {
        (seconds / 86400, "天", "days")
    };

    if chinese {
        format!("{count} {unit}前")
    } else {
        format!("{count} {english_unit} ago")
    }
}

/// A start with nothing configured at all: there is nothing to monitor yet.
pub fn missing_key_message(lang: &str) -> Message {
    Message {
        title: tr(lang, "api_key_missing_title").to_owned(),
        body: tr(lang, "api_key_missing_body").to_owned(),
    }
}

/// A start after the database had to be built again, which may have taken the
/// stored keys and history with it.
pub fn recreated_database_message(lang: &str) -> Message {
    Message {
        title: tr(lang, "database_recreated_title").to_owned(),
        body: tr(lang, "database_recreated_body").to_owned(),
    }
}

/// Whether a service status means trouble.
fn is_degraded(status: &str) -> bool {
    matches!(status, "maintenance" | "minor" | "major" | "critical")
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsmon_core::model::{Balance, Balances};

    fn reading(total: f64, status: &str) -> Snapshot {
        let mut balances = Balances::default();
        balances.insert(
            "CNY".to_owned(),
            Balance {
                total_balance: total,
                topped_up_balance: total,
                granted_balance: 0.0,
            },
        );

        let mut snapshot = Snapshot::default();
        snapshot
            .balances
            .insert(storage::KEY_DEEPSEEK.to_owned(), balances);
        snapshot.service_status = status.to_owned();
        snapshot.last_check = Some(Local::now());
        snapshot
    }

    fn config() -> AppConfig {
        let mut config = AppConfig::default();
        config.accounts.push(dsmon_core::config::AccountConfig {
            id: storage::KEY_DEEPSEEK.to_owned(),
            platform: storage::KEY_DEEPSEEK.to_owned(),
            name: "DeepSeek".to_owned(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        config.accounts.push(dsmon_core::config::AccountConfig {
            id: "opencode_go".to_owned(),
            platform: "opencode_go".to_owned(),
            name: "OpenCode Go".to_owned(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        config
    }

    /// A healthy balance with one plan's weekly window at the given pace — the
    /// only thing worth a notification in these tests.
    fn plan_window(hours_left: Option<f64>, reset_in_sec: i64) -> Snapshot {
        let mut snapshot = reading(100.0, "none");
        snapshot.window_rates.insert(
            "opencode_go".to_owned(),
            [(
                "weekly".to_owned(),
                WindowRate {
                    percent_per_hour: 1.0,
                    hours_left,
                    reset_in_sec,
                },
            )]
            .into_iter()
            .collect(),
        );
        snapshot
    }

    /// The same snapshot at a later reading, so the judgement is not skipped as
    /// one it has already passed.
    fn minutes_later(mut snapshot: Snapshot, minutes: i64) -> Snapshot {
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(minutes));
        snapshot
    }

    #[test]
    fn a_window_spent_before_its_reset_is_said_once() {
        let mut watch = Watch::default();
        let snapshot = plan_window(Some(5.0), 12 * 3600);

        let messages = watch.judge(&snapshot, &config(), "en");
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].title.contains("Quota"), "{}", messages[0].title);
        assert!(
            messages[0].body.contains("OpenCode Go") && messages[0].body.contains("12h"),
            "{}",
            messages[0].body
        );

        assert!(
            watch
                .judge(&minutes_later(snapshot, 10), &config(), "en")
                .is_empty(),
            "the same window is not reported again while it stays on course"
        );
    }

    #[test]
    fn a_window_that_stops_running_out_can_be_reported_again() {
        let mut watch = Watch::default();
        assert_eq!(
            watch
                .judge(&plan_window(Some(5.0), 12 * 3600), &config(), "en")
                .len(),
            1
        );

        // A quieter day puts the window back on course: nothing to say, and
        // the memory of the warning goes with it.
        assert!(watch
            .judge(
                &minutes_later(plan_window(Some(48.0), 12 * 3600), 10),
                &config(),
                "en"
            )
            .is_empty());

        // The next stretch of heavy use is news again.
        assert_eq!(
            watch
                .judge(
                    &minutes_later(plan_window(Some(5.0), 12 * 3600), 20),
                    &config(),
                    "en"
                )
                .len(),
            1
        );
    }

    #[test]
    fn the_quota_alert_can_be_turned_off() {
        let mut quiet = config();
        quiet.quota_alert_enabled = false;
        let mut watch = Watch::default();

        assert!(watch
            .judge(&plan_window(Some(5.0), 12 * 3600), &quiet, "en")
            .is_empty());
    }

    #[test]
    fn a_newer_release_is_announced_once_per_version() {
        let mut watch = Watch::default();
        let mut snapshot = reading(100.0, "none");
        snapshot.newer_version = Some("2.1.4".to_owned());

        let messages = watch.judge(&snapshot, &config(), "en");
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].title.contains("newer version"),
            "{}",
            messages[0].title
        );
        assert!(messages[0].body.contains("2.1.4"), "{}", messages[0].body);

        let mut later = snapshot.clone();
        later.last_check = Some(Local::now() + chrono::Duration::minutes(10));
        assert!(
            watch.judge(&later, &config(), "en").is_empty(),
            "the same release is announced once"
        );

        // A release after that one is news again.
        let mut next = snapshot;
        next.newer_version = Some("2.2.0".to_owned());
        assert_eq!(
            watch.judge(&minutes_later(next, 20), &config(), "en").len(),
            1
        );
    }

    #[test]
    fn the_update_check_can_be_turned_off() {
        let mut quiet = config();
        quiet.update_check_enabled = false;
        let mut watch = Watch::default();
        let mut snapshot = reading(100.0, "none");
        snapshot.newer_version = Some("2.1.4".to_owned());

        assert!(watch.judge(&snapshot, &quiet, "en").is_empty());
    }

    #[test]
    fn a_window_with_no_pace_has_nothing_to_report() {
        let mut watch = Watch::default();
        // Nothing is being consumed from it, so there is no figure to compare
        // against the clock and nothing to warn about.
        assert!(watch
            .judge(
                &minutes_later(plan_window(None, 12 * 3600), 1),
                &config(),
                "en"
            )
            .is_empty());
    }

    #[test]
    fn a_reading_is_judged_once() {
        let mut watch = Watch::default();
        let snapshot = reading(0.5, "none");

        let first = watch.judge(&snapshot, &config(), "en");
        assert_eq!(first.len(), 1, "a low balance is reported once");
        assert!(first[0].title.contains("Low Balance"), "{}", first[0].title);

        assert!(
            watch.judge(&snapshot, &config(), "en").is_empty(),
            "the same reading is not judged twice"
        );
    }

    #[test]
    fn the_alert_mode_decides_how_often_a_low_balance_is_reported() {
        let mut always = config();
        always.alert_mode = "always".to_owned();
        let mut watch = Watch::default();
        let mut snapshot = reading(0.5, "none");

        assert_eq!(watch.judge(&snapshot, &always, "en").len(), 1);
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(1));
        assert_eq!(
            watch.judge(&snapshot, &always, "en").len(),
            1,
            "always reports every reading"
        );

        let mut never = config();
        never.alert_mode = "never".to_owned();
        let mut watch = Watch::default();
        assert!(watch.judge(&snapshot, &never, "en").is_empty());
    }

    #[test]
    fn a_balance_that_recovers_and_drops_again_is_reported_again() {
        let mut watch = Watch::default();
        let mut snapshot = reading(0.5, "none");
        assert_eq!(watch.judge(&snapshot, &config(), "en").len(), 1);

        snapshot = reading(5.0, "none");
        assert!(watch.judge(&snapshot, &config(), "en").is_empty());

        snapshot = reading(0.4, "none");
        assert_eq!(
            watch.judge(&snapshot, &config(), "en").len(),
            1,
            "the once-only rule resets when the balance recovers"
        );
    }

    #[test]
    fn a_service_status_that_moves_is_reported_both_ways() {
        let mut watch = Watch::default();
        let mut snapshot = reading(5.0, "none");
        assert!(
            watch.judge(&snapshot, &config(), "en").is_empty(),
            "the first reading only establishes what to compare against"
        );

        snapshot.service_status = "major".to_owned();
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(1));
        let degraded = watch.judge(&snapshot, &config(), "en");
        assert_eq!(degraded.len(), 1);
        assert!(
            degraded[0].title.contains("Degraded"),
            "{}",
            degraded[0].title
        );

        snapshot.service_status = "none".to_owned();
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(2));
        let recovered = watch.judge(&snapshot, &config(), "en");
        assert_eq!(recovered.len(), 1);
        assert!(
            recovered[0].title.contains("Recovered"),
            "{}",
            recovered[0].title
        );
    }

    /// A status page that could not be read is not a change of state, in either
    /// direction — the same rule the previous build applied.
    #[test]
    fn an_unreadable_status_page_is_not_a_change() {
        let mut watch = Watch::default();
        let mut snapshot = reading(5.0, "unknown");
        watch.judge(&snapshot, &config(), "en");

        snapshot.service_status = "major".to_owned();
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(1));
        assert!(watch.judge(&snapshot, &config(), "en").is_empty());

        snapshot.service_status = "unknown".to_owned();
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(2));
        assert!(watch.judge(&snapshot, &config(), "en").is_empty());
    }

    #[test]
    fn status_alerts_can_be_switched_off() {
        let mut config = config();
        config.api_alert_enabled = false;

        let mut watch = Watch::default();
        let mut snapshot = reading(5.0, "none");
        watch.judge(&snapshot, &config, "en");

        snapshot.service_status = "major".to_owned();
        snapshot.last_check = Some(Local::now() + chrono::Duration::minutes(1));
        assert!(watch.judge(&snapshot, &config, "en").is_empty());
    }

    #[test]
    fn demo_readings_never_notify() {
        let mut watch = Watch::default();
        let mut snapshot = reading(0.1, "critical");
        snapshot.demo = true;
        assert!(watch.judge(&snapshot, &config(), "en").is_empty());
    }

    #[test]
    fn the_tray_summary_carries_the_reading_the_rate_and_the_time() {
        let mut snapshot = reading(12.5, "none");
        snapshot
            .balances
            .get_mut(storage::KEY_DEEPSEEK)
            .unwrap()
            .insert(
                "CNY".to_owned(),
                Balance {
                    total_balance: 12.5,
                    topped_up_balance: 10.0,
                    granted_balance: 2.5,
                },
            );
        snapshot.consumption_rates.insert(
            storage::KEY_DEEPSEEK.to_owned(),
            ConsumptionRate {
                hourly_rate: 0.25,
                busy_hours_left: 30.0,
                currency: "CNY".to_owned(),
            },
        );
        snapshot.last_check = Some(Local::now() - chrono::Duration::minutes(3));

        let message = balance_message(&snapshot, &config(), "zh");
        assert_eq!(message.title, "DeepSeek 余额：");
        assert!(
            message
                .body
                .contains("💰 DeepSeek · 12.50 CNY（充值 10.00，赠送 2.50）"),
            "{}",
            message.body
        );
        assert!(
            message
                .body
                .contains("📊 忙时消耗 0.25/小时 | 预计可用 1 天 6 小时"),
            "{}",
            message.body
        );
        assert!(
            message.body.contains("📡 服务状态：🟢 服务正常"),
            "{}",
            message.body
        );
        assert!(
            message.body.contains("🕐 上次查询：3 分钟前"),
            "{}",
            message.body
        );
    }

    #[test]
    fn a_failed_reading_takes_the_place_of_the_timestamp() {
        let mut snapshot = reading(0.0, "unknown");
        snapshot.last_error = Some("boom".to_owned());

        let message = balance_message(&snapshot, &config(), "en");
        assert!(
            message.body.contains("🕐 Query error: boom"),
            "{}",
            message.body
        );
    }

    #[test]
    fn how_long_ago_a_reading_was_is_said_in_words() {
        let now = Local::now();
        let ago = |seconds: i64| relative_time("zh", now - chrono::Duration::seconds(seconds), now);

        assert_eq!(ago(30), "刚刚");
        assert_eq!(ago(90), "1 分钟前");
        assert_eq!(ago(2 * 3600), "2 小时前");
        assert_eq!(ago(3 * 86400), "3 天前");
        assert_eq!(
            relative_time("en", now - chrono::Duration::seconds(90), now),
            "1 minutes ago"
        );
    }

    #[test]
    fn the_two_start_up_notices_carry_their_own_words() {
        for lang in ["zh", "en"] {
            let missing = missing_key_message(lang);
            let recreated = recreated_database_message(lang);

            assert!(!missing.title.is_empty() && !missing.body.is_empty());
            assert!(!recreated.title.is_empty() && !recreated.body.is_empty());
            assert_ne!(missing.title, recreated.title, "the two are distinct");
        }
    }

    #[test]
    fn a_brisk_day_is_reported_once() {
        let mut config = config();
        config.brisk_threshold_yuan = 5.0;
        let mut snapshot = Snapshot::default();
        snapshot
            .today_spend
            .insert("deepseek".to_owned(), ("CNY".to_owned(), 9.0));

        let mut watch = Watch::default();
        assert!(
            watch.brisk_message(&snapshot, &config, "en").is_some(),
            "the first judgement of the day speaks"
        );
        assert!(
            watch.brisk_message(&snapshot, &config, "en").is_none(),
            "and the same day does not speak twice"
        );

        // A day that never crossed the line clears the memory, so a line
        // lowered afterwards can still speak.
        let mut quiet = Snapshot::default();
        quiet
            .today_spend
            .insert("deepseek".to_owned(), ("CNY".to_owned(), 1.0));
        assert!(watch.brisk_message(&quiet, &config, "en").is_none());
        assert!(
            watch.brisk_message(&snapshot, &config, "en").is_some(),
            "and then it can speak again"
        );
    }
}
