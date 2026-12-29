impl App {
    /// Reloads the records for the current filters and the balance page on
    /// screen, since each provider keeps its own history.
    fn reload_history(&mut self) {
        self.history.platform = match &self.page {
            Page::Balance(key) => key.clone(),
            _ => dsmon_core::storage::KEY_DEEPSEEK.to_owned(),
        };
        let accounts = dsmon_core::accounts::of_platform(&self.config, &self.history.platform);
        let accounts: Vec<_> = accounts.collect();
        if !accounts
            .iter()
            .any(|account| account.id == self.history.account)
        {
            self.history.account = accounts
                .first()
                .map(|account| account.id.clone())
                .unwrap_or_default();
        }

        let days = self.history.days;
        let currency = self.history.currency.clone();
        self.history.currencies =
            storage::history_currencies(&self.history.account, days).unwrap_or_default();
        self.history.records =
            storage::history_records(&self.history.account, days, currency.as_deref(), 5000)
                .unwrap_or_default();
    }

    /// Stores whatever the key fields hold. Blank fields are left alone.
    /// Returns false when a write fails, with the reason in the notice.
    fn store_keys(&mut self) -> bool {
        let mut failure = None;
        let draft_ids: std::collections::BTreeSet<String> = self
            .settings
            .draft
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        for (platform, value) in &self.settings.keys {
            if !draft_ids.contains(platform) {
                continue;
            }
            match storage::classify_key_input(value) {
                storage::KeyInput::Keep => continue,
                storage::KeyInput::Clear => {
                    if let Err(error) = storage::delete_secret(platform) {
                        failure = Some(error);
                        break;
                    }
                }
                storage::KeyInput::Set(secret) => {
                    // CodeArts signs with an AK/SK pair; a half-filled form is
                    // not a key this application can use.
                    if self
                        .settings
                        .draft
                        .accounts
                        .iter()
                        .any(|account| account.id == *platform && account.platform == "codearts")
                    {
                        if let Err(error) =
                            dsmon_core::platforms::codearts::split_credentials(secret)
                        {
                            failure = Some(error);
                            break;
                        }
                    }
                    // The same key under two names would be the same account
                    // polled twice and two histories for one balance.
                    if let Some(other) = self.settings.draft.accounts.iter().find(|account| {
                        account.id != *platform
                            && matches!(
                                storage::read_secret(&account.id),
                                Ok(Some(existing)) if existing == secret
                            )
                    }) {
                        failure = Some(format!(
                            "{} {}",
                            tr(&self.config.ui_language, "duplicate_key"),
                            other.label()
                        ));
                        break;
                    }
                    if let Err(error) = storage::store_secret(platform, secret) {
                        failure = Some(error);
                        break;
                    }
                }
            }
        }

        match failure {
            Some(error) => {
                self.settings.notice = Some(error);
                false
            }
            None => true,
        }
    }

    /// Saves the keys and the account list from the credentials card.
    fn save_keys(&mut self) {
        let previous = self.config.accounts.clone();
        if !self.store_keys() {
            return;
        }
        self.forget_removed_accounts(&previous);

        self.config.accounts = self.settings.draft.accounts.clone();
        self.config.widget_order = self.settings.draft.widget_order.clone();
        self.last_snapshot_revision = u64::MAX;
        if let Err(error) = self.config.save() {
            self.settings.notice = Some(error);
            return;
        }

        self.settings.configured = configured_platforms(&self.config);
        self.settings.refresh_stored();
        self.configured = self.settings.configured.clone();
        self.stored_accounts = stored_accounts(&self.config);
        self.settings.keys.clear();
        self.settings.codearts_keys.clear();
        self.settings.add_notice = None;
        self.settings.pending_clear = false;
        self.settings.pending_clear_save = false;

        let lang = self.config.ui_language.clone();
        self.settings.notice = Some(tr(&lang, "og_credentials_saved").to_owned());
        self.settle_page_after_account_change();
        self.subscriptions.reload(&self.config.accounts);
        self.reload_history();
        self.monitor.refresh();
    }

    /// A page whose platform lost its last account would draw nothing.
    fn settle_page_after_account_change(&mut self) {
        if let Page::Balance(platform) = &self.page {
            if !self.configured.contains(platform) {
                self.page = if self.configured.is_empty() {
                    Page::Settings
                } else {
                    Page::Overview
                };
            }
        }
    }

    /// Deletes the secrets of accounts that are no longer in the list.
    fn forget_removed_accounts(&self, previous: &[dsmon_core::config::AccountConfig]) {
        for account in previous {
            if !self
                .settings
                .draft
                .accounts
                .iter()
                .any(|kept| kept.id == account.id)
            {
                let _ = storage::delete_secret(&account.id);
            }
        }
    }

    /// Persists the settings draft, including any newly entered keys.
    fn save_settings(&mut self, ctx: &egui::Context) {
        let previous = self.config.accounts.clone();
        let draft = self.settings.draft.clone();

        if !self.store_keys() {
            return;
        }
        self.forget_removed_accounts(&previous);
        if let Err(error) = draft.save() {
            self.settings.notice = Some(error);
            return;
        }

        let language_changed = self.config.ui_language != draft.ui_language;
        let auto_start_changed = self.config.auto_start != draft.auto_start;
        self.config = draft;
        self.last_snapshot_revision = u64::MAX;
        self.configured = configured_platforms(&self.config);
        self.settings.configured = self.configured.clone();
        self.stored_accounts = stored_accounts(&self.config);
        if auto_start_changed {
            self.apply_auto_start();
        }
        apply_theme(ctx, &self.config);
        let lang = self.config.ui_language.clone();
        if language_changed {
            self.tray.set_language(&lang);
        }
        // A page whose platform lost its last account would draw nothing.
        self.settle_page_after_account_change();
        self.settings.reset(self.config.clone());
        self.settings.notice = Some(tr(&lang, "og_credentials_saved").to_owned());
        self.subscriptions.reload(&self.config.accounts);
        self.reload_history();
        self.monitor.refresh();
    }

    /// Everything that has been asked of the application since the last frame.
    fn take_commands(&self) -> Vec<crate::tray::Command> {
        match self.commands.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        }
    }

    /// Acts on whatever the user picked in the tray menu.
    fn drain_tray_commands(&mut self, ctx: &egui::Context) {
        use crate::tray::Command;

        for command in self.take_commands() {
            match command {
                Command::ShowBalance => {
                    let lang = self.config.ui_language.clone();
                    crate::notify::send(crate::notify::balance_message(
                        &self.monitor.snapshot(),
                        &self.config,
                        &lang,
                    ));
                }
                Command::OpenWindow => show_window(ctx),
                Command::Refresh => self.monitor.refresh(),
                Command::OpenSettings => {
                    self.page = Page::Settings;
                    show_window(ctx);
                }
                Command::ToggleWidget => self.toggle_widget(),
                Command::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// Brings the desktop widget up or down for good.
    ///
    /// Only the setting and the start are done here: hiding is the widget's own
    /// business, since it is the process that has to end — it reads the same
    /// file and closes itself.
    fn toggle_widget(&mut self) {
        self.config.widget_enabled = !self.config.widget_enabled;
        self.settings.draft.widget_enabled = self.config.widget_enabled;
        if let Err(error) = self.config.save() {
            let _ = storage::log_line(&format!("The configuration could not be written: {error}"));
        }

        if self.config.widget_enabled {
            if let Err(error) = crate::widget::start_process() {
                let _ =
                    storage::log_line(&format!("The desktop widget could not be started: {error}"));
            }
        }
        self.tray.set_widget(self.config.widget_enabled);
    }

    /// A second launch cannot raise a window that belongs to this process, so
    /// it asks; showing the window is the whole of what it can ask for.
    fn drain_instance_requests(&self, ctx: &egui::Context) {
        let asked = match self.requests.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => Vec::new(),
        };
        if asked.contains(&crate::instance::Request::Show) {
            show_window(ctx);
        }
    }

    /// The widget's own close button writes the setting the tray entry shows,
    /// so that entry follows the file rather than only what this process
    /// remembers. Read on a timer: the file is small, but it is not free.
    fn follow_widget_setting(&mut self) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(2);
        if self.widget_checked.elapsed() < EVERY {
            return;
        }
        self.widget_checked = std::time::Instant::now();

        let stored = AppConfig::load().widget_enabled;
        if stored != self.config.widget_enabled {
            self.config.widget_enabled = stored;
            self.settings.draft.widget_enabled = stored;
            self.tray.set_widget(stored);
        }
    }

    /// Flips the interface between the light and the dark scheme and remembers
    /// the choice. The sidebar button is the only way in.
    fn toggle_scheme(&mut self, ctx: &egui::Context) {
        let mode = theme::toggled(ctx.theme());
        theme::set_mode(ctx, mode);
        self.config.ui_theme = theme::mode_to_config(mode).to_owned();
        self.settings.draft.ui_theme = self.config.ui_theme.clone();
        let _ = self.config.save();
    }
}
