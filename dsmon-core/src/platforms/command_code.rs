//! Command Code usage endpoint.
//!
//! Queries the four `/alpha` control-plane routes in order — `whoami`,
//! `billing/credits`, `billing/subscriptions`, and `usage/summary` — so the
//! monthly pool reflects actual billing-period spend plus remaining monthly,
//! purchased, and free credits without relying on a hardcoded tier table.

use std::time::Duration;

use chrono::Local;
use reqwest::StatusCode;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, parse_reset_seconds, read_limited_text,
    sanitize_message, urlencode, JSON_BODY_LIMIT,
};
use crate::model::{PackageQuota, QuotaWindow};

const API_BASE: &str = "https://api.commandcode.ai";

/// Reads the rolling five-hour and weekly windows plus the billing-period
/// monthly view.
pub fn fetch_quota(api_key: &str, http_proxy: &str) -> Result<PackageQuota, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let whoami = get_json(&client, "/alpha/whoami?limits=1", api_key)?;
    let org_id = whoami
        .get("org")
        .and_then(|org| org.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    let org_query = org_id
        .map(|id| format!("?orgId={}", urlencode(id)))
        .unwrap_or_default();

    let credits = get_json(
        &client,
        &format!("/alpha/billing/credits{org_query}"),
        api_key,
    )?;
    let subscription = get_json(
        &client,
        &format!("/alpha/billing/subscriptions{org_query}"),
        api_key,
    )?;

    let period_start = subscription
        .get("data")
        .and_then(|data| data.get("currentPeriodStart"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let mut summary_params = Vec::new();
    if let Some(since) = period_start {
        summary_params.push(format!("since={}", urlencode(since)));
    }
    if let Some(id) = org_id {
        summary_params.push(format!("orgId={}", urlencode(id)));
    }
    let summary_query = if summary_params.is_empty() {
        String::new()
    } else {
        format!("?{}", summary_params.join("&"))
    };
    let summary = get_json(
        &client,
        &format!("/alpha/usage/summary{summary_query}"),
        api_key,
    )?;

    parse_quota(
        &credits,
        Some(&subscription),
        &summary,
        Local::now().timestamp(),
    )
}

fn get_json(
    client: &reqwest::blocking::Client,
    path_and_query: &str,
    api_key: &str,
) -> Result<Value, String> {
    let response = client
        .get(format!("{API_BASE}{path_and_query}"))
        .header("Accept", "application/json")
        .header(
            "Authorization",
            format!("Bearer {}", clean_header_token(api_key)),
        )
        .send()
        .map_err(|error| {
            format!(
                "Command Code request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err("Command Code authentication failed (401 Unauthorized).".to_owned());
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "Command Code API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("Command Code response read failed: {error}"))?;
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "Command Code JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })
}

fn window_tier(window: Option<&Value>, now: i64) -> Option<QuotaWindow> {
    let window = window?;
    let used = window.get("used").and_then(json_f64)?;
    let cap = window.get("cap").and_then(json_f64)?;
    if cap <= 0.0 {
        return None;
    }
    let reset_in_sec = window
        .get("resetAt")
        .map(|value| parse_reset_seconds(value, now))
        .unwrap_or(0);
    Some(QuotaWindow::from_pool(used, cap, reset_in_sec))
}

fn parse_quota(
    credits_body: &Value,
    subscription_body: Option<&Value>,
    summary_body: &Value,
    now: i64,
) -> Result<PackageQuota, String> {
    let credits = credits_body
        .get("credits")
        .ok_or_else(|| "Command Code response missing 'credits' field.".to_owned())?;
    let total_spent = summary_body
        .get("totalCost")
        .and_then(json_f64)
        .ok_or_else(|| "Command Code response missing 'totalCost' field.".to_owned())?
        .max(0.0);

    let monthly_remaining = credits
        .get("monthlyCredits")
        .and_then(json_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let purchased_remaining = credits
        .get("purchasedCredits")
        .and_then(json_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let free_remaining = credits
        .get("freeCredits")
        .and_then(json_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let total_remaining = monthly_remaining + purchased_remaining + free_remaining;
    let total_pool = total_spent + total_remaining;

    let monthly_reset = subscription_body
        .and_then(|body| body.get("data"))
        .and_then(|data| data.get("currentPeriodEnd"))
        .map(|value| parse_reset_seconds(value, now))
        .unwrap_or(0);

    let mut quota = PackageQuota::new();
    // Actual responses place `windowLimits` next to `credits`; fall back to
    // the nested shape for compatibility with earlier variants.
    if let Some(limits) = credits_body
        .get("windowLimits")
        .or_else(|| credits.get("windowLimits"))
    {
        if limits.get("limited").and_then(Value::as_bool) == Some(true) {
            if let Some(window) = window_tier(limits.get("fiveHour"), now) {
                quota.insert("5h".to_owned(), window);
            }
            if let Some(window) = window_tier(limits.get("weekly"), now) {
                quota.insert("weekly".to_owned(), window);
            }
        }
    }

    // When credits and period spend are all zero (expired subscription with no
    // remaining balance), mark the monthly window as 100% used rather than
    // showing 100% remaining.
    let monthly = if total_pool > 0.0 {
        QuotaWindow::from_pool(total_spent, total_pool, monthly_reset)
    } else {
        QuotaWindow::from_percent(100.0, monthly_reset)
    };
    quota.insert("monthly".to_owned(), monthly);

    Ok(quota)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_nested_window_limits_and_iso_reset_times() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-09-12T17:00:00Z")
            .unwrap()
            .timestamp();
        let credits = json!({
            "credits": {
                "monthlyCredits": 12.5,
                "purchasedCredits": 3.0,
                "freeCredits": 0.5,
                "windowLimits": {
                    "limited": true,
                    "fiveHour": { "used": 4.0, "cap": 14.0, "resetAt": "2026-09-12T18:00:00.000Z" },
                    "weekly": { "used": 12.0, "cap": 40.0, "resetAt": "2026-09-16T00:00:00.000Z" }
                }
            }
        });
        let subscription = json!({
            "data": {
                "planId": "goat",
                "currentPeriodStart": "2026-09-01T00:00:00.000Z",
                "currentPeriodEnd": "2026-09-13T17:00:00.000Z"
            }
        });
        let summary = json!({ "totalCost": 7.0 });

        let quota = parse_quota(&credits, Some(&subscription), &summary, now).expect("parses");
        assert_eq!(quota["5h"].reset_in_sec, 3600);
        assert!((quota["5h"].usage_percent - (4.0 / 14.0 * 100.0)).abs() < 1e-6);
        assert!((quota["weekly"].usage_percent - 30.0).abs() < 1e-6);
        assert_eq!(quota["monthly"].used, Some(7.0));
        assert_eq!(quota["monthly"].cap, Some(23.0));
        assert_eq!(quota["monthly"].reset_in_sec, 86_400);
    }

    #[test]
    fn parses_top_level_window_limits_and_numeric_epochs() {
        let now = 1_767_225_600;
        let credits = json!({
            "credits": {
                "monthlyCredits": 70,
                "purchasedCredits": 0,
                "freeCredits": 0
            },
            "windowLimits": {
                "limited": true,
                "fiveHour": { "used": 0, "cap": 14, "resetAt": 0 },
                "weekly": { "used": 5, "cap": 35, "resetAt": (now + 7200) * 1000 }
            }
        });
        let summary = json!({ "totalCost": 0 });

        let quota = parse_quota(&credits, None, &summary, now).expect("parses");
        assert_eq!(quota["5h"].reset_in_sec, 0);
        assert_eq!(quota["weekly"].reset_in_sec, 7200);
        assert_eq!(quota["monthly"].usage_percent, 0.0);
        assert_eq!(quota["monthly"].cap, Some(70.0));
    }

    #[test]
    fn payg_and_expired_accounts_behave_accurately() {
        let payg = json!({
            "credits": {
                "monthlyCredits": 0,
                "purchasedCredits": 18.25,
                "freeCredits": 0
            },
            "windowLimits": { "limited": false }
        });
        let quota = parse_quota(&payg, None, &json!({ "totalCost": 0 }), 0).expect("parses");
        assert!(!quota.contains_key("5h"));
        assert!(!quota.contains_key("weekly"));
        assert_eq!(quota["monthly"].usage_percent, 0.0);
        assert_eq!(quota["monthly"].cap, Some(18.25));

        let expired = json!({
            "credits": { "monthlyCredits": 0, "purchasedCredits": 0, "freeCredits": 0 },
            "windowLimits": { "limited": false }
        });
        let quota = parse_quota(&expired, None, &json!({ "totalCost": 0 }), 0).expect("parses");
        assert_eq!(quota["monthly"].usage_percent, 100.0);
    }

    #[test]
    fn skips_invalid_windows_and_rejects_missing_required_fields() {
        let credits = json!({
            "credits": { "monthlyCredits": 10 },
            "windowLimits": {
                "limited": true,
                "fiveHour": { "used": 1, "cap": 0 },
                "weekly": { "used": 2, "cap": 10 }
            }
        });
        let quota = parse_quota(&credits, None, &json!({ "totalCost": 2 }), 0).expect("parses");
        assert!(!quota.contains_key("5h"));
        assert!(quota.contains_key("weekly"));
        assert!(quota.contains_key("monthly"));

        assert!(parse_quota(&json!({}), None, &json!({ "totalCost": 0 }), 0).is_err());
        assert!(parse_quota(&json!({ "credits": {} }), None, &json!({}), 0).is_err());
    }
}
