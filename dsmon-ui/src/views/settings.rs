//! Settings page: tabbed layout for credentials, general/alerts and data/about,
//! with a clear step-by-step setup guide and vector icon controls.

use dsmon_core::config::{
    AppConfig, ALERT_MODES, LANGUAGES, MAX_INTERVAL_MINUTES, MAX_LINE_PERCENT, MAX_RETENTION_DAYS,
    MAX_THRESHOLD_YUAN, MIN_INTERVAL_MINUTES, MIN_RETENTION_DAYS,
};
use egui::{CornerRadius, Margin, RichText, Stroke};

use super::{badge, card, View};
use crate::icons::{self, ButtonTone, Icon};
use crate::theme::{Palette, Style};
use dsmon_core::catalog::Mode;
use dsmon_core::monitor::Snapshot;
use dsmon_core::storage;

/// Where the release page lives, opened from the About card.
pub const RELEASES_URL: &str = "https://github.com/wenyinos/DeepSeekBalanceMonitor/releases";

/// Top-level sections inside the settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Accounts,
    General,
    Data,
}

/// What the page asks the application to do after a click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Write the draft to disk and store any new keys.
    Save,
    /// Discard the draft and reload from disk.
    Cancel,
    /// Open an external https URL (platform console or releases page).
    OpenUrl(&'static str),
    /// Store the keys entered in the credentials card right away.
    SaveKeys,
    /// The user confirmed clearing the keys marked with `0`.
    ConfirmClear,
    /// Ask one account to prove its key now.
    TestAccount(String),
    /// Copy the database, key and configuration into a timestamped folder.
    BackupNow,
    /// Arrange for a backup folder to replace the data on the next start.
    RestoreFrom(String),
    /// Copy the earlier build's data into this one.
    ImportLegacy,
    /// Drop the records that sit outside the retention window and compact the
    /// database, so its size comes back down.
    ClearOldData,
    /// Apply the draft's theme without saving, so the change is visible at once.
    Preview,
    /// Toggle starting with the desktop session immediately.
    AutoStart(bool),
}

/// Page state, owned by the application.
#[derive(Debug, Clone)]
pub struct State {
    /// Active settings section.
    pub tab: Tab,
    /// Whether the quick-start setup guide card is expanded.
    pub show_guide: bool,
    /// Edited copy of the configuration.
    pub draft: AppConfig,
    /// New key material, keyed by account id; empty means "keep what is
    /// stored", and a single `0` asks for the stored secret to be removed.
    pub keys: std::collections::BTreeMap<String, String>,
    /// CodeArts accounts take two values. The pair is edited here and written
    /// into `keys` as `AK\nSK`, so the rest of the page still sees one secret.
    pub codearts_keys: std::collections::BTreeMap<String, (String, String)>,
    /// Platform picked in the "add account" row, one per group heading.
    pub new_platforms: std::collections::BTreeMap<String, String>,
    /// Key typed for the account about to be added.
    pub new_key: String,
    /// AK and SK typed for a CodeArts account about to be added.
    pub new_ak: String,
    pub new_sk: String,
    /// Folder typed into the restore field.
    pub restore_path: String,
    /// Feedback shown in the credentials card.
    pub notice: Option<String>,
    /// Feedback shown next to the add-account fields.
    pub add_notice: Option<String>,
    /// Feedback shown in the general card.
    pub general_notice: Option<String>,
    /// Feedback shown in the data card.
    pub data_notice: Option<String>,
    /// Set while an erase is waiting for a second click.
    pub pending_clear: bool,
    /// Whether the confirmation was raised by the page's main Save button, so
    /// confirming it saves the whole draft instead of only the keys.
    pub pending_clear_save: bool,
    /// Platforms that already have a key stored.
    pub configured: std::collections::BTreeSet<String>,
    /// Accounts that already have a key stored.
    pub stored: std::collections::BTreeSet<String>,
    /// Account id currently being dragged in the widget card order list.
    pub dragging_widget_id: Option<String>,
}

impl State {
    pub fn new(config: AppConfig, configured: std::collections::BTreeSet<String>) -> Self {
        let stored: std::collections::BTreeSet<String> = config
            .accounts
            .iter()
            .filter(|account| matches!(storage::read_secret(&account.id), Ok(Some(_))))
            .map(|account| account.id.clone())
            .collect();
        let show_guide = stored.is_empty();
        Self {
            tab: Tab::Accounts,
            show_guide,
            draft: config,
            keys: std::collections::BTreeMap::new(),
            codearts_keys: std::collections::BTreeMap::new(),
            new_platforms: std::collections::BTreeMap::new(),
            new_key: String::new(),
            new_ak: String::new(),
            new_sk: String::new(),
            restore_path: String::new(),
            notice: None,
            add_notice: None,
            general_notice: None,
            data_notice: None,
            pending_clear: false,
            pending_clear_save: false,
            configured,
            stored,
            dragging_widget_id: None,
        }
    }

    /// Replaces the draft while keeping the active tab and configured set.
    pub fn reset(&mut self, config: AppConfig) {
        let configured = std::mem::take(&mut self.configured);
        let tab = self.tab;
        *self = Self::new(config, configured);
        self.tab = tab;
    }

