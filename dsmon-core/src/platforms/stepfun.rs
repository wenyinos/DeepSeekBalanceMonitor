//! StepFun account balance and Step Plan usage endpoints.

use std::time::Duration;

use chrono::Local;
use reqwest::StatusCode;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, parse_reset_seconds, read_limited_text,
    sanitize_message, JSON_BODY_LIMIT,
};
use crate::catalog;
use crate::model::{Balance, Balances, PackageQuota, QuotaWindow};

const CHINA: &str = "https://api.stepfun.com/v1/accounts";
const GLOBAL: &str = "https://api.stepfun.ai/v1/accounts";
const PLAN_CHINA: &str = "https://api.stepfun.com/step_plan/v1/usage";
const PLAN_GLOBAL: &str = "https://api.stepfun.ai/step_plan/v1/usage";

/// Reads the pay-as-you-go account balance. `platform` selects the region.
pub fn fetch_balance(platform: &str, api_key: &str, proxy: &str) -> Result<Balances, String> {
    let url = match platform {
        "stepfun_token_cn" => CHINA,
        "stepfun_token_global" => GLOBAL,
        other => return Err(format!("StepFun has no endpoint for {other}")),
    };

    let client = http_client(Duration::from_secs(10), proxy)?;
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "StepFun request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err("Invalid API key (401 Unauthorized)".to_owned());
    }
    if status == StatusCode::FORBIDDEN {
        return Err("StepFun rejected the API key (403 Forbidden)".to_owned());
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "StepFun API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("StepFun response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "StepFun JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_balance(&body, catalog::default_currency(platform))
}

fn parse_balance(body: &Value, currency: &str) -> Result<Balances, String> {
    let balance = body
        .get("balance")
        .and_then(json_f64)
        .ok_or_else(|| "Missing or invalid StepFun balance field.".to_owned())?;
    let cash = body
        .get("total_cash_balance")
        .and_then(json_f64)
        .unwrap_or(0.0);
    let voucher = body
        .get("total_voucher_balance")
        .and_then(json_f64)
        .unwrap_or(0.0);

    let mut balances = Balances::new();
    balances.insert(
        currency.to_owned(),
        Balance {
            total_balance: balance.max(0.0),
            granted_balance: voucher.max(0.0),
            topped_up_balance: cash.max(0.0),
        },
    );
    Ok(balances)
}

