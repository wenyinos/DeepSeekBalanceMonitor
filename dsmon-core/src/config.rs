//! Application configuration, stored as `config.json` next to the history.
//!
//! The field set follows the previous Rust builds minus the entries that only
//! existed for the removed CLI (`language`, `api_key`) and the pass-through bag
//! that swallowed unknown keys. New fields cover the widget and window state.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::paths;

/// Makes every temporary configuration file's name unique within its process,
/// so a slow write and a second one never share a path.
static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Alert policy for a low balance.
pub const ALERT_MODES: [&str; 3] = ["never", "always", "once"];
/// Tray icon colour presets.
pub const THEMES: [&str; 6] = [
    "default",
    "contrast",
    "bright",
    "dark_mode",
    "mono",
    "custom",
];
/// Interface schemes.
pub const UI_THEMES: [&str; 3] = ["system", "light", "dark"];
/// Interface languages.
pub const LANGUAGES: [&str; 2] = ["zh", "en"];
/// Widget sizes.
pub const WIDGET_SIZES: [&str; 2] = ["compact", "standard"];

pub const MIN_INTERVAL_MINUTES: u64 = 1;
pub const MAX_INTERVAL_MINUTES: u64 = 1440;
pub const MAX_THRESHOLD_YUAN: f64 = 10_000.0;
/// Ceiling for the percent-based alert lines (a share cannot exceed 100).
pub const MAX_LINE_PERCENT: f64 = 100.0;
pub const MIN_RETENTION_DAYS: u64 = 1;
pub const MAX_RETENTION_DAYS: u64 = 3650;
/// Billing days are capped at 28 so every month has the date.
/// Highest billing day a month can be said to have; shorter months fall back
/// to their last day.
pub const MAX_BILLING_DAY: u8 = 31;
/// The four opacity levels the widget's title-bar button cycles through.
///
/// The button draws the step it is on rather than a percentage, so the steps
/// have to be far enough apart to be told apart at icon size — hence a fixed
/// list and not a continuous value. The lowest step has to be in
/// [`MIN_WIDGET_OPACITY`] or writing it back would be clamped away.
pub const WIDGET_OPACITY_LEVELS: [f32; 4] = [0.25, 0.50, 0.75, 0.90];
pub const MIN_WIDGET_WIDTH: f32 = 280.0;
pub const MAX_WIDGET_WIDTH: f32 = 2000.0;
pub const MIN_WIDGET_HEIGHT: f32 = 240.0;
pub const MAX_WIDGET_HEIGHT: f32 = 2000.0;
pub const MIN_WIDGET_OPACITY: f32 = 0.25;
pub const MAX_WIDGET_OPACITY: f32 = 0.90;