    /// Recomputes which accounts already have a stored secret.
    pub fn refresh_stored(&mut self) {
        self.stored = self
            .draft
            .accounts
            .iter()
            .filter(|account| matches!(storage::read_secret(&account.id), Ok(Some(_))))
            .map(|account| account.id.clone())
            .collect();
    }

    /// Whether any field asks for its stored key to be erased.
    pub fn has_clear_request(&self) -> bool {
        self.keys.values().any(|value| {
            matches!(
                dsmon_core::storage::classify_key_input(value),
                dsmon_core::storage::KeyInput::Clear
            )
        })
    }
}

/// Draws the page.
pub fn show(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    saved: &AppConfig,
    newer_version: Option<&str>,
    snapshot: &Snapshot,
) -> Option<Action> {
    let mut action = None;
    let mut preview = false;
    let is_dirty = state.draft != *saved || state.keys.values().any(|v| !v.is_empty());

    top_bar(ui, view, state, is_dirty, &mut action);

    match state.tab {
        Tab::Accounts => {
            if state.show_guide {
                guide_card(ui, view, state);
            }
            credentials_card(ui, view, state, &mut action, snapshot);
            if !state.draft.accounts.is_empty() {
                widget_order_card(ui, view, state);
            }
        }
        Tab::General => {
            ui.columns(2, |columns| {
                general_card(&mut columns[0], view, state, &mut preview, &mut action);
                alerts_card(&mut columns[1], view, state);
            });
        }
        Tab::Data => {
            ui.columns(2, |columns| {
                data_card(&mut columns[0], view, state, &mut action);
                backup_card(&mut columns[1], view, state, &mut action);
                about_card(&mut columns[1], view, newer_version, &mut action);
            });
        }
    }

    if action.is_none() && preview {
        action = Some(Action::Preview);
    }
    action
}

fn top_bar(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    is_dirty: bool,
    action: &mut Option<Action>,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (tab, icon, label_key) in [
                (Tab::Accounts, Icon::Key, "settings_tab_accounts"),
                (Tab::General, Icon::Sliders, "settings_tab_general"),
                (Tab::Data, Icon::Database, "settings_tab_data"),
            ] {
                if icons::tab_button(ui, palette, icon, view.text(label_key), state.tab == tab)
                    .clicked()
                {
                    state.tab = tab;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::labeled_button(
                    ui,
                    palette,
                    Icon::Check,
                    view.text("save"),
                    ButtonTone::Primary,
                )
                .clicked()
                {
                    *action = Some(Action::Save);
                }
                if icons::labeled_button(
                    ui,
                    palette,
                    Icon::Restore,
                    view.text("cancel"),
                    ButtonTone::Secondary,
                )
                .clicked()
                {
                    *action = Some(Action::Cancel);
                }
                if is_dirty {
                    badge(
                        ui,
                        view.text("unsaved_changes"),
                        palette.warning,
                        palette.warning.gamma_multiply(0.16),
                    );
                }
            });
        });
    });
}

fn guide_card(ui: &mut egui::Ui, view: &View<'_>, state: &mut State) {
    let palette = view.palette;
    let tint = palette
        .accent
        .gamma_multiply(if palette.dark { 0.11 } else { 0.08 });

    egui::Frame::NONE
        .fill(tint)
        .stroke(Stroke::new(1.0, palette.accent.gamma_multiply(0.32)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                icons::paint(
                    ui.painter(),
                    Icon::Key,
                    icon_rect.center(),
                    13.0,
                    palette.accent,
                );
                ui.label(
                    RichText::new(view.text("guide_title"))
                        .size(13.5)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !state.stored.is_empty()
                        && icons::compact_button(
                            ui,
                            palette,
                            Icon::Check,
                            view.text("hide_guide"),
                            ButtonTone::Secondary,
                        )
                        .clicked()
                    {
                        state.show_guide = false;
                    }
                    if icons::compact_button(
                        ui,
                        palette,
                        Icon::Import,
                        view.text("guide_go_import"),
                        ButtonTone::Secondary,
                    )
                    .clicked()
                    {
                        state.tab = Tab::Data;
                    }
                });
            });
            ui.add_space(4.0);
            for key in ["guide_step_1", "guide_step_2", "guide_step_3"] {
                ui.label(
                    RichText::new(view.text(key))
                        .size(12.0)
                        .color(palette.text_primary),
                );
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new(view.text("guide_legacy_hint"))
                    .size(11.5)
                    .color(palette.text_secondary),
            );
        });
    ui.add_space(8.0);
}

/// A settings row: label on the left, control on the right.
fn row(ui: &mut egui::Ui, palette: &Palette, label: &str, control: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.5).color(palette.text_primary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            control(ui);
        });
    });
    ui.add_space(4.0);
}