/// Reads the Step Plan quota windows (`coding` or `token` plan family).
pub fn fetch_quota(
    platform: &str,
    api_key: &str,
    http_proxy: &str,
) -> Result<PackageQuota, String> {
    let url = match platform {
        "stepfun_plan_cn" => PLAN_CHINA,
        "stepfun_plan_global" => PLAN_GLOBAL,
        other => return Err(format!("StepFun Step Plan has no endpoint for {other}")),
    };

    let client = http_client(Duration::from_secs(12), http_proxy)?;
    let response = client
        .get(url)
        .header("Accept", "application/json")
        .bearer_auth(clean_header_token(api_key))
        .send()
        .map_err(|error| {
            format!(
                "StepFun Step Plan request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => "Authentication failed (HTTP 401). Please check your Step Plan key.".to_owned(),
            403 => "Step Plan usage does not support this credential scope (HTTP 403).".to_owned(),
            404 => {
                "Step Plan usage API is not available on this platform yet (HTTP 404).".to_owned()
            }
            429 => "Too many queries (HTTP 429). Please retry later.".to_owned(),
            _ => {
                let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
                format!(
                    "StepFun Step Plan API error {status}: {}",
                    sanitize_message(&text)
                )
            }
        });
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("StepFun Step Plan response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "StepFun Step Plan JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_quota(&body, Local::now().timestamp())
}

#[derive(Default)]
struct BucketAgg {
    total: f64,
    remaining: f64,
    count: usize,
    single_percent: Option<f64>,
    reset_ms: Option<i64>,
}

impl BucketAgg {
    fn push(&mut self, bucket: &serde_json::Map<String, Value>) {
        let Some(total) = bucket.get("total").and_then(json_f64).filter(|v| *v >= 0.0) else {
            return;
        };
        let Some(remaining) = bucket
            .get("remaining")
            .and_then(json_f64)
            .filter(|v| *v >= 0.0)
        else {
            return;
        };
        self.count += 1;
        self.total += total;
        self.remaining += remaining;
        self.single_percent = (self.count == 1)
            .then(|| {
                bucket
                    .get("used_percent")
                    .and_then(json_f64)
                    .filter(|p| (0.0..=100.0).contains(p))
            })
            .flatten();
        let positive = |key: &str| bucket.get(key).and_then(Value::as_i64).filter(|&ms| ms > 0);
        if let Some(ms) = positive("resets_at_ms").or_else(|| positive("expires_at_ms")) {
            self.reset_ms = Some(self.reset_ms.map_or(ms, |current| current.min(ms)));
        }
    }

    fn into_window(self, fallback_exp_ms: Option<i64>, now: i64) -> QuotaWindow {
        let reset_in_sec = self
            .reset_ms
            .or(fallback_exp_ms)
            .map(|ms| parse_reset_seconds(&Value::from(ms), now))
            .unwrap_or(0);
        if self.total > 0.0 {
            let used = (self.total - self.remaining).max(0.0);
            QuotaWindow::from_pool(used, self.total, reset_in_sec)
        } else {
            QuotaWindow::from_percent(self.single_percent.unwrap_or(0.0), reset_in_sec)
        }
    }
}

fn parse_quota(body: &Value, now: i64) -> Result<PackageQuota, String> {
    let root = body
        .as_object()
        .ok_or_else(|| "Invalid Step Plan usage response: expected object.".to_owned())?;
    if let Some(version) = root
        .get("schema_version")
        .and_then(Value::as_i64)
        .filter(|&v| v != 1)
    {
        return Err(format!(
            "Unsupported Step Plan usage schema_version: {version}."
        ));
    }

    let plan = root
        .get("plan")
        .and_then(Value::as_object)
        .ok_or_else(|| "Invalid Step Plan usage response: missing plan.".to_owned())?;
    let quota_obj = root
        .get("quota")
        .and_then(Value::as_object)
        .ok_or_else(|| "Invalid Step Plan usage response: missing quota.".to_owned())?;
    let family = plan
        .get("family")
        .and_then(Value::as_str)
        .ok_or_else(|| "Invalid Step Plan usage response: missing plan.family.".to_owned())?;
    let sub_exp_ms = plan
        .get("subscription")
        .and_then(|sub| sub.get("expires_at_ms"))
        .and_then(Value::as_i64);
    let reason = quota_obj
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());

    let mut quota = PackageQuota::new();
    match family {
        "coding" => {
            let windows = quota_obj
                .get("windows")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    "Invalid Step Plan usage response: missing quota.windows.".to_owned()
                })?;
            for (id, name) in [("five_hour", "5h"), ("weekly", "weekly")] {
                if let Some(window) = windows
                    .iter()
                    .filter_map(Value::as_object)
                    .find_map(|item| {
                        let limited = item.get("id").and_then(Value::as_str) == Some(id)
                            && item
                                .get("limited")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                        let percent = limited
                            .then(|| {
                                item.get("used_percent")
                                    .and_then(json_f64)
                                    .filter(|p| (0.0..=100.0).contains(p))
                            })
                            .flatten()?;
                        let reset_in_sec = item
                            .get("resets_at_ms")
                            .map(|value| parse_reset_seconds(value, now))
                            .unwrap_or(0);
                        Some(QuotaWindow::from_percent(percent, reset_in_sec))
                    })
                {
                    quota.insert(name.to_owned(), window);
                }
            }
        }
        "token" => {
            let (mut subscription, mut topup) = (BucketAgg::default(), BucketAgg::default());
            for bucket in quota_obj
                .get("credit_buckets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object)
            {
                match bucket.get("type").and_then(Value::as_str) {
                    Some("subscription") => subscription.push(bucket),
                    Some("topup") => topup.push(bucket),
                    _ => {}
                }
            }
            let primary = if subscription.count > 0 {
                Some(subscription)
            } else if topup.count > 0 {
                Some(topup)
            } else {
                None
            };
            if let Some(agg) = primary {
                quota.insert("total".to_owned(), agg.into_window(sub_exp_ms, now));
            } else {
                return Err(reason
                    .unwrap_or("Step Plan token credit buckets unavailable.")
                    .to_owned());
            }
        }
        "none" => {
            return Err(reason
                .unwrap_or("No active Step Plan subscription.")
                .to_owned());
        }
        other => {
            return Err(format!("Unsupported Step Plan family: {other}."));
        }
    }

    if quota.is_empty() {
        return Err("StepFun Step Plan returned no usage windows.".to_owned());
    }
    Ok(quota)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(family: &str, quota: Value) -> Value {
        json!({
            "schema_version": 1,
            "plan": {
                "family": family,
                "name": "Step Plan Pro",
                "subscription": { "expires_at_ms": 1_738_368_000_000_i64 }
            },
            "quota": quota
        })
    }

    #[test]
    fn maps_the_account_fields() {
        let payload = json!({
            "type": "prepaid",
            "balance": 12.75,
            "total_cash_balance": 10.0,
            "total_voucher_balance": 2.75
        });
        let balances = parse_balance(&payload, "CNY").expect("parses");
        assert_eq!(balances["CNY"].total_balance, 12.75);
        assert_eq!(balances["CNY"].topped_up_balance, 10.0);
        assert_eq!(balances["CNY"].granted_balance, 2.75);
    }

    #[test]
    fn missing_balance_field_is_rejected() {
        assert!(parse_balance(&json!({}), "CNY").is_err());
    }

    #[test]
    fn unknown_platforms_are_rejected() {
        assert!(fetch_balance("nonsense", "key", "").is_err());
        assert!(fetch_quota("nonsense", "key", "").is_err());
    }

    #[test]
    fn parses_step_plan_coding_and_token_families() {
        let now = 1_735_689_600;
        let coding = fixture(
            "coding",
            json!({
                "windows": [
                    { "id": "weekly", "limited": true, "used_percent": 65.5, "resets_at_ms": (now + 7200) * 1000 },
                    { "id": "five_hour", "limited": true, "used_percent": 12.0, "resets_at_ms": (now + 3600) * 1000 }
                ]
            }),
        );
        let quota = parse_quota(&coding, now).expect("coding parses");
        assert_eq!(quota["5h"].usage_percent, 12.0);
        assert_eq!(quota["5h"].reset_in_sec, 3600);
        assert_eq!(quota["weekly"].usage_percent, 65.5);

        let token = fixture(
            "token",
            json!({
                "credit_buckets": [
                    { "type": "subscription", "total": "1000000", "remaining": "400000", "resets_at_ms": (now + 86_400) * 1000 },
                    { "type": "topup", "total": "500000", "remaining": "350000" }
                ]
            }),
        );
        let quota = parse_quota(&token, now).expect("token parses");
        assert_eq!(quota.len(), 1);
        assert!((quota["total"].usage_percent - 60.0).abs() < 1e-6);
        assert_eq!(quota["total"].used, Some(600_000.0));
        assert_eq!(quota["total"].cap, Some(1_000_000.0));
        assert_eq!(quota["total"].reset_in_sec, 86_400);
    }

    #[test]
    fn rejects_none_family_and_unsupported_schema() {
        let none = fixture("none", json!({ "reason": "Subscription expired" }));
        assert_eq!(parse_quota(&none, 0).unwrap_err(), "Subscription expired");

        let bad_schema =
            json!({ "schema_version": 2, "plan": { "family": "coding" }, "quota": {} });
        assert!(parse_quota(&bad_schema, 0).is_err());
    }
}