/// The level closest to `value`, ties going to the lower one.
pub fn widget_opacity_level(value: f32) -> f32 {
    WIDGET_OPACITY_LEVELS
        .iter()
        .copied()
        .min_by(|left, right| {
            (left - value)
                .abs()
                .partial_cmp(&(right - value).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(MAX_WIDGET_OPACITY)
}

/// One API key's account. The `id` is also the name its secret is stored under
/// in `secure_settings`; the first account for a platform keeps the platform
/// key itself, which is what older single-key builds stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountConfig {
    pub id: String,
    pub platform: String,
    #[serde(default)]
    pub name: String,
    /// Overrides the plan-wide billing day when the provider needs one.
    #[serde(default)]
    pub billing_day: Option<u8>,
    /// Whether the desktop widget draws this account. It still polls when
    /// false; the filter is about the panel, not about the reading.
    #[serde(default = "default_true")]
    pub show_in_widget: bool,
    /// Whether this account takes part in alerts.
    #[serde(default = "default_true")]
    pub alert_enabled: bool,
    /// The account's own line: a balance amount for a pay-as-you-go account,
    /// percentage points remaining for a package. Zero falls back to the
    /// global line where one exists.
    #[serde(default)]
    pub alert_threshold: f64,
    /// A monthly spending cap in the account's currency. Zero is off.
    #[serde(default)]
    pub monthly_budget: f64,
}

impl AccountConfig {
    /// What the account is called in the interface.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            crate::catalog::find(&self.platform)
                .map(|meta| meta.display_name.to_owned())
                .unwrap_or_else(|| self.platform.clone())
        } else {
            self.name.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_interval")]
    pub interval_minutes: u64,
    #[serde(default = "default_threshold")]
    pub threshold_yuan: f64,
    /// The line for a package plan's remaining share, in percent: below it
    /// the icon turns low. Ten, as the earlier build had it.
    #[serde(default = "default_threshold_package_percent")]
    pub threshold_package_percent: f64,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    #[serde(default)]
    pub auto_start: bool,
    /// One entry per API key. Empty in configurations written before accounts
    /// existed; `accounts::ensure` fills it from the stored keys on first start.
    #[serde(default)]
    pub accounts: Vec<AccountConfig>,
    #[serde(default = "default_alert_mode")]
    pub alert_mode: String,
    #[serde(default = "default_api_alert_enabled")]
    pub api_alert_enabled: bool,
    /// Spending in one day that is worth a notification, in the account's own
    /// currency. Zero turns the alert off, which is how it ships: the line is
    /// a figure each user has to pick for themselves.
    #[serde(default)]
    pub brisk_threshold_yuan: f64,
    /// The package counterpart: percentage points of a plan's window spent in
    /// one day. Zero turns it off, which is how it ships.
    #[serde(default)]
    pub brisk_package_percent: f64,
    /// Whether DeepSeek's off-peak discount starting and ending is announced.
    /// Ships off, as the earlier build had it.
    #[serde(default)]
    pub peak_alert_enabled: bool,
    /// Whether a plan's window being spent faster than its clock is announced.
    #[serde(default = "default_true")]
    pub quota_alert_enabled: bool,
    /// Whether the release page is asked, once a day, for a newer version.
    #[serde(default = "default_true")]
    pub update_check_enabled: bool,
    #[serde(default = "default_retention_days")]
    pub retention_days: u64,
    #[serde(default)]
    pub export_path: String,
    #[serde(default)]
    pub http_proxy: String,
    #[serde(default)]
    pub proxy_enabled: bool,

    #[serde(default = "default_ui_theme")]
    pub ui_theme: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub icon_colors: BTreeMap<String, String>,
    #[serde(default)]
    pub icon_stroke: bool,

    #[serde(default)]
    pub widget_enabled: bool,
    #[serde(default = "default_widget_size")]
    pub widget_size: String,
    #[serde(default = "default_widget_opacity")]
    pub widget_opacity: f32,
    #[serde(default = "default_true")]
    pub widget_always_on_top: bool,
    #[serde(default = "default_true")]
    pub widget_show_trend: bool,
    /// Whether the desktop widget asks the session to start it, the way
    /// `auto_start` does for the application. The two entries are separate: the
    /// widget can come up at login on its own — saying so when the application
    /// is not running — or wait to be started by the application.
    #[serde(default = "default_true")]
    pub widget_auto_start: bool,
    #[serde(default)]
    pub widget_pos: Option<[f32; 2]>,
    /// Platforms whose group is folded in the widget. Kept here so a panel
    /// that was tidied once stays tidied.
    #[serde(default)]
    pub widget_collapsed_platforms: Vec<String>,
    /// Custom top-to-bottom account id order for the desktop widget.
    /// Unlisted accounts follow their order in `accounts`.
    #[serde(default)]
    pub widget_order: Vec<String>,

    /// Suppress non-critical notifications during these hours. The window
    /// wraps midnight when `start > end`.
    #[serde(default)]
    pub quiet_hours_enabled: bool,
    #[serde(default = "default_quiet_start")]
    pub quiet_hours_start: u8,
    #[serde(default = "default_quiet_end")]
    pub quiet_hours_end: u8,

    /// Day of the month Command Code renews on, 1-28. Its API reports no
    /// period end, unlike OpenCode Go, so the cycle is taken from here.
    #[serde(default = "default_billing_day")]
    pub billing_day_command_code: u8,

    /// Left over from the interface this project used to have: nothing reads
    /// it now, and the widget has its own size field below.
    #[serde(default)]
    pub window_size: Option<[f32; 2]>,
    /// The widget's own size, written when the user drags its edge. Kept apart
    /// from `window_size` because that one carries the previous build's window
    /// geometry, which has nothing to do with the widget.
    #[serde(default)]
    pub widget_window_size: Option<[f32; 2]>,
    #[serde(default)]
    pub window_pos: Option<[f32; 2]>,

    /// Set once the "still running in the tray" notice has been shown.
    #[serde(default)]
    pub tray_hint_shown: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            interval_minutes: default_interval(),
            threshold_yuan: default_threshold(),
            threshold_package_percent: default_threshold_package_percent(),
            ui_language: default_ui_language(),
            auto_start: false,
            accounts: Vec::new(),
            alert_mode: default_alert_mode(),
            api_alert_enabled: default_api_alert_enabled(),
            brisk_threshold_yuan: 0.0,
            brisk_package_percent: 0.0,
            peak_alert_enabled: false,
            quota_alert_enabled: true,
            update_check_enabled: true,
            retention_days: default_retention_days(),
            export_path: String::new(),
            http_proxy: String::new(),
            proxy_enabled: false,
            ui_theme: default_ui_theme(),
            theme: default_theme(),
            icon_colors: BTreeMap::new(),
            icon_stroke: false,
            widget_enabled: false,
            widget_size: default_widget_size(),
            widget_opacity: default_widget_opacity(),
            widget_always_on_top: true,
            widget_show_trend: true,
            widget_auto_start: true,
            widget_pos: None,
            widget_collapsed_platforms: Vec::new(),
            widget_order: Vec::new(),
            quiet_hours_enabled: false,
            quiet_hours_start: default_quiet_start(),
            quiet_hours_end: default_quiet_end(),
            billing_day_command_code: default_billing_day(),
            window_size: None,
            widget_window_size: None,
            window_pos: None,
            tray_hint_shown: false,
        }
    }
}

