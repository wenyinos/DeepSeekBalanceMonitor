//! GLM Coding Plan usage and pay-as-you-go balance.
//!
//! One endpoint per region reports a list of limits. Each `TOKENS_LIMIT` (or
//! `CREDIT_LIMIT`) entry carries a `unit` field that identifies its window
//! (`3` = five-hour, `6` = weekly). When `unit` is absent or unrecognized,
//! entries without a `nextResetTime` fill `5h` first and the remainder fall
//! back to reset-time ordering. `TIME_LIMIT` is the monthly tool-call window.

use std::time::Duration;

use chrono::Local;
use reqwest::StatusCode;

use super::{
    clean_header_token, epoch_to_reset_seconds, http_client, json_f64, read_limited_text,
    sanitize_message, JSON_BODY_LIMIT,
};
use crate::model::{Balance, Balances, PackageQuota, QuotaWindow};

const URL_CN: &str = "https://open.bigmodel.cn/api/monitor/usage/quota/limit";
const URL_GLOBAL: &str = "https://api.z.ai/api/monitor/usage/quota/limit";
const BALANCE_URL_CN: &str =
    "https://open.bigmodel.cn/api/biz/account/query-customer-account-report";
const BALANCE_URL_GLOBAL: &str = "https://api.z.ai/api/biz/account/query-customer-account-report";

/// Reads the three windows of a Coding Plan.
pub fn fetch_quota(
    platform: &str,
    api_key: &str,
    http_proxy: &str,
) -> Result<PackageQuota, String> {
    let url = if platform.ends_with("_cn") {
        URL_CN
    } else {
        URL_GLOBAL
    };

    let body = fetch_glm_json(url, api_key, http_proxy, "GLM")?;
    read_quota(&body, Local::now().timestamp())
}

/// Reads the pay-as-you-go account balance.
pub fn fetch_balance(platform: &str, api_key: &str, http_proxy: &str) -> Result<Balances, String> {
    let (url, currency) = match platform {
        "glm_payg_cn" => (BALANCE_URL_CN, "CNY"),
        "glm_payg_global" => (BALANCE_URL_GLOBAL, "USD"),
        other => return Err(format!("GLM has no balance endpoint for {other}")),
    };

    let body = fetch_glm_json(url, api_key, http_proxy, "GLM")?;
    parse_balance(&body, currency)
}

/// Sends a GLM GET using the bare key first and retrying once with `Bearer`
/// when the endpoint replies `401 Unauthorized`.
fn fetch_glm_json(
    url: &str,
    api_key: &str,
    http_proxy: &str,
    label: &str,
) -> Result<serde_json::Value, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let key = clean_header_token(api_key);
    let mut response = send(&client, url, &key)?;

    if response.status() == StatusCode::UNAUTHORIZED {
        response = send(&client, url, &format!("Bearer {key}"))?;
    }

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err(format!("{label} authentication failed (401 Unauthorized)."));
    }
    if status == StatusCode::FORBIDDEN {
        return Err(format!("{label} access denied (403 Forbidden)."));
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "{label} API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("{label} response read failed: {error}"))?;
    serde_json::from_str(&text).map_err(|error| {
        format!(
            "{label} JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })
}

fn send(
    client: &reqwest::blocking::Client,
    url: &str,
    authorization: &str,
) -> Result<reqwest::blocking::Response, String> {
    client
        .get(url)
        .header("Accept", "application/json")
        .header("Accept-Language", "en-US,en")
        .header("Authorization", authorization)
        .send()
        .map_err(|error| {
            format!(
                "GLM request failed: {}",
                sanitize_message(&error.to_string())
            )
        })
}

/// One entry of the limits list.
#[derive(Debug, Default, serde::Deserialize)]
struct ApiLimit {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    unit: Option<i64>,
    #[serde(default, deserialize_with = "crate::model::deserialize_number")]
    percentage: f64,
    #[serde(
        rename = "nextResetTime",
        default,
        deserialize_with = "crate::model::deserialize_optional_number"
    )]
    next_reset_time: Option<f64>,
}

/// Explicit window classification based on GLM's `unit` field.
enum GlmWindow {
    FiveHour,
    Weekly,
}

fn classify_window(unit: Option<i64>) -> Option<GlmWindow> {
    match unit {
        Some(3) => Some(GlmWindow::FiveHour),
        Some(6) => Some(GlmWindow::Weekly),
        _ => None,
    }
}

/// Detects the business-level error returned by pay-as-you-go keys that have
/// no Coding Plan subscription.
fn is_no_coding_plan_message(message: &str) -> bool {
    let lower = message.to_lowercase();
    let compact: String = lower
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '_' && *character != '-')
        .collect();
    compact.contains("codingplan")
        && [
            "不存在",
            "没有",
            "未开通",
            "not exist",
            "not found",
            "not have",
            "doesn't have",
            "no coding plan",
            "not subscribed",
        ]
        .iter()
        .any(|keyword| lower.contains(keyword))
}

