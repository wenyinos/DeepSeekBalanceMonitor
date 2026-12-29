//! Kimi (Moonshot) balance and Kimi For Coding quota endpoints.
//!
//! Two regions, two hosts: a key issued for one is rejected by the other, so the
//! endpoint follows the platform the user configured.

use std::time::Duration;

use chrono::Local;
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, parse_reset_seconds, read_limited_text,
    sanitize_message, JSON_BODY_LIMIT,
};
use crate::catalog;
use crate::model::{deserialize_number, Balance, Balances, PackageQuota, QuotaWindow};

const CHINA: &str = "https://api.moonshot.cn/v1/users/me/balance";
const GLOBAL: &str = "https://api.moonshot.ai/v1/users/me/balance";
const CODING_CHINA: &str = "https://api.kimi.com/coding/v1/usages";
const CODING_GLOBAL: &str = "https://api.kimi.ai/coding/v1/usages";

/// Reads the account balance. `platform` selects the region.
pub fn fetch_balance(platform: &str, api_key: &str, proxy: &str) -> Result<Balances, String> {
    let url = match platform {
        "kimi_token_cn" => CHINA,
        "kimi_token_global" => GLOBAL,
        other => return Err(format!("Kimi has no endpoint for {other}")),
    };

    let client = http_client(Duration::from_secs(10), proxy)?;
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "Kimi request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(format!(
            "Invalid API key ({status}); a key is bound to its region"
        ));
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "Kimi API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("Kimi response read failed: {error}"))?;
    let payload: KimiResponse = serde_json::from_str(&text).map_err(|error| {
        format!(
            "Kimi JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;

    if payload.code != 0 || !payload.status {
        return Err(format!(
            "Kimi API error {}: {}",
            payload.code,
            sanitize_message(
                &payload
                    .scode
                    .or(payload.message)
                    .unwrap_or_else(|| "unknown".to_owned())
            ),
        ));
    }

    let data = payload
        .data
        .ok_or_else(|| "Kimi returned no balance data".to_owned())?;

    let mut balances = Balances::new();
    let clamp = |value: f64| {
        if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        }
    };
    balances.insert(
        catalog::default_currency(platform).to_owned(),
        Balance {
            total_balance: clamp(data.available_balance),
            granted_balance: clamp(data.voucher_balance),
            topped_up_balance: clamp(data.cash_balance),
        },
    );
    Ok(balances)
}

/// Reads the Kimi For Coding subscription quota windows.
pub fn fetch_quota(
    platform: &str,
    api_key: &str,
    http_proxy: &str,
) -> Result<PackageQuota, String> {
    let url = match platform {
        "kimi_coding_cn" => CODING_CHINA,
        "kimi_coding_global" => CODING_GLOBAL,
        other => return Err(format!("Kimi For Coding has no endpoint for {other}")),
    };

    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "Kimi For Coding request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(format!(
            "Invalid Kimi For Coding key ({status}); keys are bound to CN/Global region"
        ));
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "Kimi For Coding API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("Kimi For Coding response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "Kimi For Coding JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_quota(&body, Local::now().timestamp())
}

fn counter_window(entry: &Value, now: i64) -> QuotaWindow {
    let limit = entry.get("limit").and_then(json_f64).unwrap_or(1.0);
    let remaining = entry.get("remaining").and_then(json_f64).unwrap_or(0.0);
    let used = (limit - remaining).max(0.0);
    let utilization = if limit > 0.0 {
        (used / limit) * 100.0
    } else {
        0.0
    };
    let reset_in_sec = entry
        .get("resetTime")
        .map(|value| parse_reset_seconds(value, now))
        .unwrap_or(0);
    QuotaWindow::from_percent(utilization, reset_in_sec)
}