fn default_interval() -> u64 {
    10
}

fn default_threshold() -> f64 {
    1.0
}

fn default_threshold_package_percent() -> f64 {
    10.0
}

fn default_ui_language() -> String {
    "zh".to_owned()
}

fn default_alert_mode() -> String {
    "once".to_owned()
}

fn default_api_alert_enabled() -> bool {
    true
}

fn default_retention_days() -> u64 {
    30
}

fn default_ui_theme() -> String {
    "system".to_owned()
}

fn default_theme() -> String {
    "default".to_owned()
}

fn default_quiet_start() -> u8 {
    23
}

fn default_quiet_end() -> u8 {
    8
}

fn default_billing_day() -> u8 {
    1
}

fn default_widget_size() -> String {
    "standard".to_owned()
}

fn default_widget_opacity() -> f32 {
    0.9
}

fn default_true() -> bool {
    true
}

impl AppConfig {
    /// Reads the configuration, keeping only `NotFound` as "no file yet".
    ///
    /// Any other I/O failure is logged and returned as an error, so a writer
    /// that reads before modifying never mistakes an unreadable file for an
    /// empty one and overwrites the user's settings. [`Self::load`] stays the
    /// forgiving reader for the rest of the program.
    pub fn try_load() -> Result<Self, String> {
        let path = paths::config_file();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => {
                let message = format!(
                    "The configuration {} could not be read: {error}",
                    path.display()
                );
                let _ = crate::storage::log_line(&message);
                return Err(message);
            }
        };