fn check_envelope(body: &serde_json::Value) -> Result<(), String> {
    let success = body.get("success").and_then(|value| value.as_bool());
    let code = body.get("code").and_then(|value| value.as_i64());

    let failed = match (code, success) {
        (_, Some(false)) => true,
        (Some(c), _) => !matches!(c, 0 | 200),
        (None, Some(true)) => false,
        (None, None) => true,
    };
    if !failed {
        return Ok(());
    }

    let message = body
        .get("msg")
        .or_else(|| body.get("message"))
        .and_then(|value| value.as_str())
        .unwrap_or("no reason given");
    let code_label = code.unwrap_or(-1);
    if is_no_coding_plan_message(message) {
        return Err(format!(
            "GLM API error {code_label}: {message} (no Coding Plan subscription; use GLM Balance instead)"
        ));
    }
    Err(format!(
        "GLM API error {code_label}: {}",
        sanitize_message(message)
    ))
}

/// Turns a balance response body into a single-currency `Balances` map.
fn parse_balance(body: &serde_json::Value, currency: &str) -> Result<Balances, String> {
    check_envelope(body)?;
    let data = body
        .get("data")
        .filter(|value| value.is_object())
        .unwrap_or(body);
    let available = data
        .get("availableBalance")
        .and_then(json_f64)
        .or_else(|| data.get("balance").and_then(json_f64))
        .ok_or_else(|| "GLM balance response missing availableBalance/balance.".to_owned())?;
    let clamped = available.max(0.0);

    let mut balances = Balances::new();
    balances.insert(
        currency.to_owned(),
        Balance {
            total_balance: clamped,
            granted_balance: 0.0,
            topped_up_balance: clamped,
        },
    );
    Ok(balances)
}

/// Turns a response body into the windows, or says why it cannot.
fn read_quota(body: &serde_json::Value, now: i64) -> Result<PackageQuota, String> {
    check_envelope(body)?;

    let limits: Vec<ApiLimit> = body
        .get("data")
        .and_then(|data| data.get("limits"))
        .and_then(|limits| serde_json::from_value(limits.clone()).ok())
        .unwrap_or_default();
    if limits.is_empty() {
        return Err("GLM API returned no usage windows.".to_owned());
    }

    let mut five_hour: Option<QuotaWindow> = None;
    let mut weekly: Option<QuotaWindow> = None;
    let mut unclassified: Vec<(Option<i64>, QuotaWindow)> = Vec::new();

    for limit in &limits {
        if !(limit.kind.eq_ignore_ascii_case("TOKENS_LIMIT")
            || limit.kind.eq_ignore_ascii_case("CREDIT_LIMIT"))
        {
            continue;
        }
        let window = window_of(limit, now);
        let reset_key = limit.next_reset_time.map(|value| value as i64);
        match classify_window(limit.unit) {
            Some(GlmWindow::FiveHour) if five_hour.is_none() => five_hour = Some(window),
            Some(GlmWindow::Weekly) if weekly.is_none() => weekly = Some(window),
            _ => unclassified.push((reset_key, window)),
        }
    }

    // Entries missing a reset timestamp sort first so a 0%-used 5h window
    // takes `5h` before the weekly bucket.
    unclassified.sort_by_key(|(reset, _)| (reset.is_some(), reset.unwrap_or(i64::MIN)));
    let mut fallback = unclassified.into_iter().map(|(_, window)| window);

    let mut quota = PackageQuota::new();
    for (name, slot) in [("5h", five_hour), ("weekly", weekly)] {
        if let Some(window) = slot.or_else(|| fallback.next()) {
            quota.insert(name.to_owned(), window);
        }
    }

    // The monthly window counts tool calls, and stands alone.
    if let Some(limit) = limits
        .iter()
        .find(|limit| limit.kind.eq_ignore_ascii_case("TIME_LIMIT"))
    {
        quota.insert("monthly".to_owned(), window_of(limit, now));
    }

    if quota.is_empty() {
        return Err("GLM API returned no usage windows.".to_owned());
    }
    Ok(quota)
}

