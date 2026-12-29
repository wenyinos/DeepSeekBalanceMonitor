//! Domain types shared by the API clients, the history store and the interface.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One currency's balance as reported by the DeepSeek API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Balance {
    pub total_balance: f64,
    pub granted_balance: f64,
    pub topped_up_balance: f64,
}

/// A single row of the balance history table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub timestamp: String,
    pub currency: String,
    pub total: f64,
    pub topped: f64,
    pub granted: f64,
    pub service_status: String,
}

/// Aggregate over the records of one currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistorySummary {
    pub currency: String,
    pub records: usize,
    pub first_time: String,
    pub last_time: String,
    pub latest_total: f64,
    pub latest_topped: f64,
    pub latest_granted: f64,
    pub min_total: f64,
    pub max_total: f64,
    pub avg_total: f64,
    pub change_total: f64,
}

/// One logged reading of a subscription's monthly allowance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionPoint {
    pub timestamp: String,
    /// Allowance consumed so far in the current cycle.
    pub used: f64,
    /// Size of the monthly pool, derived from the plan's window caps.
    pub cap: f64,
}

impl SubscriptionPoint {
    /// What is left of the monthly pool.
    pub fn remaining(&self) -> f64 {
        (self.cap - self.used).max(0.0)
    }

    /// The reading as a share of its pool, 0-100.
    ///
    /// One scale for both kinds of plan: a provider that reports a share is
    /// recorded out of a hundred, and one that reports money out of its pool,
    /// so the two lines of history compare as percentages either way.
    pub fn percent(&self) -> f64 {
        if self.cap > 0.0 {
            (self.used / self.cap * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        }
    }
}

/// Busy-hour consumption estimate for the preferred currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsumptionRate {
    pub hourly_rate: f64,
    pub busy_hours_left: f64,
    pub currency: String,
}

/// How fast one quota window of one plan is being spent, and where that leads.
///
/// A window resets on a clock rather than on use, so the pace is what the cycle
/// has actually kept — idleness included — and the two figures answer the one
/// question a quota raises: whether the pace spends the window before the clock
/// takes it away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowRate {
    /// Percentage points of the window gained per hour.
    pub percent_per_hour: f64,
    /// Hours until the window is spent at that pace; `None` when nothing in it
    /// is being consumed.
    pub hours_left: Option<f64>,
    /// Seconds until the window resets, as the reading reported it.
    pub reset_in_sec: i64,
}

impl WindowRate {
    /// Percentage points the cycle gains in a day, the figure the cards show.
    pub fn percent_per_day(&self) -> f64 {
        self.percent_per_hour * 24.0
    }

    /// Whether the pace spends the window before it resets.
    pub fn runs_out_first(&self) -> bool {
        match self.hours_left {
            Some(hours) => self.reset_in_sec > 0 && hours < self.reset_in_sec as f64 / 3600.0,
            None => false,
        }
    }
}

/// One quota window of a package plan, whichever plan it belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotaWindow {
    /// Share of the window already used, 0-100.
    pub usage_percent: f64,
    /// Share still available, 0-100.
    pub percent_remaining: f64,
    /// Seconds until the window resets, 0 when the provider does not say.
    pub reset_in_sec: i64,
    /// The pool behind the share, for a provider that reports money rather than
    /// a percentage — Command Code's monthly allowance. The history records
    /// these when they are there, and the share otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<f64>,
}

impl QuotaWindow {
    /// From a share of the window, which is what most providers report.
    pub fn from_percent(usage_percent: f64, reset_in_sec: i64) -> Self {
        let usage_percent = if usage_percent.is_nan() {
            0.0
        } else {
            usage_percent.clamp(0.0, 100.0)
        };
        Self {
            usage_percent,
            percent_remaining: (100.0 - usage_percent).max(0.0),
            reset_in_sec: reset_in_sec.max(0),
            used: None,
            cap: None,
        }
    }