        match serde_json::from_str::<Self>(&text) {
            Ok(mut config) => {
                config.normalize();
                Ok(config)
            }
            Err(_) => {
                let mut backup = path.clone();
                backup.set_extension("json.corrupt");
                let _ = std::fs::rename(&path, &backup);
                Ok(Self::default())
            }
        }
    }

    /// Reads the configuration.
    ///
    /// A missing file yields the defaults. A file that fails to parse is
    /// renamed to `config.json.corrupt` first, so the broken content is
    /// preserved for the user instead of being silently overwritten.
    pub fn load() -> Self {
        Self::try_load().unwrap_or_default()
    }

    /// Writes the configuration as the application.
    ///
    /// The widget's own runtime fields are taken from the file on disk rather
    /// than from this copy: the two programs share the file, and the widget's
    /// position, size, pin and collapse state must not be rolled back by a
    /// settings save that happened before the widget wrote them.
    ///
    /// The widget process still calls `save()` today; it is recognised by its
    /// executable name and routed to [`Self::save_from_widget`] so its own
    /// writes keep working without changing every call site.
    pub fn save(&self) -> Result<(), String> {
        if running_as_widget() {
            return self.save_from_widget();
        }
        let mut merged = Self::try_load()?;
        merged.overlay_application_from(self);
        merged.normalize();
        write_config(&merged)
    }

    /// Writes the configuration as the desktop widget.
    ///
    /// Only the fields the widget owns are taken from this copy. Everything
    /// the application owns — accounts, thresholds, theme, language, the
    /// enable switch — comes from the file on disk, so the widget's own view
    /// of the configuration can never overwrite an edit made in the main
    /// window.
    pub fn save_from_widget(&self) -> Result<(), String> {
        let mut merged = Self::try_load()?;
        merged.overlay_widget_from(self);
        merged.normalize();
        write_config(&merged)
    }

    /// Field ownership for the cross-process read-modify-write merge:
    ///
    /// Application-owned: `interval_minutes`, `threshold_yuan`,
    /// `threshold_package_percent`, `ui_language`, `auto_start`, `accounts`,
    /// `alert_mode`, `api_alert_enabled`, `brisk_threshold_yuan`,
    /// `brisk_package_percent`, `peak_alert_enabled`, `quota_alert_enabled`,
    /// `update_check_enabled`, `retention_days`, `export_path`, `http_proxy`,
    /// `proxy_enabled`, `theme`, `icon_colors`, `icon_stroke`,
    /// `quiet_hours_enabled`, `quiet_hours_start`, `quiet_hours_end`,
    /// `billing_day_command_code`, `widget_order`, `window_size`, `window_pos`,
    /// `tray_hint_shown`.
    ///
    /// Widget-owned runtime state (kept from disk by an application save):
    /// `widget_pos`, `widget_window_size`, `widget_always_on_top`,
    /// `widget_collapsed_platforms`, `widget_size`, `widget_opacity`,
    /// `widget_show_trend`, `widget_auto_start`.
    ///
    /// Shared, latest write wins: `widget_enabled` (the application's tray
    /// toggle and the widget's close button both write it) and `ui_theme` (the
    /// application's scheme switch and the widget's theme button both write
    /// it).
    fn overlay_application_from(&mut self, source: &Self) {
        self.interval_minutes = source.interval_minutes;
        self.threshold_yuan = source.threshold_yuan;
        self.threshold_package_percent = source.threshold_package_percent;
        self.ui_language = source.ui_language.clone();
        self.auto_start = source.auto_start;
        self.accounts = source.accounts.clone();
        self.alert_mode = source.alert_mode.clone();
        self.api_alert_enabled = source.api_alert_enabled;
        self.brisk_threshold_yuan = source.brisk_threshold_yuan;
        self.brisk_package_percent = source.brisk_package_percent;
        self.peak_alert_enabled = source.peak_alert_enabled;
        self.quota_alert_enabled = source.quota_alert_enabled;
        self.update_check_enabled = source.update_check_enabled;
        self.retention_days = source.retention_days;
        self.export_path = source.export_path.clone();
        self.http_proxy = source.http_proxy.clone();
        self.proxy_enabled = source.proxy_enabled;
        self.ui_theme = source.ui_theme.clone();
        self.theme = source.theme.clone();
        self.icon_colors = source.icon_colors.clone();
        self.icon_stroke = source.icon_stroke;
        self.widget_enabled = source.widget_enabled;
        self.widget_size = source.widget_size.clone();
        self.widget_opacity = source.widget_opacity;
        self.widget_show_trend = source.widget_show_trend;
        self.widget_auto_start = source.widget_auto_start;
        self.widget_order = source.widget_order.clone();
        self.quiet_hours_enabled = source.quiet_hours_enabled;
        self.quiet_hours_start = source.quiet_hours_start;
        self.quiet_hours_end = source.quiet_hours_end;
        self.billing_day_command_code = source.billing_day_command_code;
        self.window_size = source.window_size;
        self.window_pos = source.window_pos;
        self.tray_hint_shown = source.tray_hint_shown;
    }

    /// The widget's half of the merge; see [`Self::overlay_application_from`].
    ///
    /// `ui_theme` and `widget_enabled` are the two fields both programs write
    /// (the widget's theme button and close button); everything else here is
    /// the widget's own runtime state.
    fn overlay_widget_from(&mut self, source: &Self) {
        self.ui_theme = source.ui_theme.clone();
        self.widget_enabled = source.widget_enabled;
        self.widget_opacity = source.widget_opacity;
        self.widget_always_on_top = source.widget_always_on_top;
        self.widget_pos = source.widget_pos;
        self.widget_collapsed_platforms = source.widget_collapsed_platforms.clone();
        self.widget_window_size = source.widget_window_size;
    }

    /// Clamps numeric fields into range and replaces unknown enum values with
    /// their defaults. Anything the file got wrong stays usable.
    pub fn normalize(&mut self) {
        self.interval_minutes = self
            .interval_minutes
            .clamp(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES);
        if !self.threshold_yuan.is_finite() || self.threshold_yuan < 0.0 {
            self.threshold_yuan = 0.0;
        }
        self.threshold_yuan = self.threshold_yuan.min(MAX_THRESHOLD_YUAN);

        if !self.brisk_threshold_yuan.is_finite() || self.brisk_threshold_yuan < 0.0 {
            self.brisk_threshold_yuan = 0.0;
        }
        self.brisk_threshold_yuan = self.brisk_threshold_yuan.min(MAX_THRESHOLD_YUAN);

        if !self.threshold_package_percent.is_finite() || self.threshold_package_percent < 0.0 {
            self.threshold_package_percent = 0.0;
        }
        self.threshold_package_percent = self.threshold_package_percent.min(MAX_LINE_PERCENT);

        if !self.brisk_package_percent.is_finite() || self.brisk_package_percent < 0.0 {
            self.brisk_package_percent = 0.0;
        }
        self.brisk_package_percent = self.brisk_package_percent.min(MAX_LINE_PERCENT);
        self.retention_days = self
            .retention_days
            .clamp(MIN_RETENTION_DAYS, MAX_RETENTION_DAYS);

        self.widget_pos = self
            .widget_pos
            .filter(|[x, y]| x.is_finite() && y.is_finite());
        self.widget_window_size = self
            .widget_window_size
            .filter(|[width, height]| width.is_finite() && height.is_finite())
            .map(|[width, height]| {
                [
                    width.clamp(MIN_WIDGET_WIDTH, MAX_WIDGET_WIDTH),
                    height.clamp(MIN_WIDGET_HEIGHT, MAX_WIDGET_HEIGHT),
                ]
            });
        self.window_size = self
            .window_size
            .filter(|[width, height]| width.is_finite() && height.is_finite());
        self.window_pos = self
            .window_pos
            .filter(|[x, y]| x.is_finite() && y.is_finite());

        if !self.widget_opacity.is_finite() {
            self.widget_opacity = default_widget_opacity();
        }
        // Clamped and then snapped: the widget's button only offers the four
        // levels, so a value from between them (hand-edited, or left over from
        // when this was a free number) settles on the nearest one instead of
        // staying a state the interface cannot show.
        self.widget_opacity = widget_opacity_level(
            self.widget_opacity
                .clamp(MIN_WIDGET_OPACITY, MAX_WIDGET_OPACITY),
        );

        if !ALERT_MODES.contains(&self.alert_mode.as_str()) {
            self.alert_mode = default_alert_mode();
        }
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = default_theme();
        }
        if !UI_THEMES.contains(&self.ui_theme.as_str()) {
            self.ui_theme = default_ui_theme();
        }
        if !LANGUAGES.contains(&self.ui_language.as_str()) {
            self.ui_language = default_ui_language();
        }
        if !WIDGET_SIZES.contains(&self.widget_size.as_str()) {
            self.widget_size = default_widget_size();
        }
        self.billing_day_command_code = self.billing_day_command_code.clamp(1, MAX_BILLING_DAY);
        self.quiet_hours_start = self.quiet_hours_start.min(23);
        self.quiet_hours_end = self.quiet_hours_end.min(23);

        for account in &mut self.accounts {
            if let Some(day) = account.billing_day.as_mut() {
                *day = (*day).clamp(1, MAX_BILLING_DAY);
            }
            let ceiling = match crate::catalog::find(&account.platform) {
                Some(meta) if meta.mode == crate::catalog::Mode::Package => MAX_LINE_PERCENT,
                _ => MAX_THRESHOLD_YUAN,
            };
            if !account.alert_threshold.is_finite() || account.alert_threshold < 0.0 {
                account.alert_threshold = 0.0;
            }
            account.alert_threshold = account.alert_threshold.min(ceiling);
            if !account.monthly_budget.is_finite() || account.monthly_budget < 0.0 {
                account.monthly_budget = 0.0;
            }
        }

        let valid_ids: std::collections::BTreeSet<&str> = self
            .accounts
            .iter()
            .map(|account| account.id.as_str())
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        self.widget_order
            .retain(|id| valid_ids.contains(id.as_str()) && seen.insert(id.clone()));
    }
}