fn alert_mode_label(view: &View<'_>, mode: &str) -> &'static str {
    match mode {
        "never" => view.text("alert_mode_never"),
        "always" => view.text("alert_mode_always"),
        "once" => view.text("alert_mode_once"),
        _ => view.text("alert_mode_once"),
    }
}

fn credentials_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    action: &mut Option<Action>,
    snapshot: &Snapshot,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("group_credentials"))
                    .size(15.5)
                    .color(palette.text_primary)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::compact_button(
                    ui,
                    palette,
                    Icon::Check,
                    view.text("save_keys"),
                    ButtonTone::Secondary,
                )
                .clicked()
                {
                    *action = Some(Action::SaveKeys);
                }
                if !state.show_guide
                    && icons::compact_button(
                        ui,
                        palette,
                        Icon::Key,
                        view.text("open_guide"),
                        ButtonTone::Secondary,
                    )
                    .clicked()
                {
                    state.show_guide = true;
                }
            });
        });

        ui.add_space(2.0);
        if let Some(notice) = &state.notice {
            ui.label(RichText::new(notice).color(palette.positive).size(12.0));
        }
        ui.label(
            RichText::new(view.text("keys_hint"))
                .color(palette.text_secondary)
                .size(11.5),
        );

        if state.pending_clear {
            ui.add_space(6.0);
            egui::Frame::NONE
                .fill(palette.destructive.gamma_multiply(0.12))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(view.text("clear_confirm"))
                                .color(palette.destructive)
                                .size(12.0),
                        );
                        if icons::compact_button(
                            ui,
                            palette,
                            Icon::Trash,
                            view.text("confirm"),
                            ButtonTone::Danger,
                        )
                        .clicked()
                        {
                            *action = Some(Action::ConfirmClear);
                        }
                        if icons::compact_button(
                            ui,
                            palette,
                            Icon::Restore,
                            view.text("cancel"),
                            ButtonTone::Secondary,
                        )
                        .clicked()
                        {
                            state.pending_clear = false;
                            state.pending_clear_save = false;
                        }
                    });
                });
        }

        ui.add_space(8.0);

        for (heading, hint, mode) in [
            ("payg_accounts", "payg_accounts_hint", Mode::Payg),
            ("package_accounts", "package_accounts_hint", Mode::Package),
        ] {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(view.text(heading))
                        .color(palette.text_primary)
                        .size(13.0)
                        .strong(),
                );
                ui.label(
                    RichText::new(view.text(hint))
                        .color(palette.text_secondary)
                        .size(11.5),
                );
            });
            ui.add_space(4.0);

            let indices: Vec<usize> = state
                .draft
                .accounts
                .iter()
                .enumerate()
                .filter(|(_, account)| {
                    dsmon_core::catalog::find(&account.platform)
                        .is_some_and(|meta| meta.mode == mode)
                })
                .map(|(index, _)| index)
                .collect();

            let mut remove = None;
            let mut test = None;
            let mut open_url = None;
            for index in indices {
                let id = state.draft.accounts[index].id.clone();
                ui.push_id(id, |ui| {
                    account_row(
                        ui,
                        view,
                        state,
                        index,
                        &mut remove,
                        &mut test,
                        &mut open_url,
                        snapshot,
                    );
                });
            }
            if let Some(index) = remove {
                let removed = state.draft.accounts.remove(index);
                state.keys.remove(&removed.id);
                state.codearts_keys.remove(&removed.id);
            }
            if let Some(id) = test {
                *action = Some(Action::TestAccount(id));
            }
            if let Some(url) = open_url {
                *action = Some(Action::OpenUrl(url));
            }

            add_account_row(ui, view, state, heading, mode, action);
            ui.add_space(8.0);
        }
    });
}

