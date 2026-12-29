//! OpenCode Go usage endpoint.
//!
//! The Console's own Go page reads exact meters from
//! `console/api/go/status`; the public usage endpoint only reports floored
//! integer percentages (currently `/inference/go/v1/usage`, legacy
//! `/zen/go/v1/usage`). The Console endpoint is tried first and any failure
//! falls back to the public endpoint.

use std::time::Duration;

use chrono::{DateTime, Local};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, parse_reset_seconds, read_limited_text,
    sanitize_message, JSON_BODY_LIMIT,
};
use crate::model::{deserialize_number, PackageQuota, QuotaWindow};

const USAGE_URLS: [&str; 2] = [
    "https://opencode.ai/inference/go/v1/usage",
    "https://opencode.ai/zen/go/v1/usage",
];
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
        .header(
            "Authorization",
            format!("Bearer {}", clean_header_token(api_key)),
        )
        .send()
        .map_err(|error| {
            format!(
                "OpenCode Go console request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        let message = parse_api_error(&text).unwrap_or_else(|| sanitize_message(&text));
        return Err(format!("OpenCode Go console error {status}: {message}"));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("OpenCode Go console response read failed: {error}"))?;
    parse_console_status(&text, Local::now().timestamp())
}

fn fetch_usage_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let token = clean_header_token(api_key);
    let mut last_error = "OpenCode Go API returned no response.".to_owned();

    for (index, url) in USAGE_URLS.iter().enumerate() {
        let response = client
            .get(*url)
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .map_err(|error| {
                format!(
                    "OpenCode Go request failed: {}",
                    sanitize_message(&error.to_string())
                )
            })?;

        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err("Invalid OpenCode Go API key (401 Unauthorized).".to_owned());
        }
        if status == StatusCode::FORBIDDEN {
            return Err(
                "OpenCode Go API key is valid but has no active Go subscription (403 Forbidden)."
                    .to_owned(),
            );
        }
        if status == StatusCode::NOT_FOUND && index + 1 < USAGE_URLS.len() {
            last_error = format!("OpenCode Go API error {status}");
            continue;
        }
        if !status.is_success() {
            let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
            let message = parse_api_error(&text).unwrap_or_else(|| sanitize_message(&text));
            return Err(format!("OpenCode Go API error {status}: {message}"));
        }

        let text = read_limited_text(response, JSON_BODY_LIMIT)
            .map_err(|error| format!("OpenCode Go response read failed: {error}"))?;
        return parse_usage_response(&text, Local::now().timestamp());
    }

    Err(last_error)
}

/// Defensively parses the public usage response window by window.
fn parse_usage_response(payload: &str, now: i64) -> Result<PackageQuota, String> {
    let body: Value = serde_json::from_str(payload).map_err(|error| {
        format!(
            "OpenCode Go JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    let usage = body
        .get("usage")
        .ok_or_else(|| "OpenCode Go API returned no usage windows.".to_owned())?;

    let mut quota = PackageQuota::new();
    for (field, name) in [
        ("rolling", "5h"),
        ("weekly", "weekly"),
        ("monthly", "monthly"),
    ] {
        let Some(window) = usage.get(field) else {
            continue;
        };
        let Some(percent) = window.get("percent").and_then(json_f64) else {
            continue;
        };
        let percent = percent.clamp(0.0, 100.0);
        // When percent is 0, the upstream `resetsAt` is a placeholder
        // (`now + window duration`), not a real countdown.
        let reset_in_sec = if percent > 0.0 {
            window
                .get("resetsAt")
                .map(|value| parse_reset_seconds(value, now))
                .unwrap_or(0)
        } else {
            0
        };
        quota.insert(
            name.to_owned(),
            QuotaWindow::from_percent(percent, reset_in_sec),
        );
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
    let status: ConsoleStatus = serde_json::from_str(payload).map_err(|error| {
        format!(
            "OpenCode Go console JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;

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
    for (name, meter, fallback_reset, rolling) in [
        ("5h", meters.five_hour, None, true),
        ("weekly", meters.week, None, true),
        ("monthly", meters.month, ends_at.as_deref(), false),
    ] {
        let Some(meter) = meter else {
            continue;
        };
        if !meter.limit_micro_cents.is_finite()
            || meter.limit_micro_cents <= 0.0
            || !meter.used_micro_cents.is_finite()
        {
            continue;
        }
        let cap = meter.limit_micro_cents / MICRO_CENTS_PER_DOLLAR;
        let used = (meter.used_micro_cents / MICRO_CENTS_PER_DOLLAR).max(0.0);
        let reset_in_sec = if rolling && used <= 0.0 {
            0
        } else {
            reset_seconds(meter.resets_at.as_deref(), fallback_reset, now)
        };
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

/// The endpoint reports failures as `{"error": {"message": ...}}`.
fn parse_api_error(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .get("error")?
        .get("message")?
        .as_str()
        .map(sanitize_message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_public_usage_windows_and_drops_zero_percent_reset() {
        let now = DateTime::parse_from_rfc3339("2026-08-26T13:12:03Z")
            .unwrap()
            .timestamp();
        let payload = r#"{
            "usage": {
                "rolling": { "status": "ok", "percent": 0, "resetsAt": "2026-08-26T18:12:03.000Z" },
                "weekly":  { "status": "ok", "percent": "42.5", "resetsAt": "2026-08-26T14:12:03.000Z" },
                "monthly": { "status": "ok" }
            }
        }"#;
        let quota = parse_usage_response(payload, now).expect("parses");
        assert_eq!(quota["5h"].usage_percent, 0.0);
        assert_eq!(quota["5h"].reset_in_sec, 0);
        assert_eq!(quota["weekly"].usage_percent, 42.5);
        assert_eq!(quota["weekly"].percent_remaining, 57.5);
        assert_eq!(quota["weekly"].reset_in_sec, 3600);
        assert!(!quota.contains_key("monthly"));
    }

    #[test]
    fn rejects_legacy_flat_shape_and_clamps_percent() {
        let legacy = r#"{"useBalance":false,"rollingUsage":{"usagePercent":37}}"#;
        assert!(parse_usage_response(legacy, 0).is_err());

        let over = r#"{"usage":{"rolling":{"percent":150}}}"#;
        let quota = parse_usage_response(over, 0).expect("parses");
        assert_eq!(quota["5h"].usage_percent, 100.0);
        assert_eq!(quota["5h"].percent_remaining, 0.0);
        assert_eq!(quota["5h"].reset_in_sec, 0);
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
                        "usedMicroCents": "0",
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
        assert_eq!(weekly.usage_percent, 0.0);
        assert_eq!(weekly.reset_in_sec, 0);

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