    /// From a pool of money spent out of a total.
    pub fn from_pool(used: f64, cap: f64, reset_in_sec: i64) -> Self {
        let used = if used.is_finite() { used.max(0.0) } else { 0.0 };
        let cap = if cap.is_finite() { cap.max(0.0) } else { 0.0 };
        let used = used.min(cap);
        let usage_percent = if cap > 0.0 {
            (used / cap * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };

        Self {
            usage_percent,
            percent_remaining: (100.0 - usage_percent).max(0.0),
            reset_in_sec: reset_in_sec.max(0),
            used: Some(used),
            cap: Some(cap),
        }
    }

    /// What the history records: the money when the provider deals in it, and
    /// the share out of a hundred otherwise.
    pub fn as_recorded_usage(&self) -> (f64, f64) {
        match (self.used, self.cap) {
            (Some(used), Some(cap)) => (used, cap),
            _ => (self.usage_percent, 100.0),
        }
    }
}

/// A package plan's reading: one entry per window it declares, keyed by the
/// window names the catalog lists for it.
pub type PackageQuota = std::collections::BTreeMap<String, QuotaWindow>;

/// The window a plan is read through when one figure must stand for it:
/// monthly first, then weekly, then the five-hour one — the priority the
/// earlier build used for its day figures and its icon test. CodeArts reports
/// one total credit pool instead, and that is its main window.
pub fn main_window(quota: &PackageQuota) -> Option<&'static str> {
    ["total", "monthly", "monthly_code", "weekly", "5h"]
        .into_iter()
        .find(|window| quota.contains_key(*window))
}

/// Every plan's window paces, keyed by platform and then by window name.
pub type WindowRates = BTreeMap<String, BTreeMap<String, WindowRate>>;

#[derive(Debug, Deserialize)]
pub struct OpenCodeGoApiResponse {
    pub usage: OpenCodeGoApiUsage,
}

#[derive(Debug, Deserialize)]
pub struct OpenCodeGoApiUsage {
    #[serde(default)]
    pub rolling: Option<OpenCodeGoApiWindow>,
    #[serde(default)]
    pub weekly: Option<OpenCodeGoApiWindow>,
    #[serde(default)]
    pub monthly: Option<OpenCodeGoApiWindow>,
}

#[derive(Debug, Deserialize)]
pub struct OpenCodeGoApiWindow {
    #[serde(default, deserialize_with = "deserialize_number")]
    pub percent: f64,
    #[serde(rename = "resetsAt", default)]
    pub resets_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiResponse {
    pub credits: CommandCodeApiCredits,
    #[serde(rename = "windowLimits")]
    pub window_limits: CommandCodeApiLimits,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiCredits {
    #[serde(
        rename = "monthlyCredits",
        default,
        deserialize_with = "deserialize_optional_number"
    )]
    pub monthly_credits: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiLimits {
    #[serde(rename = "fiveHour", default)]
    pub five_hour: Option<CommandCodeApiWindow>,
    #[serde(default)]
    pub weekly: Option<CommandCodeApiWindow>,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiWindow {
    #[serde(default, deserialize_with = "deserialize_number")]
    pub used: f64,
    #[serde(default, deserialize_with = "deserialize_number")]
    pub cap: f64,
    #[serde(
        rename = "resetAt",
        default,
        deserialize_with = "deserialize_optional_number"
    )]
    pub reset_at: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiWhoami {
    pub org: Option<CommandCodeApiOrg>,
}

#[derive(Debug, Deserialize)]
pub struct CommandCodeApiOrg {
    #[serde(default)]
    pub id: Option<String>,
}

/// Response of the DeepSeek balance endpoint.
#[derive(Debug, Deserialize)]
pub struct ApiResponse {
    #[serde(default)]
    pub balance_infos: Vec<ApiBalanceInfo>,
}

#[derive(Debug, Deserialize)]
pub struct ApiBalanceInfo {
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub total_balance: String,
    #[serde(default)]
    pub granted_balance: String,
    #[serde(default)]
    pub topped_up_balance: String,
}

fn default_currency() -> String {
    "CNY".to_owned()
}

/// Accepts either a JSON number or a numeric string.
pub fn deserialize_number<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Number(number) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or_else(|| D::Error::custom("expected finite numeric value")),
        serde_json::Value::String(text) => {
            let value = text
                .trim()
                .parse::<f64>()
                .map_err(|_| D::Error::custom("expected numeric string"))?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(D::Error::custom("expected finite numeric string"))
            }
        }
        other => Err(D::Error::custom(format!(
            "expected number or numeric string, got {other}"
        ))),
    }
}

/// Like [`deserialize_number`], but tolerates null.
pub fn deserialize_optional_number<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Number(number) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .map(Some)
            .ok_or_else(|| D::Error::custom("expected finite numeric value")),
        serde_json::Value::String(text) => {
            let value = text
                .trim()
                .parse::<f64>()
                .map_err(|_| D::Error::custom("expected numeric string"))?;
            if value.is_finite() {
                Ok(Some(value))
            } else {
                Err(D::Error::custom("expected finite numeric string"))
            }
        }
        other => Err(D::Error::custom(format!(
            "expected number or numeric string, got {other}"
        ))),
    }
}