/// Reorders desktop widget cards across pay-as-you-go and package accounts via
/// drag-and-drop handles or up/down micro-adjustment buttons.
fn widget_order_card(ui: &mut egui::Ui, view: &View<'_>, state: &mut State) {
    let palette = view.palette;
    let items: Vec<(String, String, &'static str, Mode)> =
        dsmon_core::accounts::widget_accounts(&state.draft)
            .into_iter()
            .filter_map(|account| {
                let meta = dsmon_core::catalog::find(&account.platform)?;
                Some((
                    account.id.clone(),
                    account.label(),
                    meta.display_name,
                    meta.mode,
                ))
            })
            .collect();
    let mut visible_ids: Vec<String> = items.iter().map(|(id, _, _, _)| id.clone()).collect();

    card(ui, palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(view.text("widget_order_title"))
                    .color(palette.text_primary)
                    .size(14.0)
                    .strong(),
            );
            ui.label(
                RichText::new(view.text("widget_order_hint"))
                    .color(palette.text_secondary)
                    .size(11.5),
            );
        });
        ui.add_space(6.0);

        if items.is_empty() {
            ui.label(
                RichText::new(view.text("widget_order_empty"))
                    .color(palette.text_secondary)
                    .size(12.0),
            );
            return;
        }

        let count = items.len();
        let mut row_centers = Vec::with_capacity(count);
        let mut move_swap: Option<(usize, usize)> = None;

        for (index, (id, label, platform_name, mode)) in items.iter().enumerate() {
            let is_dragging = state.dragging_widget_id.as_deref() == Some(id.as_str());
            let fill = if is_dragging {
                palette.accent.gamma_multiply(0.14)
            } else {
                palette.bg_app
            };
            let stroke = if is_dragging {
                Stroke::new(1.0, palette.accent)
            } else {
                Stroke::NONE
            };

            let frame_resp = egui::Frame::NONE
                .fill(fill)
                .stroke(stroke)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let controls_w = 50.0_f32;
                        let left_w = (ui.available_width() - controls_w).max(120.0);
                        let (left_rect, drag_resp) =
                            ui.allocate_exact_size(egui::vec2(left_w, 24.0), egui::Sense::drag());

                        let cy = left_rect.center().y;
                        let grip_color = if is_dragging || drag_resp.hovered() {
                            palette.accent
                        } else {
                            palette.text_secondary
                        };
                        icons::paint(
                            ui.painter(),
                            Icon::Grip,
                            egui::pos2(left_rect.left() + 10.0, cy),
                            13.0,
                            grip_color,
                        );

                        let idx_text = format!("{}.", index + 1);
                        ui.painter().text(
                            egui::pos2(left_rect.left() + 26.0, cy),
                            egui::Align2::LEFT_CENTER,
                            idx_text,
                            egui::FontId::proportional(11.5),
                            palette.text_secondary,
                        );

                        let mode_label = match mode {
                            Mode::Payg => view.text("mode_payg_badge"),
                            Mode::Package => view.text("mode_package_badge"),
                        };
                        let meta_text = format!("{platform_name} · {mode_label}");
                        let meta_font = egui::FontId::proportional(11.0);
                        let meta_w = ui
                            .painter()
                            .layout_no_wrap(
                                meta_text.clone(),
                                meta_font.clone(),
                                palette.text_secondary,
                            )
                            .size()
                            .x;
                        let meta_right = left_rect.right() - 6.0;
                        let name_left = left_rect.left() + 44.0;
                        let name_right = (meta_right - meta_w - 10.0).max(name_left + 40.0);
                        let name_rect = egui::Rect::from_min_max(
                            egui::pos2(name_left, left_rect.top()),
                            egui::pos2(name_right, left_rect.bottom()),
                        );
                        ui.painter().with_clip_rect(name_rect).text(
                            egui::pos2(name_left, cy),
                            egui::Align2::LEFT_CENTER,
                            label,
                            egui::FontId::proportional(12.5),
                            palette.text_primary,
                        );
                        if meta_right - meta_w >= name_left + 40.0 {
                            ui.painter().text(
                                egui::pos2(meta_right, cy),
                                egui::Align2::RIGHT_CENTER,
                                meta_text,
                                meta_font,
                                palette.text_secondary,
                            );
                        }

                        if drag_resp.drag_started() {
                            state.dragging_widget_id = Some(id.clone());
                        }
                        if drag_resp.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        } else if drag_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        drag_resp.on_hover_text(view.text("drag_reorder_tip"));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icons::mini_icon_button(
                                ui,
                                palette,
                                Icon::ArrowDown,
                                view.text("move_down_tip"),
                                index + 1 < count,
                            )
                            .clicked()
                                && index + 1 < count
                            {
                                move_swap = Some((index, index + 1));
                            }
                            if icons::mini_icon_button(
                                ui,
                                palette,
                                Icon::ArrowUp,
                                view.text("move_up_tip"),
                                index > 0,
                            )
                            .clicked()
                                && index > 0
                            {
                                move_swap = Some((index - 1, index));
                            }
                        });
                    });
                });
            row_centers.push(frame_resp.response.rect.center().y);
            ui.add_space(4.0);
        }

        if let Some((a, b)) = move_swap {
            visible_ids.swap(a, b);
            apply_widget_order(&mut state.draft, &visible_ids);
        }

        if let Some(drag_id) = state.dragging_widget_id.clone() {
            let primary_down = ui.input(|input| input.pointer.primary_down());
            if !primary_down {
                state.dragging_widget_id = None;
            } else {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                if let Some(pointer_y) = ui
                    .input(|input| input.pointer.interact_pos())
                    .map(|pos| pos.y)
                {
                    if let Some(cur) = visible_ids.iter().position(|id| id == &drag_id) {
                        if cur > 0 && pointer_y < row_centers[cur - 1] {
                            visible_ids.swap(cur - 1, cur);
                            apply_widget_order(&mut state.draft, &visible_ids);
                        } else if cur + 1 < visible_ids.len() && pointer_y > row_centers[cur + 1] {
                            visible_ids.swap(cur, cur + 1);
                            apply_widget_order(&mut state.draft, &visible_ids);
                        }
                    }
                }
            }
        }
    });
}

/// Writes `visible_ids` to the front of `draft.widget_order` while preserving
/// the relative order of valid accounts currently hidden from the widget.
fn apply_widget_order(draft: &mut AppConfig, visible_ids: &[String]) {
    let valid_ids: std::collections::BTreeSet<&str> = draft
        .accounts
        .iter()
        .map(|account| account.id.as_str())
        .collect();
    let mut next = Vec::with_capacity(draft.accounts.len());
    let mut seen = std::collections::BTreeSet::new();
    for id in visible_ids {
        if valid_ids.contains(id.as_str()) && seen.insert(id.clone()) {
            next.push(id.clone());
        }
    }
    for id in &draft.widget_order {
        if valid_ids.contains(id.as_str()) && seen.insert(id.clone()) {
            next.push(id.clone());
        }
    }
    draft.widget_order = next;
}

