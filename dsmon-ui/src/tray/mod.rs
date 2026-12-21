//! Tray integration, one implementation per platform.
//!
//! Linux speaks StatusNotifierItem over D-Bus (ksni), Windows uses the Win32
//! notification area (tray-icon). The menu, the commands and the rules for what
//! the icon shows are written here so both platforms behave alike.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "windows")]
use windows as platform;

use std::sync::{Arc, Mutex};

use dsmon_core::catalog::Mode;
use dsmon_core::config::AppConfig;
use dsmon_core::history::format_amount;
use dsmon_core::icon::{self, IconTheme, State};
use dsmon_core::model::{main_window, preferred_balance};
use dsmon_core::monitor::{Snapshot, Subscription};

use crate::i18n::tr;

/// What the tray asks the running application to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Show the reading as a notification, which is what a click on the icon
    /// has always meant.
    ShowBalance,
    /// Bring the main window to the front.
    OpenWindow,
    /// Poll again straight away.
    Refresh,
    /// Bring up the main window on the settings page.
    OpenSettings,
    /// Bring the desktop widget up, or take it down again.
    ToggleWidget,
    Quit,
}

/// The wording of the widget entry.
///
/// It names the action rather than the state, because the Linux menu has no
/// tick to show a state with — and this way one wording serves both platforms.
pub fn widget_label(lang: &str, shown: bool) -> &'static str {
    tr(
        lang,
        if shown {
            "widget_menu_hide"
        } else {
            "widget_menu_show"
        },
    )
}

/// The figure, the colour and the hover text the icon carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub label: String,
    pub state: State,
    pub tooltip: String,
}

/// What the icon shows for one snapshot.
///
/// The rules are the ones the previous build used, so the icon keeps behaving
/// the way its users know it: an ellipsis while a poll runs, an exclamation
/// mark after a failure, and the rounded balance — two digits at most — the
/// rest of the time.
pub fn status(snapshot: &Snapshot, config: &AppConfig, lang: &str) -> Status {
    if snapshot.checking {
        return Status {
            label: "...".to_owned(),
            state: State::NoData,
            tooltip: tr(lang, "checking").to_owned(),
        };
    }

    if let Some(error) = &snapshot.last_error {
        return Status {
            label: "!".to_owned(),
            state: State::Low,
            tooltip: format!("{}: {error}", tr(lang, "error")),
        };
    }

    match reading(snapshot, config) {
        Some((id, name, currency, total)) => {
            let mut tooltip = format!(
                "{} {}: {} {}",
                name,
                tr(lang, "balance_word"),
                format_amount(total),
                currency
            );
            for account in dsmon_core::accounts::all(config) {
                if account.id == id {
                    continue;
                }
                let Some((currency, balance)) = snapshot
                    .balances
                    .get(&account.id)
                    .and_then(preferred_balance)
                else {
                    continue;
                };
                tooltip.push_str(&format!(
                    "\n{} {}: {} {}",
                    account.label(),
                    tr(lang, "balance_word"),
                    format_amount(balance.total_balance),
                    currency
                ));
            }
            Status {
                label: icon::icon_label(total),
                state: state_of(snapshot, config, &id, total),
                tooltip,
            }
        }
        None => Status {
            label: "...".to_owned(),
            state: State::NoData,
            tooltip: tr(lang, "checking").to_owned(),
        },
    }
}

/// The reading the icon stands for: the first enabled balance account that
/// answered, in configuration order.
fn reading(snapshot: &Snapshot, config: &AppConfig) -> Option<(String, String, String, f64)> {
    dsmon_core::accounts::all(config)
        .filter(|account| {
            dsmon_core::catalog::find(&account.platform).is_some_and(|meta| meta.mode == Mode::Payg)
        })
        .find_map(|account| {
            snapshot
                .balances
                .get(&account.id)
                .and_then(preferred_balance)
                .map(|(currency, balance)| {
                    (
                        account.id.clone(),
                        account.label(),
                        currency.clone(),
                        balance.total_balance,
                    )
                })
        })
}

/// Low balance first, then a degraded service, then a day that is costing a
/// lot — the order the previous build used.
fn state_of(snapshot: &Snapshot, config: &AppConfig, _account_id: &str, _total: f64) -> State {
    if payg_is_low(snapshot, config) || package_plan_is_low(snapshot, config) {
        State::Low
    } else if matches!(
        snapshot.service_status.as_str(),
        "maintenance" | "minor" | "major" | "critical"
    ) {
        State::Degraded
    } else if snapshot.spending_is_brisk(config) || snapshot.package_spending_is_brisk(config) {
        State::Brisk
    } else {
        State::Ok
    }
}

