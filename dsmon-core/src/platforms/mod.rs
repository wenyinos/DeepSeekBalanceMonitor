//! Per-platform API clients and the HTTP plumbing they share.

pub mod codearts;
pub mod command_code;
pub mod deepseek;
pub mod glm;
pub mod kimi;
pub mod mimo;
pub mod minimax;
pub mod opencode_go;
pub mod openrouter;
pub mod status;
pub mod stepfun;

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use reqwest::Proxy;

use crate::config::AppConfig;

/// The largest JSON response body this crate reads (1 MiB).
pub const JSON_BODY_LIMIT: usize = 1024 * 1024;

/// The largest HTML status page body this crate reads (4 MiB).
pub const HTML_BODY_LIMIT: usize = 4 * 1024 * 1024;

/// How long establishing a connection may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

type ClientCache = Mutex<BTreeMap<(String, u64), reqwest::blocking::Client>>;

fn client_cache() -> &'static ClientCache {
    static CACHE: OnceLock<ClientCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Builds or reuses a blocking HTTP client with the given timeout and optional
/// proxy.
///
/// A client owns a TLS session store and a connection pool, so one is kept per
/// `(proxy, timeout)` instead of being rebuilt for every account and poll.
pub fn http_client(
    timeout: Duration,
    http_proxy: &str,
) -> Result<reqwest::blocking::Client, String> {
    install_tls_provider();
    let proxy = http_proxy.trim();
    let key = (proxy.to_owned(), timeout.as_secs());
    {
        let cache = client_cache()
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(client) = cache.get(&key) {
            return Ok(client.clone());
        }
    }

    let mut builder = reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(CONNECT_TIMEOUT);
    if !proxy.is_empty() {
        builder =
            builder.proxy(Proxy::all(proxy).map_err(|error| sanitize_message(&error.to_string()))?);
    }
    let client = builder
        .build()
        .map_err(|error| sanitize_message(&error.to_string()))?;

    let mut cache = client_cache()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    Ok(cache.entry(key).or_insert(client).clone())
}

/// Reads a response body as UTF-8, refusing one longer than `limit` bytes.
pub fn read_limited_text(
    response: reqwest::blocking::Response,
    limit: usize,
) -> Result<String, String> {
    let mut body = Vec::new();
    let mut limited = response.take(limit.saturating_add(1) as u64);
    limited
        .read_to_end(&mut body)
        .map_err(|error| sanitize_message(&error.to_string()))?;
    if body.len() > limit {
        return Err(format!("response body exceeded the {limit}-byte limit"));
    }
    String::from_utf8(body).map_err(|_| "response body is not valid UTF-8".to_owned())
}

/// Installs the TLS provider every client in this crate is built with.
///
/// DeepSeek's status page sits behind an edge that resets the connection of any
/// handshake whose first key exchange group is not the post-quantum hybrid
/// `X25519MLKEM768` — a plain `X25519` hello, and even one offering the hybrid
/// further down the list, is answered with a reset before the server says
/// anything. reqwest's own provider is ring, which has no post-quantum group at
/// all, so the status page could not be read from this program and every
/// reading came back `unknown` (found 2026-09-20). `prefer-post-quantum` puts
/// the hybrid first, which is what browsers send and what that edge accepts.
fn install_tls_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Only fails if a provider was already installed, which is the same
        // outcome this wants.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

/// The proxy to use, honouring the configuration switch.
pub fn effective_proxy(config: &AppConfig) -> &str {
    if config.proxy_enabled {
        config.http_proxy.trim()
    } else {
        ""
    }
}

/// Removes control characters from a value that is about to become an HTTP
/// header token.
pub fn clean_header_token(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .collect()
}

/// Removes credentials that may have been echoed back in an error message.
pub fn redact_secrets(text: &str) -> String {
    let text = redact_named_secrets(text);
    let text = redact_bearer_tokens(&text);
    let text = redact_sk_tokens(&text);
    redact_credentials_in_urls(&text)
}