/// Parses Kimi For Coding `/coding/v1/usages`, keeping legacy counter windows
/// ahead of newer `usages.*_ratio` entries when both exist.
fn parse_quota(body: &Value, now: i64) -> Result<PackageQuota, String> {
    let mut quota = PackageQuota::new();

    if let Some(limits) = body.get("limits").and_then(Value::as_array) {
        if let Some(detail) = limits
            .iter()
            .find_map(|item| item.get("detail").filter(|value| value.is_object()))
        {
            quota.insert("5h".to_owned(), counter_window(detail, now));
        }
    }

    if let Some(usage) = body.get("usage").filter(|value| value.is_object()) {
        quota.insert("weekly".to_owned(), counter_window(usage, now));
    }

    if let Some(usages) = body.get("usages").filter(|value| value.is_object()) {
        for (field, name) in [
            ("limit_5h", "5h"),
            ("limit_7d", "weekly"),
            ("limit_month_total", "monthly"),
            ("limit_month_code", "monthly_code"),
        ] {
            if quota.contains_key(name) {
                continue;
            }
            let Some(entry) = usages.get(field) else {
                continue;
            };
            let Some(ratio) = entry
                .get("used_ratio")
                .and_then(json_f64)
                .filter(|value| *value >= 0.0)
            else {
                continue;
            };
            let reset_in_sec = entry
                .get("reset_time")
                .map(|value| parse_reset_seconds(value, now))
                .unwrap_or(0);
            quota.insert(
                name.to_owned(),
                QuotaWindow::from_percent(ratio * 100.0, reset_in_sec),
            );
        }
    }

    if quota.is_empty() {
        return Err("Kimi For Coding API returned no usage windows.".to_owned());
    }
    Ok(quota)
}

#[derive(Debug, Deserialize)]
struct KimiResponse {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    status: bool,
    #[serde(default)]
    scode: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<KimiData>,
}

#[derive(Debug, Deserialize)]
struct KimiData {
    #[serde(default, deserialize_with = "deserialize_number")]
    available_balance: f64,
    #[serde(default, deserialize_with = "deserialize_number")]
    voucher_balance: f64,
    #[serde(default, deserialize_with = "deserialize_number")]
    cash_balance: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_the_balance_fields() {
        let payload = r#"{
            "code": 0,
            "status": true,
            "data": {
                "available_balance": 42.5,
                "voucher_balance": 2.5,
                "cash_balance": 40.0
            }
        }"#;
        let parsed: KimiResponse = serde_json::from_str(payload).unwrap();
        assert_eq!(parsed.code, 0);
        assert!(parsed.status);
        let data = parsed.data.unwrap();
        assert_eq!(data.available_balance, 42.5);
        assert_eq!(data.voucher_balance, 2.5);
        assert_eq!(data.cash_balance, 40.0);
    }

    #[test]
    fn accepts_string_amounts() {
        let payload = r#"{"code":0,"status":true,"data":{"available_balance":"7.25","voucher_balance":"0","cash_balance":"7.25"}}"#;
        let parsed: KimiResponse = serde_json::from_str(payload).unwrap();
        assert_eq!(parsed.data.unwrap().available_balance, 7.25);
    }

    #[test]
    fn unknown_platforms_are_rejected() {
        assert!(fetch_balance("nonsense", "key", "").is_err());
        assert!(fetch_quota("nonsense", "key", "").is_err());
    }

    #[test]
    fn coding_global_monthly_tiers_do_not_invent_weekly() {
        let now = chrono::DateTime::parse_from_rfc3339("2030-01-01T00:00:00Z")
            .unwrap()
            .timestamp();
        let body = json!({
            "limits": [{"detail": {"limit": "100", "remaining": "77",
                "resetTime": "2030-01-01T05:00:00Z"}}],
            "usages": {
                "limit_5h": {"used_ratio": 0.9, "reset_time": "2030-01-01T05:00:00Z"},
                "limit_month_total": {"used_ratio": 0.4, "reset_time": "2030-02-01T00:00:00Z"},
                "limit_month_code": {"used_ratio": 0.35, "reset_time": "2030-02-01T00:00:00Z"}
            }
        });
        let quota = parse_quota(&body, now).expect("parses");
        assert_eq!(quota.len(), 3);
        assert!((quota["5h"].usage_percent - 23.0).abs() < 1e-6);
        assert!(!quota.contains_key("weekly"));
        assert!((quota["monthly"].usage_percent - 40.0).abs() < 1e-6);
        assert!((quota["monthly_code"].usage_percent - 35.0).abs() < 1e-6);
    }

    #[test]
    fn coding_ratio_only_and_invalid_entries() {
        let body = json!({
            "usages": {
                "limit_5h": {"used_ratio": 0},
                "limit_7d": {"used_ratio": "0.6"}
            }
        });
        let quota = parse_quota(&body, 0).expect("parses");
        assert_eq!(quota["5h"].usage_percent, 0.0);
        assert!((quota["weekly"].usage_percent - 60.0).abs() < 1e-6);

        let invalid = json!({
            "usages": {
                "limit_5h": null,
                "limit_7d": {"reset_time": "2030-01-08T00:00:00Z"},
                "limit_month_total": {"used_ratio": "NaN"},
                "limit_month_code": {"used_ratio": -0.1}
            }
        });
        assert!(parse_quota(&invalid, 0).is_err());
    }
}