/// Whether this process is the desktop widget.
///
/// The two binaries have fixed names (`dsmon2` and `dsmon2-widget`), so the
/// widget is recognised by its executable's stem. Anything that cannot be told
/// apart is treated as the application.
fn running_as_widget() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.file_stem().map(|stem| stem.to_owned()))
        .and_then(|stem| {
            stem.to_str()
                .map(|stem| stem.eq_ignore_ascii_case("dsmon2-widget"))
        })
        .unwrap_or(false)
}

/// Writes a normalized configuration atomically, beside itself and then into
/// place.
///
/// A rename within one directory is atomic: the file a reader opens is either
/// the old one or the new one, never a partial one. The temporary file carries
/// the process id and a sequence number so two writers never share a path, and
/// is synced before the rename. On Windows a rename can briefly fail while
/// another process reads the target, so it is retried a few times before
/// giving up.
fn write_config(config: &AppConfig) -> Result<(), String> {
    paths::ensure_dir(&paths::config_dir()).map_err(|error| error.to_string())?;

    let text = serde_json::to_string_pretty(config).map_err(|error| error.to_string())?;
    let path = paths::config_file();
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary =
        path.with_file_name(format!("config.json.{}.{sequence}.tmp", std::process::id()));

    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        rename_into_place(&temporary, &path)
    })();

    result.map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("the configuration could not be written: {error}")
    })
}