/// One account rendered inside a subtle rounded container so rows stay clearly
/// separated and long platform names never truncate awkwardly.
#[allow(clippy::too_many_arguments)]
fn account_row(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    index: usize,
    remove: &mut Option<usize>,
    test: &mut Option<String>,
    open_url: &mut Option<&'static str>,
    snapshot: &Snapshot,
) {
    let palette = view.palette;
    let State {
        draft,
        keys,
        codearts_keys,
        stored,
        ..
    } = state;
    let account = &mut draft.accounts[index];
    let meta = dsmon_core::catalog::find(&account.platform);
    let platform = meta
        .map(|meta| meta.display_name)
        .unwrap_or(account.platform.as_str())
        .to_owned();
    let console_url = meta.map(|meta| meta.console_url);
    let id = account.id.clone();
    let is_codearts = account.platform == "codearts";
    let has_stored = stored.contains(&id);
    let mut key_text = keys.get(&id).cloned().unwrap_or_default();

    egui::Frame::NONE
        .fill(palette.bg_app)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(
                    egui::TextEdit::singleline(&mut account.name)
                        .hint_text(view.text("account_name"))
                        .desired_width(120.0),
                );
                badge(ui, &platform, palette.text_secondary, palette.bg_panel);

                if is_codearts {
                    let pair = codearts_keys
                        .entry(id.clone())
                        .or_insert_with(|| (String::new(), String::new()));
                    let ak_hint = if has_stored { "AK (saved)" } else { "AK" };
                    let sk_hint = if has_stored { "SK (saved)" } else { "SK" };
                    ui.add(
                        egui::TextEdit::singleline(&mut pair.0)
                            .password(true)
                            .hint_text(ak_hint)
                            .desired_width(92.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut pair.1)
                            .password(true)
                            .hint_text(sk_hint)
                            .desired_width(92.0),
                    );
                    let (ak, sk) = (pair.0.trim().to_owned(), pair.1.trim().to_owned());
                    if ak.is_empty() && sk.is_empty() {
                        keys.remove(&id);
                        key_text.clear();
                    } else {
                        let combined = format!("{ak}\n{sk}");
                        keys.insert(id.clone(), combined.clone());
                        key_text = combined;
                    }
                } else {
                    let key = keys.entry(id.clone()).or_default();
                    let hint = if has_stored {
                        view.text("key_placeholder_saved")
                    } else {
                        view.text("key_placeholder_new")
                    };
                    ui.add(
                        egui::TextEdit::singleline(key)
                            .password(true)
                            .hint_text(hint)
                            .desired_width(184.0),
                    );
                    key_text = key.clone();
                }

                let result = snapshot.test_results.get(&id);
                let (status, fg) = if !key_text.is_empty() {
                    (
                        if key_text.trim() == "0" {
                            view.text("key_status_clear")
                        } else {
                            view.text("key_status_unsaved")
                        },
                        palette.text_secondary,
                    )
                } else if let Some(result) = result {
                    (
                        if result.ok {
                            view.text("test_ok")
                        } else {
                            view.text("test_failed")
                        },
                        if result.ok {
                            palette.positive
                        } else {
                            palette.destructive
                        },
                    )
                } else if has_stored {
                    (view.text("key_status_saved"), palette.positive)
                } else {
                    (view.text("key_status_missing"), palette.warning)
                };
                let status_resp = badge(ui, status, fg, fg.gamma_multiply(0.15));
                if let Some(result) = result {
                    status_resp.on_hover_text(&result.message);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if icons::icon_button(
                        ui,
                        palette,
                        Icon::Trash,
                        view.text("remove_account_tip"),
                        true,
                    )
                    .clicked()
                    {
                        *remove = Some(index);
                    }
                    if icons::compact_button(
                        ui,
                        palette,
                        Icon::Play,
                        view.text("test_key"),
                        ButtonTone::Secondary,
                    )
                    .clicked()
                    {
                        *test = Some(account.id.clone());
                    }
                    if let Some(url) = console_url {
                        let tip = format!("{} ({url})", view.text("open_console_tip"));
                        if icons::icon_button(ui, palette, Icon::ExternalLink, &tip, false)
                            .clicked()
                        {
                            *open_url = Some(url);
                        }
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    RichText::new(view.text("account_alert_line"))
                        .color(palette.text_secondary)
                        .size(11.5),
                )
                .on_hover_text(view.text("alert_line_tip"));
                ui.add(
                    egui::DragValue::new(&mut account.alert_threshold)
                        .range(0.0..=10_000.0)
                        .speed(0.1),
                )
                .on_hover_text(view.text("alert_line_tip"));
                ui.add_space(8.0);
                ui.label(
                    RichText::new(view.text("account_budget"))
                        .color(palette.text_secondary)
                        .size(11.5),
                )
                .on_hover_text(view.text("budget_tip"));
                ui.add(
                    egui::DragValue::new(&mut account.monthly_budget)
                        .range(0.0..=100_000.0)
                        .speed(0.5),
                )
                .on_hover_text(view.text("budget_tip"));
                if meta.is_some_and(|m| m.mode == Mode::Package) {
                    ui.add_space(8.0);
                    let mut day = account.billing_day.unwrap_or(0);
                    ui.label(
                        RichText::new(view.text("billing_day_label"))
                            .color(palette.text_secondary)
                            .size(11.5),
                    )
                    .on_hover_text(view.text("billing_day_settings_tip"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut day)
                                .range(0..=dsmon_core::config::MAX_BILLING_DAY)
                                .speed(0.2),
                        )
                        .on_hover_text(view.text("billing_day_settings_tip"))
                        .changed()
                    {
                        account.billing_day = (day > 0).then_some(day);
                    }
                }
                ui.add_space(8.0);
                ui.checkbox(&mut account.alert_enabled, view.text("account_alerts"));
                ui.checkbox(
                    &mut account.show_in_widget,
                    view.text("widget_show_account"),
                );
            });
        });
    ui.add_space(6.0);
}

