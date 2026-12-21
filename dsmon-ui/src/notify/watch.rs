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
        messages.extend(self.low_balance_message(snapshot, config, lang));
        if let Some(budget) = self.budget_message(snapshot, config, lang) {
            messages.push(budget);
        }
        if let Some(failure) = self.failure_message(snapshot, config, lang) {
            messages.push(failure);
        }
        messages.extend(self.package_low_message(snapshot, config, lang));
        messages.extend(self.brisk_message(snapshot, config, lang));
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
                crate::notify::format::format_busy_hours(hours),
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