/// Whether any enabled pay-as-you-go account is below its line. The icon has
/// one state for the whole program, so every account has a say.
fn payg_is_low(snapshot: &Snapshot, config: &AppConfig) -> bool {
    dsmon_core::accounts::all(config).any(|account| {
        if !account.alert_enabled
            || !dsmon_core::catalog::find(&account.platform)
                .is_some_and(|meta| meta.mode == Mode::Payg)
        {
            return false;
        }
        let line = low_line(account, config);
        line > 0.0
            && snapshot
                .balances
                .get(&account.id)
                .and_then(dsmon_core::model::preferred_balance)
                .is_some_and(|(_, balance)| balance.total_balance < line)
    })
}

/// Whether any configured plan's main window sits below the package line —
/// the ratio test the earlier build ran for its icon. Each plan is judged on
/// its own: there is no "preferred plan" here, so one plan running low is
/// enough to say so.
fn package_plan_is_low(snapshot: &Snapshot, config: &AppConfig) -> bool {
    for account in dsmon_core::accounts::all(config) {
        if !account.alert_enabled {
            continue;
        }
        if !dsmon_core::catalog::find(&account.platform)
            .is_some_and(|meta| meta.mode == Mode::Package)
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
        let Some(Subscription::Loaded(quota)) = snapshot.packages.get(&account.id) else {
            continue;
        };
        if main_window(quota)
            .and_then(|window| quota.get(window))
            .is_some_and(|entry| entry.percent_remaining < line)
        {
            return true;
        }
    }
    false
}

/// The account's own line, falling back to the global yuan line for DeepSeek.
fn low_line(account: &dsmon_core::config::AccountConfig, config: &AppConfig) -> f64 {
    if account.alert_threshold > 0.0 {
        account.alert_threshold
    } else if account.platform == dsmon_core::storage::KEY_DEEPSEEK {
        config.threshold_yuan
    } else {
        0.0
    }
}

/// Handle to the tray icon: draws it, and hands what the user picked to the
/// queue the application shares with everything else that can ask it to do
/// something.
pub struct Tray {
    /// Nothing at all when the desktop would not take an icon: the application
    /// keeps working, and the window stays on screen because there is no tray
    /// to bring it back from.
    handle: Option<platform::TrayHandle>,
    /// What the icon shows right now, so an unchanged reading costs nothing.
    published: Mutex<Option<(Status, IconTheme)>>,
}

impl Tray {
    /// Registers the icon and its menu.
    ///
    /// Menu picks land in the queue read by [`Tray::take_commands`]; `ctx` is
    /// woken as they arrive, so the interface reacts without waiting for the
    /// next frame.
    pub fn spawn(
        ctx: &egui::Context,
        lang: &str,
        theme: &IconTheme,
        widget: bool,
        commands: Arc<Mutex<Vec<Command>>>,
    ) -> Self {
        let handle = match platform::spawn(lang, theme, widget, commands, ctx.clone()) {
            Ok(handle) => Some(handle),
            Err(error) => {
                let _ = dsmon_core::storage::log_line(&format!(
                    "There is no tray icon this run: {error}"
                ));
                None
            }
        };

        Self {
            handle,
            published: Mutex::new(None),
        }
    }

    /// Draws `status`, unless the icon already shows it.
    pub fn publish(&self, status: &Status, theme: &IconTheme) {
        let Some(handle) = &self.handle else {
            return;
        };

        let Ok(mut published) = self.published.lock() else {
            return;
        };
        if let Some((last_status, last_theme)) = published.as_ref() {
            if last_status == status && last_theme == theme {
                return;
            }
        }
        handle.draw(status, theme);
        *published = Some((status.clone(), theme.clone()));
    }

    /// Whether a tray icon was created at all.
    ///
    /// This is the question a user-requested close asks: the icon exists and
    /// can bring the window back, even when the shell will not report its
    /// rectangle (Windows 11's overflow area is the usual case). `is_registered`
    /// remains the stricter answer for the automatic hide at start-up.
    pub fn available(&self) -> bool {
        self.handle.is_some()
    }