/// Combines a CodeArts AK/SK pair into the stored two-line secret.
fn codearts_secret(ak: &str, sk: &str) -> Option<String> {
    let (ak, sk) = (ak.trim(), sk.trim());
    if ak.is_empty() || sk.is_empty() {
        None
    } else {
        Some(format!("{ak}\n{sk}"))
    }
}

/// Finds an account that already uses `secret`.
fn duplicate_account(state: &State, secret: &str) -> Option<String> {
    state
        .draft
        .accounts
        .iter()
        .find(|account| {
            matches!(state.keys.get(&account.id), Some(existing) if existing == secret)
                || matches!(
                    storage::read_secret(&account.id),
                    Ok(Some(existing)) if existing == secret
                )
        })
        .map(|account| account.label())
}

/// The row that adds another account of one mode, with a direct console link.
fn add_account_row(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    heading: &str,
    mode: Mode,
    action: &mut Option<Action>,
) {
    let palette = view.palette;
    let platforms: Vec<&dsmon_core::catalog::PlatformMeta> = dsmon_core::catalog::PLATFORMS
        .iter()
        .filter(|meta| meta.implemented && meta.mode == mode)
        .collect();
    if platforms.is_empty() {
        return;
    }

    let mut chosen = state
        .new_platforms
        .get(heading)
        .cloned()
        .filter(|key| platforms.iter().any(|meta| meta.key == key))
        .unwrap_or_else(|| platforms[0].key.to_owned());
    let chosen_meta = platforms
        .iter()
        .find(|meta| meta.key == chosen)
        .copied()
        .unwrap_or(platforms[0]);

    egui::Frame::NONE
        .fill(palette.bg_input.gamma_multiply(0.5))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                egui::ComboBox::from_id_salt(format!("add-account-{heading}"))
                    .selected_text(
                        RichText::new(chosen_meta.display_name).color(palette.text_primary),
                    )
                    .show_ui(ui, |ui| {
                        for meta in &platforms {
                            ui.selectable_value(
                                &mut chosen,
                                meta.key.to_owned(),
                                meta.display_name,
                            );
                        }
                    });
                let tip = format!(
                    "{} ({})",
                    view.text("open_console_tip"),
                    chosen_meta.console_url
                );
                if icons::icon_button(ui, palette, Icon::ExternalLink, &tip, false).clicked() {
                    *action = Some(Action::OpenUrl(chosen_meta.console_url));
                }

                if chosen == "codearts" {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_ak)
                            .password(true)
                            .hint_text("AK")
                            .desired_width(110.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_sk)
                            .password(true)
                            .hint_text("SK")
                            .desired_width(110.0),
                    );
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.new_key)
                            .password(true)
                            .hint_text(view.text("key_placeholder_new"))
                            .desired_width(226.0),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::compact_button(
                        ui,
                        palette,
                        Icon::Plus,
                        view.text("add_account"),
                        ButtonTone::Primary,
                    )
                    .clicked()
                    {
                        let codearts = chosen == "codearts";
                        let (ak, sk) = (
                            state.new_ak.trim().to_owned(),
                            state.new_sk.trim().to_owned(),
                        );
                        if codearts && ak.is_empty() != sk.is_empty() {
                            state.add_notice = Some(view.text("codearts_needs_both").to_owned());
                        } else {
                            let secret = if codearts {
                                codearts_secret(&ak, &sk)
                            } else {
                                Some(state.new_key.trim().to_owned())
                                    .filter(|value| !value.is_empty())
                            };
                            let duplicate = secret
                                .as_deref()
                                .and_then(|secret| duplicate_account(state, secret));
                            if let Some(other) = duplicate {
                                state.add_notice =
                                    Some(format!("{} {other}", view.text("duplicate_key")));
                            } else {
                                let id = dsmon_core::accounts::new_id(&state.draft);
                                let name = dsmon_core::accounts::next_name(&state.draft, &chosen);
                                state
                                    .draft
                                    .accounts
                                    .push(dsmon_core::config::AccountConfig {
                                        id: id.clone(),
                                        platform: chosen.clone(),
                                        name,
                                        billing_day: None,
                                        show_in_widget: true,
                                        alert_enabled: true,
                                        alert_threshold: 0.0,
                                        monthly_budget: 0.0,
                                    });
                                if let Some(secret) = secret {
                                    state.keys.insert(id.clone(), secret);
                                    if codearts {
                                        state.codearts_keys.insert(id, (ak, sk));
                                    }
                                }
                                state.add_notice = None;
                                state.new_key.clear();
                                state.new_ak.clear();
                                state.new_sk.clear();
                            }
                        }
                    }
                });
            });
        });

    if let Some(notice) = &state.add_notice {
        ui.label(RichText::new(notice).color(palette.destructive).size(12.0));
    }
    state.new_platforms.insert(heading.to_owned(), chosen);
}