fn window_of(limit: &ApiLimit, now: i64) -> QuotaWindow {
    QuotaWindow::from_percent(
        limit.percentage,
        epoch_to_reset_seconds(limit.next_reset_time, now),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(limits: serde_json::Value) -> serde_json::Value {
        serde_json::json!({ "code": 0, "success": true, "data": { "limits": limits } })
    }

    #[test]
    fn the_token_windows_are_read_in_order_and_the_time_window_is_monthly() {
        let body = body(serde_json::json!([
            { "type": "TOKENS_LIMIT", "percentage": 12.0 },
            { "type": "TOKENS_LIMIT", "percentage": 34.0 },
            { "type": "TIME_LIMIT", "percentage": 56.0 }
        ]));

        let quota = read_quota(&body, 0).expect("the body parses");
        assert_eq!(quota["5h"].usage_percent, 12.0);
        assert_eq!(quota["weekly"].usage_percent, 34.0);
        assert_eq!(quota["monthly"].usage_percent, 56.0);
        assert_eq!(quota["5h"].percent_remaining, 88.0);
    }

    #[test]
    fn unit_field_overrides_order_and_reset_time() {
        let body = body(serde_json::json!([
            { "type": "TOKENS_LIMIT", "unit": 6, "number": 7, "percentage": 42.0, "nextResetTime": 1_000_003_600_000_i64 },
            { "type": "TOKENS_LIMIT", "unit": 3, "number": 5, "percentage": 1.0,  "nextResetTime": 1_000_018_000_000_i64 }
        ]));

        let quota = read_quota(&body, 1_000_000_000).expect("the body parses");
        assert_eq!(quota["5h"].usage_percent, 1.0);
        assert_eq!(quota["weekly"].usage_percent, 42.0);
    }

    #[test]
    fn weekly_unit_six_number_one_and_credit_limit_are_supported() {
        let body = serde_json::json!({
            "success": true,
            "data": {
                "limits": [
                    { "type": "credit_limit", "unit": 6, "number": 1, "percentage": 30.0 },
                    { "type": "Tokens_Limit", "unit": 3, "number": 5, "percentage": 10.0 },
                    { "type": "time_limit", "percentage": 5.0 }
                ]
            }
        });

        let quota = read_quota(&body, 0).expect("missing code with success=true parses");
        assert_eq!(quota["5h"].usage_percent, 10.0);
        assert_eq!(quota["weekly"].usage_percent, 30.0);
        assert_eq!(quota["monthly"].usage_percent, 5.0);
    }

    #[test]
    fn missing_reset_time_fills_five_hour_before_weekly() {
        let body = body(serde_json::json!([
            { "type": "TOKENS_LIMIT", "percentage": 25.0, "nextResetTime": 2_000_000_000_000_i64 },
            { "type": "TOKENS_LIMIT", "percentage": 0.0 }
        ]));

        let quota = read_quota(&body, 0).expect("the body parses");
        assert_eq!(quota["5h"].usage_percent, 0.0);
        assert_eq!(quota["weekly"].usage_percent, 25.0);
    }

    #[test]
    fn a_plan_without_a_time_limit_still_reads_its_token_windows() {
        let body = body(serde_json::json!([{ "type": "TOKENS_LIMIT", "percentage": 5.0 }]));

        let quota = read_quota(&body, 0).expect("the body parses");
        assert_eq!(quota.len(), 1);
        assert!(quota.contains_key("5h"));
        assert!(!quota.contains_key("weekly"), "no second entry, no window");
    }

    #[test]
    fn a_millisecond_reset_time_is_read_as_milliseconds() {
        let now = 1_767_225_600;
        let body = body(serde_json::json!([
            { "type": "TOKENS_LIMIT", "percentage": 1.0,
              "nextResetTime": ((now + 7200) as f64) * 1000.0 }
        ]));

        assert_eq!(read_quota(&body, now).unwrap()["5h"].reset_in_sec, 7200);
    }

    #[test]
    fn a_failed_response_is_an_error_rather_than_an_empty_reading() {
        let refused =
            serde_json::json!({ "code": 401, "success": false, "msg": "invalid api key" });
        let error = read_quota(&refused, 0).expect_err("a failure is an error");
        assert!(error.contains("invalid api key"), "{error}");

        let no_plan = serde_json::json!({
            "code": 500,
            "success": false,
            "msg": "当前用户不存在coding plan"
        });
        let error = read_quota(&no_plan, 0).expect_err("no plan is an error");
        assert!(error.contains("GLM Balance"), "{error}");

        let ok = serde_json::json!({ "code": 200, "success": true, "data": { "limits": [
            { "type": "TOKENS_LIMIT", "percentage": 3.0 }] } });
        assert!(read_quota(&ok, 0).is_ok());
    }

    #[test]
    fn a_server_code_or_false_success_is_an_error() {
        let limits = serde_json::json!([
            { "type": "TOKENS_LIMIT", "percentage": 3.0 }
        ]);

        let server_error = serde_json::json!({
            "code": 500,
            "success": true,
            "msg": "upstream failure",
            "data": { "limits": limits }
        });
        let error = read_quota(&server_error, 0).expect_err("code must be 0 or 200");
        assert!(error.contains("500"), "{error}");
        assert!(error.contains("upstream failure"), "{error}");

        let unsuccessful = serde_json::json!({
            "code": 0,
            "success": false,
            "msg": "quota unavailable",
            "data": { "limits": limits }
        });
        let error = read_quota(&unsuccessful, 0).expect_err("success must be true");
        assert!(error.contains("quota unavailable"), "{error}");
    }

    #[test]
    fn an_empty_list_is_an_error() {
        assert!(read_quota(&body(serde_json::json!([])), 0).is_err());
        assert!(read_quota(&serde_json::json!({ "code": 0, "success": true }), 0).is_err());
    }

    #[test]
    fn parses_payg_balance_preferring_available_balance() {
        let primary = serde_json::json!({
            "code": 200,
            "success": true,
            "data": { "balance": "120.5", "availableBalance": "95.25" }
        });
        let balances = parse_balance(&primary, "CNY").expect("balance parses");
        assert_eq!(balances["CNY"].total_balance, 95.25);

        let fallback = serde_json::json!({
            "success": true,
            "data": { "balance": 12.0 }
        });
        let balances = parse_balance(&fallback, "USD").expect("fallback balance parses");
        assert_eq!(balances["USD"].total_balance, 12.0);

        let err = serde_json::json!({ "success": false, "msg": "bad key" });
        assert!(parse_balance(&err, "CNY").is_err());
        assert!(parse_balance(&serde_json::json!({ "success": true, "data": {} }), "CNY").is_err());
    }
}