/// Collapses whitespace, redacts secrets and caps the length of an upstream
/// error message.
pub fn sanitize_message(text: &str) -> String {
    let redacted = redact_secrets(text);
    let cleaned: String = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        "unknown".to_owned()
    } else {
        cleaned.chars().take(120).collect()
    }
}

fn redact_named_secrets(text: &str) -> String {
    const KEYS: [&str; 14] = [
        "authorization",
        "x-api-key",
        "access_token",
        "refresh_token",
        "auth_token",
        "secret_key",
        "api_key",
        "api-key",
        "api key",
        "apikey",
        "password",
        "passwd",
        "token",
        "secret",
    ];

    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut index = 0usize;

    while index < text.len() {
        let mut matched = false;
        for key in KEYS {
            if !lower[index..].starts_with(key) {
                continue;
            }
            if index > 0 && is_identifier_byte(lower.as_bytes()[index - 1]) {
                continue;
            }
            let Some((value_start, value_end)) =
                secret_value_span(text, &lower, index + key.len(), key)
            else {
                continue;
            };
            out.push_str(&text[copied..value_start]);
            out.push_str("[REDACTED]");
            copied = value_end;
            index = value_end;
            matched = true;
            break;
        }
        if matched {
            continue;
        }
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        index += character.len_utf8();
    }

    out.push_str(&text[copied..]);
    out
}

fn secret_value_span(
    text: &str,
    lower: &str,
    mut cursor: usize,
    key: &str,
) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if cursor < bytes.len() && matches!(bytes[cursor], b'"' | b'\'') {
        cursor += 1;
    }
    while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    if cursor >= bytes.len() || !matches!(bytes[cursor], b'=' | b':') {
        return None;
    }
    cursor += 1;
    while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    if cursor >= bytes.len() {
        return None;
    }

    if matches!(bytes[cursor], b'"' | b'\'') {
        let quote = bytes[cursor];
        let start = cursor + 1;
        let mut end = start;
        while end < bytes.len() {
            let character = text[end..].chars().next()?;
            if character == '\\' {
                let next = end + character.len_utf8();
                if next < bytes.len() {
                    let escaped = text[next..].chars().next()?;
                    end = next + escaped.len_utf8();
                    continue;
                }
            }
            if character == quote as char {
                return (end > start).then_some((start, end));
            }
            end += character.len_utf8();
        }
        return (end > start).then_some((start, end));
    }

    let start = cursor;
    let first_end = value_end(text, start);
    if first_end == start {
        return None;
    }
    if key == "authorization" {
        let first = lower[start..first_end].to_ascii_lowercase();
        if matches!(first.as_str(), "bearer" | "basic" | "token") {
            let mut next = skip_whitespace(text, first_end);
            let token_end = value_end(text, next);
            if token_end > next {
                next = token_end;
            }
            return Some((start, next));
        }
    }
    Some((start, first_end))
}

fn value_end(text: &str, start: usize) -> usize {
    let mut end = start;
    for (offset, character) in text[start..].char_indices() {
        if character.is_whitespace()
            || matches!(character, ',' | ';' | ')' | ']' | '}' | '"' | '\'')
        {
            break;
        }
        end = start + offset + character.len_utf8();
    }
    end
}

fn skip_whitespace(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut cursor = start;
    while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
        cursor += 1;
    }
    cursor
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn redact_bearer_tokens(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut index = 0usize;

    while index < text.len() {
        if lower[index..].starts_with("bearer")
            && (index == 0 || !is_identifier_byte(lower.as_bytes()[index - 1]))
        {
            let after = index + "bearer".len();
            let token_start = skip_whitespace(text, after);
            if token_start > after {
                let token_end = value_end(text, token_start);
                if token_end > token_start {
                    out.push_str(&text[copied..token_start]);
                    out.push_str("[REDACTED]");
                    copied = token_end;
                    index = token_end;
                    continue;
                }
            }
        }
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        index += character.len_utf8();
    }

    out.push_str(&text[copied..]);
    out
}