fn general_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    state: &mut State,
    preview: &mut bool,
    action: &mut Option<Action>,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.label(
            RichText::new(view.text("group_general"))
                .size(15.0)
                .color(palette.text_primary)
                .strong(),
        );
        ui.add_space(6.0);

        row(ui, palette, view.text("interval_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.interval_minutes)
                    .range(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES)
                    .speed(0.5),
            );
        });

        row(ui, palette, view.text("language_label"), |ui| {
            egui::ComboBox::from_id_salt("ui-language")
                .selected_text(&state.draft.ui_language)
                .show_ui(ui, |ui| {
                    for language in LANGUAGES {
                        ui.selectable_value(
                            &mut state.draft.ui_language,
                            language.to_owned(),
                            language,
                        );
                    }
                });
        });

        row(ui, palette, view.text("theme_label"), |ui| {
            let mut changed = false;
            egui::ComboBox::from_id_salt("theme-style")
                .selected_text(view.text(Style::from_config(&state.draft.theme).label_key()))
                .show_ui(ui, |ui| {
                    for style in Style::ALL {
                        if ui
                            .selectable_value(
                                &mut state.draft.theme,
                                style.as_config().to_owned(),
                                view.text(style.label_key()),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    }
                });
            *preview |= changed;
        });

        ui.separator();
        ui.add_space(4.0);
        if ui
            .checkbox(&mut state.draft.auto_start, view.text("auto_start"))
            .changed()
        {
            *action = Some(Action::AutoStart(state.draft.auto_start));
        }
        if let Some(notice) = &state.general_notice {
            ui.label(
                RichText::new(notice)
                    .color(palette.text_secondary)
                    .size(11.5),
            );
        }
        ui.add_space(4.0);
        ui.checkbox(&mut state.draft.proxy_enabled, view.text("proxy_enable"));
        ui.add_enabled(
            state.draft.proxy_enabled,
            egui::TextEdit::singleline(&mut state.draft.http_proxy)
                .hint_text(view.text("proxy_placeholder"))
                .desired_width(ui.available_width()),
        );
    });
}

fn alerts_card(ui: &mut egui::Ui, view: &View<'_>, state: &mut State) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.label(
            RichText::new(view.text("group_query"))
                .size(15.0)
                .color(palette.text_primary)
                .strong(),
        );
        ui.add_space(6.0);

        row(ui, palette, view.text("threshold_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.threshold_yuan)
                    .range(0.0..=MAX_THRESHOLD_YUAN)
                    .speed(0.1),
            );
        });

        row(ui, palette, view.text("threshold_package_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.threshold_package_percent)
                    .range(0.0..=MAX_LINE_PERCENT)
                    .speed(1.0),
            );
        });

        row(ui, palette, view.text("alert_mode_label"), |ui| {
            let selected = alert_mode_label(view, &state.draft.alert_mode);
            egui::ComboBox::from_id_salt("alert-mode")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for mode in ALERT_MODES {
                        ui.selectable_value(
                            &mut state.draft.alert_mode,
                            mode.to_owned(),
                            alert_mode_label(view, mode),
                        );
                    }
                });
        });

        row(ui, palette, view.text("brisk_threshold_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.brisk_threshold_yuan)
                    .range(0.0..=MAX_THRESHOLD_YUAN)
                    .speed(0.1),
            );
        });

        row(ui, palette, view.text("brisk_package_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.brisk_package_percent)
                    .range(0.0..=MAX_LINE_PERCENT)
                    .speed(1.0),
            );
        });

        ui.separator();
        ui.add_space(4.0);
        ui.checkbox(
            &mut state.draft.api_alert_enabled,
            view.text("api_alert_label"),
        );
        ui.checkbox(
            &mut state.draft.peak_alert_enabled,
            view.text("peak_alert_label"),
        );
        ui.checkbox(
            &mut state.draft.quota_alert_enabled,
            view.text("quota_alert_label"),
        );
        ui.checkbox(
            &mut state.draft.update_check_enabled,
            view.text("update_check_label"),
        );

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut state.draft.quiet_hours_enabled,
                view.text("quiet_hours_label"),
            );
            if state.draft.quiet_hours_enabled {
                ui.add(egui::DragValue::new(&mut state.draft.quiet_hours_start).range(0..=23))
                    .on_hover_text(view.text("quiet_hours_start"));
                ui.label(RichText::new("-").color(palette.text_secondary));
                ui.add(egui::DragValue::new(&mut state.draft.quiet_hours_end).range(0..=23))
                    .on_hover_text(view.text("quiet_hours_end"));
            }
        });
    });
}

