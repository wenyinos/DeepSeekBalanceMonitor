//! OpenCode Go usage endpoint.
//!
//! The Console's own Go page reads exact meters from
//! `console/api/go/status`; the public `/zen/go/v1/usage` endpoint only reports
//! floored integer percentages. The Console endpoint is tried first and a
//! failure falls back to the public endpoint unchanged.

use std::time::Duration;

use chrono::{DateTime, Local};
use serde::Deserialize;

use super::{http_client, sanitize_message};
use crate::model::{
    deserialize_number, OpenCodeGoApiResponse, OpenCodeGoApiWindow, PackageQuota, QuotaWindow,
};

const USAGE_URL: &str = "https://opencode.ai/zen/go/v1/usage";
const CONSOLE_STATUS_URL: &str = "https://opencode.ai/console/api/go/status";
/// One US dollar is 100,000,000 micro-cents.
const MICRO_CENTS_PER_DOLLAR: f64 = 100_000_000.0;
const CONSOLE_PRODUCTS: [&str; 3] = ["go", "go-plus", "go-teams"];

/// Reads the rolling, weekly and monthly usage windows.
///
/// The Console endpoint answers in micro-cents and keeps the decimal part the
/// public usage endpoint floors away. Any failure there falls back to the
/// public endpoint, whose integer percentages are returned as-is.
pub fn fetch_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    match fetch_console_quota(api_key, http_proxy) {
        Ok(quota) => Ok(quota),
        Err(_) => fetch_usage_quota(api_key, http_proxy),
    }
}

fn fetch_console_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(CONSOLE_STATUS_URL)
        .header("Accept", "application/json")
        .header("Authorization", format!("Bearer {}", api_key.trim()))
        .send()
        .map_err(|error| format!("OpenCode Go console request failed: {error}"))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().unwrap_or_default();
        let message = parse_api_error(&text).unwrap_or_else(|| sanitize_message(&text));
        return Err(format!("OpenCode Go console error {status}: {message}"));
    }

    let text = response
        .text()
        .map_err(|error| format!("OpenCode Go console response read failed: {error}"))?;
    parse_console_status(&text, Local::now().timestamp())
}

fn fetch_usage_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(USAGE_URL)
        .header("Accept", "application/json")
        .header("Authorization", format!("Bearer {}", api_key.trim()))
        .send()
        .map_err(|error| format!("OpenCode Go request failed: {error}"))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().unwrap_or_default();
        let message = parse_api_error(&text).unwrap_or_else(|| sanitize_message(&text));
        return Err(format!("OpenCode Go API error {status}: {message}"));
    }

    let payload: OpenCodeGoApiResponse = response
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json()
        .map_err(|error| format!("OpenCode Go JSON parse failed: {error}"))?;

    let now = Local::now().timestamp();
    let mut quota = PackageQuota::new();
    for (name, window) in [
        ("5h", payload.usage.rolling),
        ("weekly", payload.usage.weekly),
        ("monthly", payload.usage.monthly),
    ] {
        if let Some(window) = window {
            quota.insert(name.to_owned(), window_to_usage(window, now));
        }
    }

    if quota.is_empty() {
        return Err("OpenCode Go API returned no usage windows.".to_owned());
    }
    Ok(quota)
}

/// Parses the Console Go status payload into the same quota shape as the
/// public endpoint. The percentages here come from the exact micro-cent
/// meters, not from the API's rounded integers.
fn parse_console_status(payload: &str, now: i64) -> Result<PackageQuota, String> {
    let status: ConsoleStatus = serde_json::from_str(payload)
        .map_err(|error| format!("OpenCode Go console JSON parse failed: {error}"))?;

    if let Some(product) = status.product.as_deref() {
        if !CONSOLE_PRODUCTS.contains(&product) {
            return Err(format!("OpenCode Go console reported product {product}."));
        }
    }

    let access = status
        .access
        .ok_or_else(|| "OpenCode Go console: no active subscription.".to_owned())?;
    let ConsoleAccess { ends_at, meters } = access;
    let meters = meters.ok_or_else(|| "OpenCode Go console: no meters.".to_owned())?;

    let mut quota = PackageQuota::new();
    for (name, meter, fallback_reset) in [
        ("5h", meters.five_hour, None),
        ("weekly", meters.week, None),
        ("monthly", meters.month, ends_at.as_deref()),
    ] {
        let Some(meter) = meter else {
            continue;
        };
        if meter.limit_micro_cents <= 0.0 {
            continue;
        }
        let cap = meter.limit_micro_cents / MICRO_CENTS_PER_DOLLAR;
        let used = (meter.used_micro_cents / MICRO_CENTS_PER_DOLLAR).max(0.0);
        let reset_in_sec = reset_seconds(meter.resets_at.as_deref(), fallback_reset, now);
        quota.insert(
            name.to_owned(),
            QuotaWindow::from_pool(used, cap, reset_in_sec),
        );
    }

    if quota.is_empty() {
        return Err("OpenCode Go console returned no usage windows.".to_owned());
    }
    Ok(quota)
}

fn reset_seconds(resets_at: Option<&str>, fallback: Option<&str>, now: i64) -> i64 {
    resets_at
        .or(fallback)
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|reset_at| (reset_at.timestamp() - now).max(0))
        .unwrap_or(0)
}