fn redact_sk_tokens(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut index = 0usize;

    while index < text.len() {
        if (lower[index..].starts_with("sk-") || lower[index..].starts_with("tp-"))
            && (index == 0 || !is_identifier_byte(lower.as_bytes()[index - 1]))
        {
            let token_end = value_end(text, index);
            if token_end > index + 3 {
                out.push_str(&text[copied..index]);
                out.push_str("[REDACTED]");
                copied = token_end;
                index = token_end;
                continue;
            }
        }
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        index += character.len_utf8();
    }

    out.push_str(&text[copied..]);
    out
}

fn redact_credentials_in_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut search_from = 0usize;

    while let Some(offset) = text[search_from..].find('@') {
        let at = search_from + offset;
        let mut segment_start = at;
        for (index, character) in text[..at].char_indices().rev() {
            if character.is_whitespace()
                || matches!(
                    character,
                    '"' | '\'' | '(' | ')' | ',' | ';' | '<' | '>' | '=' | '`'
                )
            {
                segment_start = index + character.len_utf8();
                break;
            }
            segment_start = index;
        }

        let mut userinfo_start = segment_start;
        if let Some(scheme) = text[segment_start..at].rfind("://") {
            userinfo_start = segment_start + scheme + 3;
        }

        if userinfo_start >= copied && text[userinfo_start..at].contains(':') {
            out.push_str(&text[copied..userinfo_start]);
            out.push_str("[REDACTED]");
            copied = at + 1;
        }
        search_from = at + 1;
    }

    out.push_str(&text[copied..]);
    out
}

/// Renders a countdown as `2d 3h 4m`, dropping units that are zero.
pub fn format_reset_seconds(seconds: i64) -> String {
    if seconds <= 0 {
        return "now".to_owned();
    }
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let minutes = (seconds % 3600) / 60;

    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days}d"));
    }
    if hours > 0 {
        parts.push(format!("{hours}h"));
    }
    if minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    if parts.is_empty() {
        parts.push(format!("{}s", seconds % 60));
    }
    parts.join(" ")
}

/// Percent-encodes a query parameter value.
pub fn urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// Parses a finite JSON number from either a number or a numeric string.
pub(crate) fn json_f64(value: &serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        serde_json::Value::String(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
        _ => None,
    }
}

/// Seconds until a reset timestamp, accepting RFC 3339 strings, UTC
/// `YYYY-MM-DD HH:MM:SS` strings (MiMo), numeric strings, and second or
/// millisecond epochs. Non-positive values and Go zero dates return `0`.
pub(crate) fn parse_reset_seconds(value: &serde_json::Value, now: i64) -> i64 {
    if let Some(epoch) = value.as_f64() {
        if !epoch.is_finite() || epoch <= 0.0 {
            return 0;
        }
        return epoch_to_reset_seconds(Some(epoch), now);
    }
    if let Some(raw) = value.as_str() {
        let text = raw.trim();
        if text.is_empty() || text.starts_with("0001-") {
            return 0;
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(text) {
            return (dt.timestamp() - now).max(0);
        }
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S") {
            return (naive.and_utc().timestamp() - now).max(0);
        }
        if let Ok(epoch) = text.parse::<f64>() {
            if epoch.is_finite() && epoch > 0.0 {
                return epoch_to_reset_seconds(Some(epoch), now);
            }
        }
    }
    0
}