fn data_card(ui: &mut egui::Ui, view: &View<'_>, state: &mut State, action: &mut Option<Action>) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.label(
            RichText::new(view.text("group_data"))
                .size(15.0)
                .color(palette.text_primary)
                .strong(),
        );
        ui.add_space(6.0);

        row(ui, palette, view.text("retention_label"), |ui| {
            ui.add(
                egui::DragValue::new(&mut state.draft.retention_days)
                    .range(MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS)
                    .speed(1.0),
            );
        });

        ui.label(
            RichText::new(view.text("export_path_label"))
                .size(12.5)
                .color(palette.text_primary),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.draft.export_path)
                .hint_text("~")
                .desired_width(ui.available_width()),
        );
        ui.add_space(6.0);

        row(ui, palette, view.text("db_size_label"), |ui| {
            let clear_label = crate::i18n::clear_button(view.lang, state.draft.retention_days);
            if icons::compact_button(ui, palette, Icon::Trash, &clear_label, ButtonTone::Danger)
                .clicked()
            {
                *action = Some(Action::ClearOldData);
            }
            ui.label(
                RichText::new(dsmon_core::storage::format_size(
                    dsmon_core::storage::database_size(),
                ))
                .color(palette.text_primary),
            );
        });

        ui.separator();
        ui.add_space(4.0);
        ui.label(
            RichText::new(view.text("import_hint"))
                .color(palette.text_secondary)
                .size(11.5),
        );
        ui.add_space(4.0);
        if icons::labeled_button(
            ui,
            palette,
            Icon::Import,
            view.text("import_legacy"),
            ButtonTone::Secondary,
        )
        .clicked()
        {
            *action = Some(Action::ImportLegacy);
        }

        if let Some(notice) = &state.data_notice {
            ui.add_space(6.0);
            ui.label(
                RichText::new(notice)
                    .color(palette.text_secondary)
                    .size(11.5),
            );
        }
    });
}

fn backup_card(ui: &mut egui::Ui, view: &View<'_>, state: &mut State, action: &mut Option<Action>) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.label(
            RichText::new(view.text("backup_now"))
                .size(15.0)
                .color(palette.text_primary)
                .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if icons::labeled_button(
                ui,
                palette,
                Icon::Backup,
                view.text("backup_now"),
                ButtonTone::Primary,
            )
            .clicked()
            {
                *action = Some(Action::BackupNow);
            }
            ui.label(
                RichText::new(view.text("backup_hint"))
                    .color(palette.text_secondary)
                    .size(11.5),
            );
        });

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        ui.label(
            RichText::new(view.text("restore_hint"))
                .size(12.5)
                .color(palette.text_primary),
        );
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 96.0).max(120.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.restore_path)
                    .hint_text(view.text("restore_hint"))
                    .desired_width(input_w),
            );
            if icons::labeled_button(
                ui,
                palette,
                Icon::Restore,
                view.text("restore_now"),
                ButtonTone::Secondary,
            )
            .clicked()
                && !state.restore_path.trim().is_empty()
            {
                *action = Some(Action::RestoreFrom(state.restore_path.trim().to_owned()));
            }
        });
    });
}

fn about_card(
    ui: &mut egui::Ui,
    view: &View<'_>,
    newer_version: Option<&str>,
    action: &mut Option<Action>,
) {
    let palette = view.palette;

    card(ui, palette, |ui| {
        ui.label(
            RichText::new(view.text("group_about"))
                .size(15.0)
                .color(palette.text_primary)
                .strong(),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(dsmon_core::APP_NAME)
                    .size(13.0)
                    .color(palette.text_primary)
                    .strong(),
            );
            badge(
                ui,
                &format!("v{}", dsmon_core::VERSION),
                palette.text_secondary,
                palette.bg_input,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::compact_button(
                    ui,
                    palette,
                    Icon::ExternalLink,
                    view.text("releases_button"),
                    ButtonTone::Secondary,
                )
                .on_hover_text(RELEASES_URL)
                .clicked()
                {
                    *action = Some(Action::OpenUrl(RELEASES_URL));
                }
            });
        });

        if let Some(latest) = newer_version {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{} v{latest}", view.text("update_available_label")))
                    .color(palette.warning)
                    .size(12.0),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(
        id: &str,
        platform: &str,
        show_in_widget: bool,
    ) -> dsmon_core::config::AccountConfig {
        dsmon_core::config::AccountConfig {
            id: id.to_owned(),
            platform: platform.to_owned(),
            name: id.to_owned(),
            billing_day: None,
            show_in_widget,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        }
    }

    #[test]
    fn apply_widget_order_keeps_hidden_valid_accounts() {
        let mut draft = AppConfig {
            accounts: vec![
                account("a", "deepseek", true),
                account("b", "opencode_go", false),
                account("c", "codearts", true),
            ],
            widget_order: vec![
                "a".to_owned(),
                "b".to_owned(),
                "deleted".to_owned(),
                "c".to_owned(),
            ],
            ..AppConfig::default()
        };
        apply_widget_order(&mut draft, &["c".to_owned(), "a".to_owned()]);
        assert_eq!(
            draft.widget_order,
            vec!["c".to_owned(), "a".to_owned(), "b".to_owned()]
        );
    }
}
