//! OpenRouter balance endpoint.
//!
//! Prefers `/api/v1/credits` (management keys). When a regular inference key
//! receives `403 Forbidden`, falls back to `/api/v1/key` to read that key's
//! remaining cap when one is configured.

use std::time::Duration;

use reqwest::StatusCode;
use serde_json::Value;

use super::{
    clean_header_token, http_client, json_f64, read_limited_text, sanitize_message, JSON_BODY_LIMIT,
};
use crate::model::{Balance, Balances};

const CREDITS_URL: &str = "https://openrouter.ai/api/v1/credits";
const KEY_URL: &str = "https://openrouter.ai/api/v1/key";

/// Reads the account balance from `/credits`, or falls back to `/key` for
/// inference keys that receive `403 Forbidden`.
pub fn fetch_balance(_platform: &str, api_key: &str, proxy: &str) -> Result<Balances, String> {
    let client = http_client(Duration::from_secs(10), proxy)?;
    let token = clean_header_token(api_key);
    let response = client
        .get(CREDITS_URL)
        .header("Accept", "application/json")
        .bearer_auth(&token)
        .send()
        .map_err(|error| {
            format!(
                "OpenRouter request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err("OpenRouter rejected the API key (401 Unauthorized).".to_owned());
    }
    if status == StatusCode::FORBIDDEN {
        return fetch_key_balance(&client, &token);
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "OpenRouter API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("OpenRouter response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "OpenRouter JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_credits_balance(&body)
}

fn fetch_key_balance(client: &reqwest::blocking::Client, token: &str) -> Result<Balances, String> {
    let response = client
        .get(KEY_URL)
        .header("Accept", "application/json")
        .bearer_auth(token)
        .send()
        .map_err(|error| {
            format!(
                "OpenRouter key request failed: {}",
                sanitize_message(&error.to_string())
            )
        })?;

    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(
            "OpenRouter rejected the key; check the key or use a management key.".to_owned(),
        );
    }
    if !status.is_success() {
        let text = read_limited_text(response, JSON_BODY_LIMIT).unwrap_or_default();
        return Err(format!(
            "OpenRouter key API error {status}: {}",
            sanitize_message(&text)
        ));
    }

    let text = read_limited_text(response, JSON_BODY_LIMIT)
        .map_err(|error| format!("OpenRouter key response read failed: {error}"))?;
    let body: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "OpenRouter key JSON parse failed: {}",
            sanitize_message(&error.to_string())
        )
    })?;
    parse_key_balance(&body)
}

fn parse_credits_balance(body: &Value) -> Result<Balances, String> {
    let data = body
        .get("data")
        .filter(|value| value.is_object())
        .unwrap_or(body);
    let (Some(total_credits), Some(total_usage)) = (
        data.get("total_credits").and_then(json_f64),
        data.get("total_usage").and_then(json_f64),
    ) else {
        return Err("Missing or invalid OpenRouter credit amounts.".to_owned());
    };

    let remaining = total_credits - total_usage;
    if !remaining.is_finite() {
        return Err("Invalid OpenRouter credit balance.".to_owned());
    }

    let mut balances = Balances::new();
    balances.insert(
        "USD".to_owned(),
        Balance {
            total_balance: remaining.max(0.0),
            granted_balance: 0.0,
            topped_up_balance: total_credits.max(0.0),
        },
    );
    Ok(balances)
}

fn parse_key_balance(body: &Value) -> Result<Balances, String> {
    let data = body
        .get("data")
        .filter(|value| value.is_object())
        .or_else(|| body.is_object().then_some(body))
        .ok_or_else(|| "Missing OpenRouter key data.".to_owned())?;

    let _usage = data
        .get("usage")
        .and_then(json_f64)
        .ok_or_else(|| "Missing or invalid OpenRouter key usage.".to_owned())?;

    let limit = match data.get("limit") {
        None | Some(Value::Null) => None,
        Some(value) => {
            Some(json_f64(value).ok_or_else(|| "Invalid OpenRouter key limit.".to_owned())?)
        }
    };
    let remaining = match data.get("limit_remaining") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            json_f64(value).ok_or_else(|| "Invalid OpenRouter key limit_remaining.".to_owned())?,
        ),
    };

    if limit.is_some() != remaining.is_some() {
        return Err("Inconsistent OpenRouter key limit fields.".to_owned());
    }
    let (Some(limit), Some(remaining)) = (limit, remaining) else {
        return Err(
            "OpenRouter inference key has no credit limit set; set a limit or use a management key."
                .to_owned(),
        );
    };

    let mut balances = Balances::new();
    balances.insert(
        "USD".to_owned(),
        Balance {
            total_balance: remaining.max(0.0),
            granted_balance: 0.0,
            topped_up_balance: limit.max(0.0),
        },
    );
    Ok(balances)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_balance_is_credits_minus_usage() {
        let balances =
            parse_credits_balance(&json!({"data":{"total_credits":25.0,"total_usage":4.5}}))
                .expect("parses");
        assert_eq!(balances["USD"].total_balance, 20.5);
        assert_eq!(balances["USD"].topped_up_balance, 25.0);
    }

    #[test]
    fn spend_beyond_the_credits_does_not_go_negative() {
        let balances =
            parse_credits_balance(&json!({"data":{"total_credits":5.0,"total_usage":7.5}}))
                .expect("parses");
        assert_eq!(balances["USD"].total_balance, 0.0);
        assert!(parse_credits_balance(&json!({"data":{}})).is_err());
    }

    #[test]
    fn key_fallback_reads_capped_keys_and_explains_uncapped_ones() {
        let capped = json!({"data":{"usage": 3.5, "limit": 10.0, "limit_remaining": 6.5}});
        let balances = parse_key_balance(&capped).expect("capped key parses");
        assert_eq!(balances["USD"].total_balance, 6.5);
        assert_eq!(balances["USD"].topped_up_balance, 10.0);

        let uncapped = json!({"data":{"usage": 3.5, "limit": null, "limit_remaining": null}});
        let err = parse_key_balance(&uncapped).expect_err("uncapped key errors");
        assert!(err.contains("management key"), "{err}");

        let mismatched = json!({"data":{"usage": 3.5, "limit": 10.0, "limit_remaining": null}});
        assert!(parse_key_balance(&mismatched).is_err());
    }
}