/// Seconds until an epoch, accepting both second and millisecond values: the
/// platforms are not consistent about which they send.
pub(crate) fn epoch_to_reset_seconds(epoch: Option<f64>, now: i64) -> i64 {
    epoch
        .map(|value| {
            let seconds = if value >= 100_000_000_000.0 {
                (value / 1000.0) as i64
            } else {
                value as i64
            };
            (seconds - now).max(0)
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_countdowns() {
        assert_eq!(format_reset_seconds(0), "now");
        assert_eq!(format_reset_seconds(-5), "now");
        assert_eq!(format_reset_seconds(45), "45s");
        assert_eq!(format_reset_seconds(3_600), "1h");
        assert_eq!(format_reset_seconds(90_061), "1d 1h 1m");
    }

    #[test]
    fn sanitizes_error_messages() {
        assert_eq!(sanitize_message("  "), "unknown");
        assert_eq!(sanitize_message("bad\n  request"), "bad request");
        assert_eq!(sanitize_message(&"x".repeat(500)).chars().count(), 120);
        assert_eq!(
            sanitize_message("Authorization: Bearer secret-token"),
            "Authorization: [REDACTED]"
        );
        assert_eq!(
            sanitize_message("upstream rejected sk-abcdef123456"),
            "upstream rejected [REDACTED]"
        );
        assert_eq!(
            sanitize_message("upstream rejected tp-abcdef123456"),
            "upstream rejected [REDACTED]"
        );
        assert_eq!(
            sanitize_message("proxy http://user:pass@example.com:8080 failed"),
            "proxy http://[REDACTED]example.com:8080 failed"
        );
        assert_eq!(
            sanitize_message(r#"{"api_key":"secret-value","error":"bad"}"#),
            r#"{"api_key":"[REDACTED]","error":"bad"}"#
        );
    }

    #[test]
    fn clean_header_tokens_drop_control_characters() {
        assert_eq!(clean_header_token(" sk-abc\r\n "), "sk-abc");
        assert_eq!(clean_header_token("a\tb\u{7f}c"), "abc");
    }

    #[test]
    fn percent_encodes_query_values() {
        assert_eq!(urlencode("org-1"), "org-1");
        assert_eq!(urlencode("a b&c"), "a%20b%26c");
    }

    #[test]
    fn parses_finite_json_numbers() {
        assert_eq!(json_f64(&serde_json::json!(12.5)), Some(12.5));
        assert_eq!(json_f64(&serde_json::json!(" 42.25 ")), Some(42.25));
        assert_eq!(json_f64(&serde_json::json!("NaN")), None);
        assert_eq!(json_f64(&serde_json::json!("inf")), None);
        assert_eq!(json_f64(&serde_json::json!(null)), None);
        assert_eq!(json_f64(&serde_json::json!(true)), None);
    }

    #[test]
    fn parses_reset_timestamps_across_formats() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .timestamp();

        assert_eq!(
            parse_reset_seconds(&serde_json::json!("2026-12-01T01:30:00Z"), now),
            5400
        );
        assert_eq!(
            parse_reset_seconds(&serde_json::json!("2026-12-01 02:00:00"), now),
            7200
        );
        assert_eq!(
            parse_reset_seconds(&serde_json::json!(now + 3600), now),
            3600
        );
        assert_eq!(
            parse_reset_seconds(&serde_json::json!((now + 3600) * 1000), now),
            3600
        );
        assert_eq!(
            parse_reset_seconds(&serde_json::json!((now + 1800).to_string()), now),
            1800
        );
        assert_eq!(parse_reset_seconds(&serde_json::json!(0), now), 0);
        assert_eq!(parse_reset_seconds(&serde_json::json!(-1), now), 0);
        assert_eq!(
            parse_reset_seconds(&serde_json::json!("0001-01-01T00:00:00Z"), now),
            0
        );
        assert_eq!(parse_reset_seconds(&serde_json::json!("NaN"), now), 0);
    }

    #[test]
    fn proxy_is_used_only_when_enabled() {
        let disabled = AppConfig {
            http_proxy: "http://127.0.0.1:7890".to_owned(),
            ..AppConfig::default()
        };
        assert_eq!(effective_proxy(&disabled), "");
        let enabled = AppConfig {
            http_proxy: "http://127.0.0.1:7890".to_owned(),
            proxy_enabled: true,
            ..AppConfig::default()
        };
        assert_eq!(effective_proxy(&enabled), "http://127.0.0.1:7890");
    }
}