#[cfg(windows)]
fn rename_into_place(temporary: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    let mut last = match std::fs::rename(temporary, path) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(15));
        match std::fs::rename(temporary, path) {
            Ok(()) => return Ok(()),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(not(windows))]
fn rename_into_place(temporary: &std::path::Path, path: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> AppConfig {
        let mut config: AppConfig = serde_json::from_str(json).expect("config parses");
        config.normalize();
        config
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let config = parse("{}");
        assert_eq!(config, AppConfig::default());
        assert_eq!(config.interval_minutes, 10);
        assert_eq!(config.ui_theme, "system");
        assert!(config.widget_always_on_top);
        assert_eq!(config.threshold_package_percent, 10.0);
        assert_eq!(config.brisk_package_percent, 0.0);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let config = parse(r#"{"language":"fr","api_key":"legacy","nonsense":1}"#);
        assert_eq!(config, AppConfig::default());
    }

    #[test]
    fn values_are_clamped_into_range() {
        let config = parse(
            r#"{"interval_minutes":0,"threshold_yuan":-5,"retention_days":99999,"widget_opacity":3.0}"#,
        );
        assert_eq!(config.interval_minutes, MIN_INTERVAL_MINUTES);
        assert_eq!(config.threshold_yuan, 0.0);
        assert_eq!(config.retention_days, MAX_RETENTION_DAYS);
        assert_eq!(config.widget_opacity, MAX_WIDGET_OPACITY);
    }

    #[test]
    fn unknown_enum_values_fall_back() {
        let config = parse(
            r#"{"alert_mode":"sometimes","theme":"neon","ui_theme":"neon","widget_size":"huge"}"#,
        );
        assert_eq!(config.alert_mode, "once");
        assert_eq!(config.theme, "default");
        assert_eq!(config.ui_theme, "system");
        assert_eq!(config.widget_size, "standard");
    }

    #[test]
    fn round_trips_through_json() {
        let config = AppConfig {
            widget_enabled: true,
            widget_pos: Some([120.0, 80.0]),
            window_size: Some([960.0, 620.0]),
            widget_window_size: Some([380.0, 600.0]),
            ..AppConfig::default()
        };
        let text = serde_json::to_string(&config).unwrap();
        assert_eq!(parse(&text), config);
    }

    #[test]
    fn a_dragged_widget_size_is_kept_within_reach() {
        let config = parse(r#"{"widget_window_size":[20.0, 9000.0]}"#);
        assert_eq!(
            config.widget_window_size,
            Some([MIN_WIDGET_WIDTH, MAX_WIDGET_HEIGHT])
        );
        let config = parse(r#"{"widget_window_size":[400.0,600.0]}"#);
        assert_eq!(config.widget_window_size, Some([400.0, 600.0]));
    }

    #[test]
    fn the_opacity_settles_on_one_of_the_four_levels() {
        assert_eq!(parse(r#"{"widget_opacity":0.9}"#).widget_opacity, 0.90);
        assert_eq!(parse(r#"{"widget_opacity":0.8}"#).widget_opacity, 0.75);
        assert_eq!(parse(r#"{"widget_opacity":0.6}"#).widget_opacity, 0.50);
        assert_eq!(parse(r#"{"widget_opacity":0.1}"#).widget_opacity, 0.25);
        assert_eq!(parse(r#"{"widget_opacity":1.0}"#).widget_opacity, 0.90);
        // Ties go to the lower level, so the boundary between 0.5 and 0.75
        // cannot land on either side depending on the day.
        assert_eq!(parse(r#"{"widget_opacity":0.625}"#).widget_opacity, 0.50);
        assert!(WIDGET_OPACITY_LEVELS.contains(&AppConfig::default().widget_opacity));
        assert!(WIDGET_OPACITY_LEVELS.contains(&MIN_WIDGET_OPACITY));
        assert!(WIDGET_OPACITY_LEVELS.contains(&MAX_WIDGET_OPACITY));
    }

    /// The file a reader opens must always be a whole one. A second reader
    /// exists now (the widget), and it runs into a half-written file often
    /// enough to matter — `load` answers a file that does not parse by moving
    /// it aside, which would throw the settings away.
    #[test]
    fn saving_leaves_a_whole_file_and_no_leftovers() {
        crate::test_support::state_in_a_scratch_directory();
        let dir = paths::config_dir();

        let config = AppConfig {
            interval_minutes: 42,
            widget_opacity: 0.25,
            ..AppConfig::default()
        };
        config.save().expect("the configuration is written");

        assert_eq!(AppConfig::load().interval_minutes, 42);
        assert_eq!(AppConfig::load().widget_opacity, 0.25);

        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("the directory exists")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("config.json.") && name.ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temporary files left behind: {leftovers:?}"
        );

        // The config directory is shared by every test in this process, so it
        // is never removed here (a concurrent test may be using it).
    }

    #[test]
    fn widget_order_is_normalized_and_owned_by_the_application() {
        let mut config = AppConfig {
            accounts: vec![
                AccountConfig {
                    id: "a".to_owned(),
                    platform: "deepseek".to_owned(),
                    name: "A".to_owned(),
                    billing_day: None,
                    show_in_widget: true,
                    alert_enabled: true,
                    alert_threshold: 0.0,
                    monthly_budget: 0.0,
                },
                AccountConfig {
                    id: "b".to_owned(),
                    platform: "opencode_go".to_owned(),
                    name: "B".to_owned(),
                    billing_day: None,
                    show_in_widget: false,
                    alert_enabled: true,
                    alert_threshold: 0.0,
                    monthly_budget: 0.0,
                },
            ],
            widget_order: vec![
                "b".to_owned(),
                "gone".to_owned(),
                "a".to_owned(),
                "b".to_owned(),
            ],
            ..AppConfig::default()
        };
        config.normalize();
        assert_eq!(config.widget_order, vec!["b".to_owned(), "a".to_owned()]);

        let mut disk = config.clone();
        let widget_copy = AppConfig {
            widget_order: vec!["a".to_owned()],
            ..config.clone()
        };
        disk.overlay_widget_from(&widget_copy);
        assert_eq!(disk.widget_order, vec!["b".to_owned(), "a".to_owned()]);

        let app_copy = AppConfig {
            widget_order: vec!["a".to_owned(), "b".to_owned()],
            ..config
        };
        disk.overlay_application_from(&app_copy);
        assert_eq!(disk.widget_order, vec!["a".to_owned(), "b".to_owned()]);
    }
}