    /// Whether the desktop is really showing the icon.
    ///
    /// The question to ask before anything relies on the tray to reach the
    /// application, since the window is the only other way in.
    pub fn is_registered(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| handle.is_registered())
    }

    /// Relabels the menu after the interface language changed.
    pub fn set_language(&self, lang: &str) {
        if let Some(handle) = &self.handle {
            handle.set_language(lang);
        }
    }

    /// Points the widget entry at the other action, after the setting moved.
    pub fn set_widget(&self, shown: bool) {
        if let Some(handle) = &self.handle {
            handle.set_widget(shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsmon_core::model::{Balance, Balances};
    use std::collections::BTreeMap;

    fn snapshot_with(total: f64) -> Snapshot {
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
        snapshot.balances.insert("deepseek".to_owned(), balances);
        snapshot
    }

    fn config() -> AppConfig {
        let mut config = AppConfig::default();
        config.accounts.push(dsmon_core::config::AccountConfig {
            id: "deepseek".to_owned(),
            platform: "deepseek".to_owned(),
            name: "DeepSeek".to_owned(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        config.accounts.push(dsmon_core::config::AccountConfig {
            id: "openrouter".to_owned(),
            platform: "openrouter".to_owned(),
            name: "OpenRouter".to_owned(),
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

    /// A plan whose main window ran below the package line decides the icon,
    /// even when the balance is healthy.
    #[test]
    fn a_plan_below_the_package_line_turns_the_icon_low() {
        let mut snapshot = snapshot_with(100.0);
        let mut quota = dsmon_core::model::PackageQuota::new();
        quota.insert(
            "monthly".to_owned(),
            dsmon_core::model::QuotaWindow::from_percent(95.0, 0),
        );
        snapshot
            .packages
            .insert("opencode_go".to_owned(), Subscription::Loaded(quota));

        let config = config();
        assert_eq!(
            state_of(&snapshot, &config, "opencode_go", 100.0),
            State::Low
        );
    }

    #[test]
    fn a_plan_above_the_package_line_keeps_the_icon_ok() {
        let mut snapshot = snapshot_with(100.0);
        let mut quota = dsmon_core::model::PackageQuota::new();
        quota.insert(
            "monthly".to_owned(),
            dsmon_core::model::QuotaWindow::from_percent(80.0, 0),
        );
        snapshot
            .packages
            .insert("opencode_go".to_owned(), Subscription::Loaded(quota));

        let config = config();
        assert_eq!(
            state_of(&snapshot, &config, "opencode_go", 100.0),
            State::Ok
        );
    }

    #[test]
    fn a_brisk_package_day_turns_the_icon_brisk() {
        let mut snapshot = snapshot_with(100.0);
        snapshot
            .package_day_spend
            .insert("command_code".to_owned(), ("monthly".to_owned(), 12.0));

        let mut config = config();
        config.brisk_package_percent = 10.0;
        assert_eq!(
            state_of(&snapshot, &config, "deepseek", 100.0),
            State::Brisk
        );
    }

    #[test]
    fn the_icon_carries_the_balance_figure() {
        let config = config();
        let reported = status(&snapshot_with(12.4), &config, "zh");
        assert_eq!(reported.label, "12");
        assert_eq!(reported.state, State::Ok);
        assert!(
            reported.tooltip.contains("12.40 CNY"),
            "{}",
            reported.tooltip
        );

        // Above two digits the figure collapses, below the threshold it turns
        // into the low-balance colour.
        assert_eq!(status(&snapshot_with(1234.0), &config, "zh").label, "OK");
        assert_eq!(status(&snapshot_with(0.5), &config, "zh").state, State::Low);
    }

    #[test]
    fn a_running_poll_and_a_failure_replace_the_figure() {
        let config = config();

        let mut checking = snapshot_with(12.4);
        checking.checking = true;
        assert_eq!(status(&checking, &config, "zh").label, "...");

        let mut failed = snapshot_with(12.4);
        failed.last_error = Some("boom".to_owned());
        let reported = status(&failed, &config, "zh");
        assert_eq!(reported.label, "!");
        assert!(reported.tooltip.contains("boom"));
    }

    #[test]
    fn a_reading_from_another_provider_still_reaches_the_icon() {
        let mut snapshot = Snapshot::default();
        let mut balances = Balances::default();
        balances.insert(
            "USD".to_owned(),
            Balance {
                total_balance: 7.0,
                topped_up_balance: 7.0,
                granted_balance: 0.0,
            },
        );
        snapshot.balances.insert("openrouter".to_owned(), balances);

        let reported = status(&snapshot, &config(), "zh");
        assert_eq!(
            reported.label, "7.0",
            "below ten the figure keeps a decimal"
        );
        assert!(
            reported.tooltip.contains("OpenRouter"),
            "{}",
            reported.tooltip
        );
    }

    #[test]
    fn a_degraded_service_colours_the_icon_without_changing_the_figure() {
        let mut snapshot = snapshot_with(12.4);
        snapshot.service_status = "major".to_owned();
        let reported = status(&snapshot, &config(), "zh");
        assert_eq!(reported.label, "12");
        assert_eq!(reported.state, State::Degraded);
    }

    #[test]
    fn an_empty_snapshot_says_it_is_still_working() {
        let reported = status(&Snapshot::default(), &config(), "en");
        assert_eq!(reported.label, "...");
        assert_eq!(reported.state, State::NoData);
        assert_eq!(reported.tooltip, "Checking...");
    }

    #[test]
    fn the_icon_follows_the_configured_colour_style() {
        let theme = IconTheme {
            style: "custom".to_owned(),
            custom: BTreeMap::from([("ok".to_owned(), "#112233".to_owned())]),
        };
        assert_eq!(theme.state_color(State::Ok), [0x11, 0x22, 0x33]);
    }
}
