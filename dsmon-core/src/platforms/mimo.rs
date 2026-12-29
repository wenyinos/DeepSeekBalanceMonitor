//! Xiaomi MiMo pay-as-you-go balance and Token Plan quota endpoints.
//!
//! Pay-as-you-go (`sk-...`) and Token Plan (`tp-...`) live on separate hosts
//! and do not accept each other's keys.

use std::time::Duration;

use chrono::Local;
use reqwest::StatusCode;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, parse_reset_seconds, read_limited_text,
    sanitize_message, JSON_BODY_LIMIT,
};
use crate::model::{Balance, Balances, PackageQuota, QuotaWindow};

const BALANCE_URL: &str = "https://api.xiaomimimo.com/v1/platform/balance";
const TOKEN_PLAN_URL: &str = "https://token-plan-cn.xiaomimimo.com/v1/platform/token_plan";

/// Reads the Xiaomi MiMo pay-as-you-go account balance.
pub fn fetch_balance(api_key: &str, http_proxy: &str) -> Result<Balances, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(BALANCE_URL)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "MiMo request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(
            "Authentication failed (HTTP 401): use the pay-as-you-go API key (sk-...).".to_owned(),
        );
    }
    if status == StatusCode::FORBIDDEN {
        return Err(
            "MiMo rejected this API key: region not supported or blocked by risk control (HTTP 403)."
                .to_owned(),
        );
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "MiMo API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("MiMo response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "MiMo JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_balance(&body)
}

/// Reads the Xiaomi MiMo Token Plan credit pool.
pub fn fetch_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(TOKEN_PLAN_URL)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "MiMo Token Plan request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(
            "Authentication failed (HTTP 401): use the Token Plan API key (tp-...).".to_owned(),
        );
    }
    if status == StatusCode::FORBIDDEN {
        return Err(
            "MiMo rejected this API key: region not supported or blocked by risk control (HTTP 403)."
                .to_owned(),
        );
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "MiMo Token Plan API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("MiMo Token Plan response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "MiMo Token Plan JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_quota(&body, Local::now().timestamp())
}

/// Parses `balance_infos[]`. Available balance is `total_available -
/// frozen_balance`; `is_available: false` does not mean the key is invalid.
fn parse_balance(body: &Value) -> Result<Balances, String> {
    let infos = body
        .get("balance_infos")
        .and_then(Value::as_array)
        .ok_or_else(|| "Unexpected MiMo balance response shape.".to_owned())?;

    let mut balances = Balances::new();
    for info in infos {
        let Some(total_available) = info.get("total_available").and_then(json_f64) else {
            continue;
        };
        let frozen = info.get("frozen_balance").and_then(json_f64).unwrap_or(0.0);
        let cash = info.get("cash_balance").and_then(json_f64).unwrap_or(0.0);
        let gift = info.get("gift_balance").and_then(json_f64).unwrap_or(0.0);
        let currency = info
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or("CNY");
        balances.insert(
            currency.to_owned(),
            Balance {
                total_balance: (total_available - frozen).max(0.0),
                granted_balance: gift.max(0.0),
                topped_up_balance: cash.max(0.0),
            },
        );
    }

    if balances.is_empty() {
        return Err("Unexpected MiMo balance response shape.".to_owned());
    }
    if balances.values().any(|balance| balance.total_balance > 0.0) {
        balances.retain(|_, balance| balance.total_balance > 0.0);
    }
    Ok(balances)
}

/// Parses `/v1/platform/token_plan` into the single `"total"` credit pool.
fn parse_quota(body: &Value, now: i64) -> Result<PackageQuota, String> {
    let quota_obj = body
        .get("quota")
        .ok_or_else(|| "No Token Plan credits on this account.".to_owned())?;
    let total = quota_obj
        .get("total_credits")
        .and_then(json_f64)
        .filter(|value| *value > 0.0)
        .ok_or_else(|| "No Token Plan credits on this account.".to_owned())?;
    let used = match quota_obj.get("used_credits").and_then(json_f64) {
        Some(used) => used,
        None => match quota_obj.get("remaining_credits").and_then(json_f64) {
            Some(remaining) => total - remaining,
            None => return Err("No Token Plan credits on this account.".to_owned()),
        },
    };
    let reset_in_sec = body
        .get("period")
        .and_then(|period| period.get("end_at"))
        .map(|value| parse_reset_seconds(value, now))
        .unwrap_or(0);

    let mut quota = PackageQuota::new();
    quota.insert(
        "total".to_owned(),
        QuotaWindow::from_pool(used, total, reset_in_sec),
    );
    Ok(quota)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_balance_subtracts_frozen_and_ignores_is_available() {
        let body = json!({
            "object": "balance",
            "is_available": false,
            "balance_infos": [
                {
                    "currency": "CNY",
                    "cash_balance": "10.50",
                    "gift_balance": "2.00",
                    "frozen_balance": "1.25",
                    "total_available": "12.50"
                }
            ]
        });
        let balances = parse_balance(&body).expect("parses");
        assert!((balances["CNY"].total_balance - 11.25).abs() < 1e-9);
        assert_eq!(balances["CNY"].topped_up_balance, 10.5);
        assert_eq!(balances["CNY"].granted_balance, 2.0);
    }

    #[test]
    fn filters_empty_wallets_when_another_currency_is_funded() {
        let body = json!({
            "balance_infos": [
                { "currency": "CNY", "total_available": "0.00" },
                { "currency": "USD", "total_available": "8.00", "frozen_balance": "0.50" }
            ]
        });
        let balances = parse_balance(&body).expect("parses");
        assert_eq!(balances.len(), 1);
        assert!((balances["USD"].total_balance - 7.5).abs() < 1e-9);
        assert!(parse_balance(&json!({})).is_err());
    }

    #[test]
    fn parses_token_plan_with_utc_period_end() {
        let now = chrono::NaiveDateTime::parse_from_str("2026-09-21 22:59:59", "%Y-%m-%d %H:%M:%S")
            .unwrap()
            .and_utc()
            .timestamp();
        let body = json!({
            "object": "token_plan",
            "plan_code": "pro",
            "period": { "start_at": "2026-09-20 23:59:59", "end_at": "2026-09-21 23:59:59" },
            "quota": {
                "total_credits": 10_000_000,
                "used_credits": 1_500_000,
                "remaining_credits": 8_500_000
            }
        });
        let quota = parse_quota(&body, now).expect("parses");
        assert!((quota["total"].usage_percent - 15.0).abs() < 1e-9);
        assert_eq!(quota["total"].used, Some(1_500_000.0));
        assert_eq!(quota["total"].cap, Some(10_000_000.0));
        assert_eq!(quota["total"].reset_in_sec, 3600);
    }

    #[test]
    fn falls_back_to_remaining_credits_and_rejects_empty() {
        let body = json!({
            "quota": { "total_credits": 200, "remaining_credits": 50 }
        });
        let quota = parse_quota(&body, 0).expect("parses");
        assert!((quota["total"].usage_percent - 75.0).abs() < 1e-9);
        assert_eq!(quota["total"].reset_in_sec, 0);

        assert!(parse_quota(&json!({}), 0).is_err());
        assert!(parse_quota(&json!({ "quota": { "total_credits": 0 } }), 0).is_err());
        assert!(parse_quota(&json!({ "quota": { "total_credits": 100 } }), 0).is_err());
    }
}