/// Balances keyed by currency code.
pub type Balances = BTreeMap<String, Balance>;

/// The balance to show by default: CNY when present, otherwise the first one.
pub fn preferred_balance(balances: &Balances) -> Option<(&String, &Balance)> {
    balances
        .get_key_value("CNY")
        .or_else(|| balances.iter().next())
}

/// Whether the preferred balance sits below the alert threshold.
pub fn is_low_balance(balances: &Balances, threshold: f64) -> bool {
    preferred_balance(balances)
        .map(|(_, balance)| balance.total_balance < threshold)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numeric_strings_and_numbers_alike() {
        let payload = r#"{
            "credits": { "monthlyCredits": "150" },
            "windowLimits": {
                "fiveHour": { "used": 12, "cap": "80", "resetAt": 1767225600000.0 },
                "weekly":   { "used": "3.5", "cap": 40 }
            }
        }"#;
        let parsed: CommandCodeApiResponse = serde_json::from_str(payload).unwrap();
        assert_eq!(parsed.credits.monthly_credits, Some(150.0));
        let five_hour = parsed.window_limits.five_hour.unwrap();
        assert_eq!(five_hour.used, 12.0);
        assert_eq!(five_hour.cap, 80.0);
        assert_eq!(five_hour.reset_at, Some(1_767_225_600_000.0));
        let weekly = parsed.window_limits.weekly.unwrap();
        assert_eq!(weekly.used, 3.5);
        assert_eq!(weekly.reset_at, None);
    }

    #[test]
    fn parses_opencode_go_windows() {
        let payload = r#"{
            "usage": {
                "rolling": { "percent": 42.5, "resetsAt": "2026-01-01T00:00:00Z" },
                "weekly":  { "percent": "10" },
                "monthly": null
            }
        }"#;
        let parsed: OpenCodeGoApiResponse = serde_json::from_str(payload).unwrap();
        assert_eq!(parsed.usage.rolling.as_ref().unwrap().percent, 42.5);
        assert_eq!(parsed.usage.weekly.as_ref().unwrap().percent, 10.0);
        assert!(parsed.usage.monthly.is_none());
    }

    #[test]
    fn reads_deepseek_balances_from_strings() {
        let payload = r#"{
            "balance_infos": [
                { "currency": "CNY", "total_balance": "12.34", "granted_balance": "1.00", "topped_up_balance": "11.34" }
            ]
        }"#;
        let parsed: ApiResponse = serde_json::from_str(payload).unwrap();
        let info = &parsed.balance_infos[0];
        assert_eq!(info.currency, "CNY");
        assert_eq!(info.total_balance.parse::<f64>().unwrap(), 12.34);
    }

    #[test]
    fn trims_numeric_strings_and_rejects_non_finite_values() {
        let payload = r#"{"credits":{"monthlyCredits":" 150.5 "},"windowLimits":{}}"#;
        let parsed: CommandCodeApiResponse = serde_json::from_str(payload).unwrap();
        assert_eq!(parsed.credits.monthly_credits, Some(150.5));

        for text in ["NaN", "inf", "-inf", "Infinity", "1e999"] {
            let payload =
                format!(r#"{{"credits":{{"monthlyCredits":"{text}"}},"windowLimits":{{}}}}"#);
            assert!(
                serde_json::from_str::<CommandCodeApiResponse>(&payload).is_err(),
                "{text} must be rejected"
            );
        }
    }

    #[test]
    fn quota_windows_guard_non_finite_and_negative_inputs() {
        let percent = QuotaWindow::from_percent(f64::NAN, -5);
        assert_eq!(percent.usage_percent, 0.0);
        assert_eq!(percent.percent_remaining, 100.0);
        assert_eq!(percent.reset_in_sec, 0);

        let infinite = QuotaWindow::from_percent(f64::INFINITY, 10);
        assert_eq!(infinite.usage_percent, 100.0);
        assert_eq!(infinite.percent_remaining, 0.0);

        let pool = QuotaWindow::from_pool(f64::NAN, f64::INFINITY, -1);
        assert_eq!(pool.usage_percent, 0.0);
        assert_eq!(pool.used, Some(0.0));
        assert_eq!(pool.cap, Some(0.0));
        assert_eq!(pool.reset_in_sec, 0);

        let overused = QuotaWindow::from_pool(-10.0, 5.0, -2);
        assert_eq!(overused.usage_percent, 0.0);
        assert_eq!(overused.used, Some(0.0));
        assert_eq!(overused.cap, Some(5.0));
        assert_eq!(overused.reset_in_sec, 0);
    }
}