#[derive(Debug, Deserialize)]
struct ConsoleStatus {
    #[serde(default)]
    product: Option<String>,
    #[serde(default)]
    access: Option<ConsoleAccess>,
}

#[derive(Debug, Deserialize)]
struct ConsoleAccess {
    #[serde(rename = "endsAt", default)]
    ends_at: Option<String>,
    #[serde(default)]
    meters: Option<ConsoleMeters>,
}

#[derive(Debug, Deserialize)]
struct ConsoleMeters {
    #[serde(rename = "fiveHour", default)]
    five_hour: Option<ConsoleMeter>,
    #[serde(default)]
    week: Option<ConsoleMeter>,
    #[serde(default)]
    month: Option<ConsoleMeter>,
}

#[derive(Debug, Deserialize)]
struct ConsoleMeter {
    #[serde(rename = "limitMicroCents", deserialize_with = "deserialize_number")]
    limit_micro_cents: f64,
    #[serde(rename = "usedMicroCents", deserialize_with = "deserialize_number")]
    used_micro_cents: f64,
    #[serde(rename = "resetsAt", default)]
    resets_at: Option<String>,
}

fn window_to_usage(window: OpenCodeGoApiWindow, now: i64) -> QuotaWindow {
    let usage_percent = window.percent.clamp(0.0, 100.0);
    let reset_in_sec = reset_seconds(window.resets_at.as_deref(), None, now);

    QuotaWindow::from_percent(usage_percent, reset_in_sec)
}

/// The endpoint reports failures as `{"error": {"message": ...}}`.
fn parse_api_error(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    value
        .get("error")?
        .get("message")?
        .as_str()
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_window_with_a_reset_time() {
        let window = OpenCodeGoApiWindow {
            percent: 42.5,
            resets_at: Some("2026-01-01T00:00:00Z".to_owned()),
        };
        let reset_at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .timestamp();
        let usage = window_to_usage(window, reset_at - 3600);
        assert_eq!(usage.usage_percent, 42.5);
        assert_eq!(usage.percent_remaining, 57.5);
        assert_eq!(usage.reset_in_sec, 3600);
    }

    #[test]
    fn clamps_and_tolerates_a_missing_reset_time() {
        let usage = window_to_usage(
            OpenCodeGoApiWindow {
                percent: 150.0,
                resets_at: None,
            },
            0,
        );
        assert_eq!(usage.usage_percent, 100.0);
        assert_eq!(usage.percent_remaining, 0.0);
        assert_eq!(usage.reset_in_sec, 0);
    }

    #[test]
    fn console_meters_keep_the_decimal_percentages() {
        let payload = r#"{
            "product": "go",
            "access": {
                "endsAt": "2026-12-12T10:49:22.000Z",
                "meters": {
                    "fiveHour": {
                        "limitMicroCents": "1200000000",
                        "usedMicroCents": "2989243",
                        "resetsAt": "2026-12-11T09:23:43.000Z"
                    },
                    "week": {
                        "limitMicroCents": "3000000000",
                        "usedMicroCents": "519998995",
                        "resetsAt": "2026-12-14T00:00:00.000Z"
                    },
                    "month": {
                        "limitMicroCents": "6000000000",
                        "usedMicroCents": "5947639241"
                    }
                }
            }
        }"#;
        let now = DateTime::parse_from_rfc3339("2026-12-11T08:23:43Z")
            .unwrap()
            .timestamp();
        let quota = parse_console_status(payload, now).expect("console meters parse");

        let five_hour = quota.get("5h").expect("five-hour window");
        assert!((five_hour.usage_percent - 0.249_103_58).abs() < 1e-6);
        assert!((five_hour.used.unwrap() - 0.029_892_43).abs() < 1e-9);
        assert!((five_hour.cap.unwrap() - 12.0).abs() < 1e-9);
        assert_eq!(five_hour.reset_in_sec, 3600);

        let weekly = quota.get("weekly").expect("weekly window");
        assert!((weekly.usage_percent - 17.333_299_83).abs() < 1e-6);

        let monthly = quota.get("monthly").expect("monthly window");
        assert!((monthly.usage_percent - 99.127_320_68).abs() < 1e-6);
        // The month meter has no resetsAt; the paid period's end stands in.
        assert_eq!(monthly.reset_in_sec, 26 * 3600 + 25 * 60 + 39);
    }

    #[test]
    fn console_status_without_an_active_subscription_is_an_error() {
        let payload = r#"{"product":"go","access":null}"#;
        assert!(parse_console_status(payload, 0).is_err());
    }

    #[test]
    fn console_status_rejects_a_non_go_product() {
        let payload = r#"{"product":"black","access":{"meters":{"fiveHour":{
            "limitMicroCents":"1","usedMicroCents":"0","resetsAt":"2026-01-01T00:00:00Z"
        }}}}"#;
        assert!(parse_console_status(payload, 0).is_err());
    }

    #[test]
    fn reads_the_error_message() {
        let text = r#"{"error":{"message":"Invalid token"}}"#;
        assert_eq!(parse_api_error(text).as_deref(), Some("Invalid token"));
        assert!(parse_api_error("not json").is_none());
    }
}
