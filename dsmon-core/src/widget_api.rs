//! The local data interface the desktop widget reads.
//!
//! The widget is a program of its own: it renders what it is given here, never
//! talks to a provider, never opens the database and never touches a key. The
//! contract — endpoints, fields, invariants — is written down in
//! `docs/INTERFACES.md`, which is also what a second implementation has to
//! follow.
//!
//! Two rules from there shape this module: the socket is bound to the loopback
//! address and nothing else, and nothing that leaves over it is a secret. There
//! is no authentication either: a local user who could reach this port can read
//! the database file directly, so a token would add surface and no safety.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::catalog::{self, Mode};
use crate::config::AppConfig;
use crate::history;
use crate::monitor::{MonitorHandle, Subscription};

use crate::{storage, time};

/// Port the widget reads from.
///
/// Fixed rather than discovered: the widget has no place to look a port up, and
/// 1.x's Rainmeter interface sits on 17654, so the two builds can run beside
/// each other.
pub const PORT: u16 = 18964;

/// Version of the payload format. A client that does not know a version says so
/// instead of pretending the connection failed.
pub const VERSION: u32 = 3;

/// How many days of balance history the widget may ask for, matching the
/// history page's ranges.
pub const DAYS: [u64; 3] = [1, 7, 30];
const DEFAULT_DAYS: u64 = 7;

/// Days of subscription history behind the activity heat map.
const HEATMAP_DAYS: u64 = 36;

/// Points kept per `series`. A month of readings is thousands of points and the
/// widget draws a forty-pixel sparkline: sending them all would put tens of
/// kilobytes on a request that runs every two seconds.
const MAX_SERIES_POINTS: usize = 240;

/// A read or write that stalls longer than this is given up on, so one stuck
/// client cannot hold the serving thread.
const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Upper bound for one request line or header line, and for the whole request
/// head. A client cannot keep the server reading forever by streaming headers.
const MAX_LINE_BYTES: usize = 8 * 1024;
const MAX_REQUEST_BYTES: usize = 8 * 1024;

/// How many header lines are drained at most.
const MAX_HEADER_LINES: usize = 64;

/// Deadline for one complete request: reading, building the answer and writing
/// it back all count against the same clock.
const REQUEST_DEADLINE: Duration = Duration::from_secs(5);

/// Connections served at the same time; further connections are refused rather
/// than piling up threads.
const MAX_CONCURRENT_CONNECTIONS: usize = 4;

/// `/check` asks for a poll at most once per this many seconds.
const CHECK_COOLDOWN_SECS: i64 = 5;

/// Largest response body the client accepts from the application.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

// ---------------------------------------------------------------------------
// The payload
// ---------------------------------------------------------------------------

/// Everything the widget draws one frame from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Payload {
    pub version: u32,
    pub provider: Provider,
    pub generated_at: String,
    /// Language the application is using, for clients that do not read the
    /// configuration themselves.
    pub lang: String,
    pub checking: bool,
    pub service_status: String,
    /// When the last successful poll happened, formatted for display.
    pub last_check_at: Option<String>,
    /// How long ago that was, in seconds.
    pub last_check_sec: Option<i64>,
    /// What today has cost so far, when there is anything to compare.
    pub today_spend: Option<Spend>,
    pub platforms: Vec<Platform>,
}

/// What one account has spent today, for the card that shows it.
///
/// Only the balance providers have a figure: it is the day's first reading
/// against its last, which is what the application works out for its own
/// alerts as well.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spend {
    /// The platform the figure belongs to.
    pub platform: String,
    /// The account the figure belongs to; empty in payloads written before
    /// accounts existed.
    pub account_id: String,
    pub currency: String,
    pub amount: f64,
}

/// Who is answering.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    pub name: String,
    pub version: String,
}

/// One platform's readings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Platform {
    /// The catalog key of the platform this account belongs to.
    pub key: String,
    /// The account's own id, stable across reads.
    pub account_id: String,
    /// The account's name, as the settings page shows it. Empty for a client
    /// that predates accounts.
    pub account_name: String,
    pub display: String,
    /// `payg` for a balance, `package` for quota windows.
    pub kind: String,
    pub balances: Vec<BalanceEntry>,
    pub rate: Option<Rate>,
    pub windows: Vec<Window>,
    /// The platform's own status-page indicator, when it has a status page
    /// (DeepSeek and MiniMax); absent for providers without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_status: Option<String>,
    pub series: Vec<Point>,
    pub daily: Vec<Day>,
    /// What this account has spent today, when there is a figure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_spend: Option<Spend>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BalanceEntry {
    pub currency: String,
    pub total_balance: f64,
    pub topped_up_balance: f64,
    pub granted_balance: f64,
}

/// The burn rate, as the status page shows it: a seven-day average.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rate {
    pub hourly_rate: f64,
    pub busy_hours_left: f64,
    pub currency: String,
}

/// One quota window. The name is an i18n key: the client translates it, so the
/// wording has a single source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    pub name_key: String,
    pub usage_percent: f64,
    pub reset_in_sec: i64,
}

/// A point of the balance curve: epoch seconds and the total at that moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub t: i64,
    pub v: f64,
}

/// One day of the activity heat map. `weekday` is 0 for Monday, so the client
/// can lay the days out without a date library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub date: String,
    pub used: f64,
    pub weekday: u32,
}

/// Builds the payload for one request.
///
/// `days` only affects `series`; the rate is the same seven-day figure the
/// status page shows, and clients are told not to recompute it.
pub fn payload(snapshot: &crate::monitor::Snapshot, config: &AppConfig, days: u64) -> Payload {
    let days = if DAYS.contains(&days) {
        days
    } else {
        DEFAULT_DAYS
    };
    let configured = storage::configured_secret_keys().unwrap_or_default();
    let platforms: Vec<Platform> = crate::accounts::widget_accounts(config)
        .into_iter()
        .filter(|account| catalog::find(&account.platform).is_some_and(|meta| meta.implemented))
        .filter(|account| configured.contains(&account.id))
        .map(|account| platform(snapshot, account, days))
        .collect();

    // Kept at the top level for clients that read the single figure of v2;
    // an account's own figure is on its entry. It follows the same filtered,
    // configured order the entries do.
    let today_spend = platforms
        .iter()
        .find_map(|platform| platform.today_spend.clone());

    Payload {
        version: VERSION,
        provider: Provider {
            name: "dsmon2".to_owned(),
            version: crate::VERSION.to_owned(),
        },
        generated_at: time::now(),
        lang: config.ui_language.clone(),
        checking: snapshot.checking,
        service_status: snapshot.service_status.clone(),
        last_check_at: snapshot.last_check.map(time::format_local),
        last_check_sec: snapshot
            .last_check
            .map(|checked| (Local::now() - checked).num_seconds().max(0)),
        today_spend,
        platforms,
    }
}

fn platform(
    snapshot: &crate::monitor::Snapshot,
    account: &crate::config::AccountConfig,
    days: u64,
) -> Platform {
    let Some(meta) = catalog::find(&account.platform) else {
        return Platform::default();
    };
    let mut platform = Platform {
        key: meta.key.to_owned(),
        account_id: account.id.clone(),
        account_name: if account.name.trim().is_empty() {
            meta.display_name.to_owned()
        } else {
            account.name.clone()
        },
        display: meta.display_name.to_owned(),
        kind: meta.mode.as_config().to_owned(),
        // Only the providers with a status page of their own carry one; the
        // status line is drawn from it (or not at all).
        service_status: snapshot.platform_status.get(meta.key).cloned(),
        today_spend: snapshot
            .today_spend
            .get(&account.id)
            .map(|(currency, amount)| Spend {
                platform: meta.key.to_owned(),
                account_id: account.id.clone(),
                currency: currency.clone(),
                amount: *amount,
            }),
        ..Platform::default()
    };

    match meta.mode {
        Mode::Payg => {
            let balances = snapshot.balances.get(&account.id);
            let preferred_currency = balances
                .and_then(|balances| crate::model::preferred_balance(balances))
                .map(|(currency, _)| currency.clone());
            if let Some(balances) = balances {
                platform.balances = balances
                    .iter()
                    .map(|(currency, balance)| BalanceEntry {
                        currency: currency.clone(),
                        total_balance: balance.total_balance,
                        topped_up_balance: balance.topped_up_balance,
                        granted_balance: balance.granted_balance,
                    })
                    .collect();
                if let Some(index) = platform
                    .balances
                    .iter()
                    .position(|entry| Some(&entry.currency) == preferred_currency.as_ref())
                {
                    platform.balances.swap(0, index);
                }
            }
            platform.rate = snapshot
                .consumption_rates
                .get(&account.id)
                .map(|rate| Rate {
                    hourly_rate: rate.hourly_rate,
                    busy_hours_left: rate.busy_hours_left,
                    currency: rate.currency.clone(),
                });
            platform.series = balance_series(&account.id, days, preferred_currency.as_deref());
        }
        Mode::Package => {
            // A window the provider does not report is left out; the client
            // draws the ones it gets and nothing for the rest, which keeps
            // "not offered" apart from "zero used".
            if let Some(Subscription::Loaded(quota)) = snapshot.packages.get(&account.id) {
                platform.windows = meta
                    .windows
                    .iter()
                    .filter_map(|name| {
                        quota.get(*name).map(|window| Window {
                            name_key: catalog::window_label_key(name).to_owned(),
                            usage_percent: window.usage_percent,
                            reset_in_sec: window.reset_in_sec,
                        })
                    })
                    .collect();
            }
            let window = match snapshot.packages.get(&account.id) {
                Some(Subscription::Loaded(quota)) => crate::model::main_window(quota),
                _ => None,
            };
            if let Some(window) = window {
                platform.daily = activity(&account.id, meta.key, window);
            }
        }
    }

    platform
}

/// The balance curve over `days`, restricted to the preferred currency and
/// thinned to what a sparkline needs.
fn balance_series(account_id: &str, days: u64, currency: Option<&str>) -> Vec<Point> {
    let Some(currency) = currency else {
        return Vec::new();
    };
    let records = match history::recent_records(account_id, days, Some(currency), 20_000) {
        Ok(records) => records,
        Err(_) => return Vec::new(),
    };
    let points: Vec<Point> = records
        .iter()
        .filter_map(|record| {
            let moment = time::parse_local(&record.timestamp)?;
            Some(Point {
                t: moment.timestamp(),
                v: record.total,
            })
        })
        .collect();
    thinned(points)
}

/// Evenly thins a series to at most `MAX_SERIES_POINTS`, keeping the last
/// point.
fn thinned(points: Vec<Point>) -> Vec<Point> {
    if points.len() <= MAX_SERIES_POINTS {
        return points;
    }
    let last = points.len() - 1;
    let step = points.len().div_ceil(MAX_SERIES_POINTS);
    let mut kept: Vec<Point> = points
        .iter()
        .enumerate()
        .filter(|(index, _)| index % step == 0 && *index != last)
        .map(|(_, point)| point.clone())
        .collect();
    if kept.len() > MAX_SERIES_POINTS - 1 {
        kept.truncate(MAX_SERIES_POINTS - 1);
    }
    kept.push(points[last].clone());
    kept
}

/// Per-day consumption, as the heat map draws it.
fn activity(account_id: &str, provider: &str, window: &str) -> Vec<Day> {
    let points =
        match storage::subscription_usage_history(account_id, provider, window, HEATMAP_DAYS) {
            Ok(points) => points,
            Err(_) => return Vec::new(),
        };
    history::daily_usage(&points)
        .into_iter()
        .map(|usage| Day {
            weekday: NaiveDate::parse_from_str(&usage.date, "%Y-%m-%d")
                .map(|date| date.weekday().num_days_from_monday())
                .unwrap_or(0),
            date: usage.date,
            used: usage.used,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Serving
// ---------------------------------------------------------------------------

/// A running interface. Dropping it closes the socket and ends the thread.
pub struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    port: u16,
}

impl Server {
    /// Address the interface answers on.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The thread is parked in `accept`, so it is woken with a connection of
        // its own rather than waited for.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts serving. Binding happens here rather than in the thread so a port
/// that cannot be taken is reported to the caller, which logs it and carries on
/// without the interface.
pub fn start(handle: MonitorHandle) -> Result<Server, String> {
    start_on(handle, PORT)
}

/// Starts serving on `port`, with 0 meaning "any free one" — which is how the
/// tests get a socket without fighting a running application for 18964.
fn start_on(handle: MonitorHandle, port: u16) -> Result<Server, String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|error| {
        format!("the local interface could not listen on 127.0.0.1:{port}: {error}")
    })?;
    let port = listener
        .local_addr()
        .map(|address| address.port())
        .unwrap_or(port);
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let cache: ResponseCache = Arc::new(Mutex::new(None));
    let last_check = Arc::new(AtomicI64::new(0));
    let active = Arc::new(AtomicUsize::new(0));

    let thread = thread::Builder::new()
        .name("dsmon-widget-api".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                // Reserve one of the four slots before spawning anything; a
                // busy or stalled client is turned away instead of growing a
                // thread per connection.
                if active
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                        (count < MAX_CONCURRENT_CONNECTIONS).then_some(count + 1)
                    })
                    .is_err()
                {
                    drop(stream);
                    continue;
                }
                let guard = ActiveGuard(Arc::clone(&active));
                let connection_handle = handle.clone();
                let connection_cache = Arc::clone(&cache);
                let connection_last_check = Arc::clone(&last_check);
                let _ = thread::Builder::new()
                    .name("dsmon-widget-api-conn".to_owned())
                    .spawn(move || {
                        let _guard = guard;
                        let mut stream = stream;
                        let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                        let _ = serve_one(
                            &connection_handle,
                            &mut stream,
                            &connection_cache,
                            &connection_last_check,
                        );
                    });
            }
        })
        .map_err(|error| error.to_string())?;

    Ok(Server {
        stop,
        thread: Some(thread),
        port,
    })
}

/// Keeps the concurrent-connection counter honest even if a handler panics.
struct ActiveGuard(Arc<AtomicUsize>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn serve_one(
    handle: &MonitorHandle,
    stream: &mut TcpStream,
    cache: &ResponseCache,
    last_check: &AtomicI64,
) -> std::io::Result<()> {
    let deadline = Instant::now() + REQUEST_DEADLINE;
    let head = match read_request_head(stream, deadline) {
        Ok(Some(head)) => head,
        Ok(None) => return Ok(()),
        Err(HeadError::TooLarge) => {
            return respond(
                stream,
                "400 Bad Request",
                r#"{"error":"request too large"}"#,
                deadline,
            );
        }
        Err(HeadError::BadRequest) => {
            return respond(
                stream,
                "400 Bad Request",
                r#"{"error":"malformed request"}"#,
                deadline,
            );
        }
        Err(HeadError::Timeout) => return Ok(()),
        Err(HeadError::Io(error)) => return Err(error),
    };

    match parse_request(&head.line, &head.host) {
        Request::Status { days } => {
            let body = cached_response(handle, cache, days);
            respond(stream, "200 OK", &body, deadline)
        }
        Request::Check { days } => {
            // Asked for a poll, but answered straight away: the widget shows the
            // reading it has and picks the new one up on its next request. A
            // busy widget asking every couple of seconds must not queue a poll
            // each time.
            if refresh_allowed(last_check, Local::now().timestamp()) {
                handle.refresh();
            }
            let body = cached_response(handle, cache, days);
            respond(stream, "200 OK", &body, deadline)
        }
        Request::NotFound => respond(
            stream,
            "404 Not Found",
            r#"{"error":"unknown path"}"#,
            deadline,
        ),
        Request::NotAllowed => respond(
            stream,
            "405 Method Not Allowed",
            r#"{"error":"only GET is served"}"#,
            deadline,
        ),
        Request::Forbidden => respond(
            stream,
            "403 Forbidden",
            r#"{"error":"host not allowed"}"#,
            deadline,
        ),
    }
}

/// Refreshes are rate-limited so a widget polling every two seconds cannot
/// flood the poller: the slot is claimed atomically, and only the request that
/// wins it asks for a poll.
fn refresh_allowed(last_check: &AtomicI64, now: i64) -> bool {
    let previous = last_check.load(Ordering::Relaxed);
    if now.saturating_sub(previous) < CHECK_COOLDOWN_SECS {
        return false;
    }
    last_check
        .compare_exchange(previous, now, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
}

/// Serialized answers, keyed by the snapshot revision and the configuration
/// file's mtime. A hit skips loading the configuration and every database
/// query the payload builder makes.
type ResponseCache = Arc<Mutex<Option<(CacheKey, String)>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    revision: u64,
    config_mtime: Option<SystemTime>,
    days: u64,
}

fn cached_response(handle: &MonitorHandle, cache: &ResponseCache, days: u64) -> String {
    let snapshot = handle.snapshot();
    let key = CacheKey {
        revision: snapshot.revision,
        config_mtime: config_mtime(),
        days,
    };
    if let Ok(guard) = cache.lock() {
        if let Some((cached, body)) = guard.as_ref() {
            if *cached == key {
                return body.clone();
            }
        }
    }

    let payload = payload(&snapshot, &AppConfig::load(), days);
    let body = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned());
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((key, body.clone()));
    }
    body
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(crate::paths::config_file())
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// One request head as read from the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestHead {
    line: String,
    /// Empty when the request carried no `Host` header.
    host: String,
}

#[derive(Debug)]
enum HeadError {
    Io(io::Error),
    TooLarge,
    BadRequest,
    Timeout,
}

/// Reads the request line and headers up to the blank line, enforcing the line
/// and total byte limits and the shared deadline on every read.
fn read_request_head(
    mut stream: &TcpStream,
    deadline: Instant,
) -> Result<Option<RequestHead>, HeadError> {
    let mut bytes = Vec::with_capacity(256);
    let mut chunk = [0u8; 512];
    loop {
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(HeadError::TooLarge);
        }
        if let Some(end) = head_end(&bytes) {
            return parse_request_head(&bytes[..end]).map(Some);
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or(HeadError::Timeout)?;
        stream
            .set_read_timeout(Some(remaining.min(IO_TIMEOUT)))
            .map_err(HeadError::Io)?;
        let room = MAX_REQUEST_BYTES + 1 - bytes.len();
        let want = room.min(chunk.len());
        let read = match stream.read(&mut chunk[..want]) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(HeadError::Timeout);
            }
            Err(error) => return Err(HeadError::Io(error)),
        };
        bytes.extend_from_slice(&chunk[..read]);
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(HeadError::TooLarge);
    }
    parse_request_head(&bytes).map(Some)
}

/// End of the request head: the blank line after the headers, or the end of a
/// request line that carried no headers at all.
fn head_end(bytes: &[u8]) -> Option<usize> {
    let crlf = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4);
    let lf = bytes
        .windows(2)
        .position(|window| window == b"\n\n")
        .map(|index| index + 2);
    match (crlf, lf) {
        (Some(first), Some(second)) => Some(first.min(second)),
        (first, second) => first.or(second),
    }
}

fn parse_request_head(bytes: &[u8]) -> Result<RequestHead, HeadError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(HeadError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| HeadError::BadRequest)?;
    let mut lines = text.lines();
    let line = lines.next().unwrap_or_default();
    if line.len() > MAX_LINE_BYTES {
        return Err(HeadError::TooLarge);
    }
    if line.trim().is_empty() {
        return Err(HeadError::BadRequest);
    }

    let mut host = None;
    let mut header_lines = 0usize;
    for header in lines {
        if header.len() > MAX_LINE_BYTES {
            return Err(HeadError::TooLarge);
        }
        if header.trim().is_empty() {
            break;
        }
        header_lines += 1;
        if header_lines > MAX_HEADER_LINES {
            return Err(HeadError::BadRequest);
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.trim().eq_ignore_ascii_case("host") {
                if host.is_some() {
                    return Err(HeadError::BadRequest);
                }
                host = Some(value.trim().to_owned());
            }
        }
    }

    Ok(RequestHead {
        line: line.trim_end().to_owned(),
        host: host.unwrap_or_default(),
    })
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    body: &str,
    deadline: Instant,
) -> std::io::Result<()> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Ok(());
    }
    stream.set_write_timeout(Some(remaining.min(IO_TIMEOUT)))?;
    write!(
        stream,
        "HTTP/1.1 {status}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Cache-Control: no-store\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

/// What a request line asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Status { days: u64 },
    Check { days: u64 },
    NotFound,
    NotAllowed,
    Forbidden,
}

fn parse_request(line: &str, host: &str) -> Request {
    if !host_allowed(host) {
        return Request::Forbidden;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    if method != "GET" {
        return Request::NotAllowed;
    }
    let (path, query) = match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    };
    let days = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == "days")
        .and_then(|(_, value)| value.parse::<u64>().ok())
        .filter(|days| DAYS.contains(days))
        .unwrap_or(DEFAULT_DAYS);

    match path {
        "/widget-status" => Request::Status { days },
        "/check" => Request::Check { days },
        _ => Request::NotFound,
    }
}

/// Only an empty host (HTTP/1.0 clients) or the loopback names this interface
/// listens on are accepted; a browser page on another host must not reach it.
fn host_allowed(host: &str) -> bool {
    let host = host.trim();
    if host.is_empty() {
        return true;
    }
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    if let Some(port) = port {
        if port.is_empty()
            || !port.bytes().all(|byte| byte.is_ascii_digit())
            || port.parse::<u16>().is_err()
        {
            return false;
        }
    }
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1"
}

// ---------------------------------------------------------------------------
// Reading it, for a client on this machine
// ---------------------------------------------------------------------------

/// Fetches a path from a running application and returns the body.
///
/// Hand-written rather than sent through the HTTP client the rest of the crate
/// uses: that one honours the proxy settings, and a request to the loopback
/// address has no business going anywhere near a proxy.
pub fn get(port: u16, path: &str) -> Result<String, String> {
    let mut stream = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_millis(600),
    )
    .map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .map_err(|error| error.to_string())?;

    write!(stream, "GET {path} HTTP/1.0\r\nConnection: close\r\n\r\n")
        .map_err(|error| error.to_string())?;

    // Read at most one byte past the limit so an oversized reply is noticed
    // instead of being loaded into memory in full. A connection reset can
    // arrive before the last read; the bytes already received still carry the
    // response head, so the declared length is checked before the IO error is
    // reported.
    let mut bytes = Vec::new();
    let read = std::io::Read::by_ref(&mut stream)
        .take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_end(&mut bytes);
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err("the reply was too large".to_owned());
    }
    let partial = String::from_utf8_lossy(&bytes);
    if let Some((head, _)) = partial.split_once("\r\n\r\n") {
        if declared_length(head).is_some_and(|length| length > MAX_RESPONSE_BYTES) {
            return Err("the reply was too large".to_owned());
        }
    }
    read.map_err(|error| error.to_string())?;
    let response = String::from_utf8(bytes).map_err(|error| error.to_string())?;

    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| "the reply had no body".to_owned())?;
    if declared_length(head).is_some_and(|length| length > MAX_RESPONSE_BYTES) {
        return Err("the reply was too large".to_owned());
    }
    let status = head.lines().next().unwrap_or_default();
    if !status.contains(" 200 ") {
        return Err(format!("the application answered {status}"));
    }
    Ok(body.to_owned())
}

/// The `Content-Length` a response head declares, when it can be read.
fn declared_length(head: &str) -> Option<usize> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    })
}

/// Fetches a path and parses the payload, which is what a client wants.
///
/// Parsing lives here so that a client crate needs no JSON library of its own —
/// the widget reads a typed value and its dependency list stays as it was.
pub fn fetch(port: u16, path: &str) -> Result<Payload, String> {
    let body = get(port, path)?;
    serde_json::from_str(&body).map_err(|error| format!("the payload could not be read: {error}"))
}

#[cfg(test)]
mod tests {
    fn config_with(platform: &str) -> AppConfig {
        let mut config = AppConfig::default();
        config.accounts.push(crate::config::AccountConfig {
            id: platform.to_owned(),
            platform: platform.to_owned(),
            name: String::new(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        config
    }
    use super::*;
    use crate::model::{Balance, Balances};
    use crate::monitor::Snapshot;

    fn point(index: usize) -> Point {
        Point {
            t: index as i64,
            v: index as f64,
        }
    }

    #[test]
    fn a_request_line_says_what_to_serve() {
        assert_eq!(
            parse_request("GET /widget-status HTTP/1.1", ""),
            Request::Status { days: DEFAULT_DAYS }
        );
        assert_eq!(
            parse_request("GET /widget-status?days=30 HTTP/1.1", ""),
            Request::Status { days: 30 }
        );
        assert_eq!(
            parse_request("GET /check?lang=zh HTTP/1.1", ""),
            Request::Check { days: DEFAULT_DAYS }
        );
        assert_eq!(
            parse_request("GET /nonsense HTTP/1.1", ""),
            Request::NotFound
        );
        assert_eq!(
            parse_request("POST /widget-status HTTP/1.1", ""),
            Request::NotAllowed
        );
        // A range nobody offers, and a range that is not a number, both fall
        // back rather than erroring.
        assert_eq!(
            parse_request("GET /widget-status?days=9 HTTP/1.1", ""),
            Request::Status { days: DEFAULT_DAYS }
        );
        assert_eq!(
            parse_request("GET /widget-status?days=soon HTTP/1.1", ""),
            Request::Status { days: DEFAULT_DAYS }
        );
    }

    #[test]
    fn only_loopback_host_headers_are_served() {
        for host in [
            "",
            "127.0.0.1",
            "127.0.0.1:18964",
            "localhost",
            "LOCALHOST:18964",
        ] {
            assert!(host_allowed(host), "{host:?}");
        }
        for host in [
            "example.com",
            "192.168.1.10:18964",
            "localhost.evil",
            "127.0.0.1.evil",
            "127.0.0.2",
            "localhost:",
            "localhost:not-a-port",
            "localhost:99999",
            "[::1]:18964",
        ] {
            assert!(!host_allowed(host), "{host:?}");
        }

        assert_eq!(
            parse_request("GET /widget-status HTTP/1.1", "example.com"),
            Request::Forbidden
        );
        assert_eq!(
            parse_request("GET /widget-status HTTP/1.1", "127.0.0.1:18964"),
            Request::Status { days: DEFAULT_DAYS }
        );
    }

    #[test]
    fn a_request_head_is_parsed_and_bounded() {
        let head =
            parse_request_head(b"GET /widget-status HTTP/1.1\r\nHost: 127.0.0.1:18964\r\n\r\n")
                .expect("a valid head");
        assert_eq!(head.line, "GET /widget-status HTTP/1.1");
        assert_eq!(head.host, "127.0.0.1:18964");

        let head = parse_request_head(b"GET /widget-status HTTP/1.0\r\n\r\n")
            .expect("a head without Host");
        assert_eq!(head.host, "");

        let duplicate = b"GET / HTTP/1.1\r\nHost: localhost\r\nhost: localhost\r\n\r\n";
        assert!(matches!(
            parse_request_head(duplicate),
            Err(HeadError::BadRequest)
        ));
        assert!(matches!(
            parse_request_head(&[0xff, b'\n']),
            Err(HeadError::BadRequest)
        ));

        let mut large_line = b"GET /".to_vec();
        large_line.resize(MAX_LINE_BYTES + 1, b'a');
        large_line.extend_from_slice(b" HTTP/1.1\r\n\r\n");
        assert!(matches!(
            parse_request_head(&large_line),
            Err(HeadError::TooLarge)
        ));

        let mut large_head = b"GET / HTTP/1.1\r\n".to_vec();
        while large_head.len() <= MAX_REQUEST_BYTES {
            large_head.extend_from_slice(b"X: y\r\n");
        }
        assert!(matches!(
            parse_request_head(&large_head),
            Err(HeadError::TooLarge)
        ));

        let mut many_headers = b"GET / HTTP/1.1\r\n".to_vec();
        for _ in 0..=MAX_HEADER_LINES {
            many_headers.extend_from_slice(b"X: y\r\n");
        }
        assert!(matches!(
            parse_request_head(&many_headers),
            Err(HeadError::BadRequest)
        ));
    }

    #[test]
    fn reading_a_request_head_stops_at_the_size_limit() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a listener");
        let port = listener.local_addr().expect("an address").port();
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("a client");
        let (server_stream, _) = listener.accept().expect("an accepted connection");
        let sender = thread::spawn(move || {
            let _ = client.write_all(b"GET / HTTP/1.1\r\n");
            let _ = client.write_all(&vec![b'a'; MAX_REQUEST_BYTES]);
        });

        let result = read_request_head(&server_stream, Instant::now() + Duration::from_secs(2));
        assert!(matches!(result, Err(HeadError::TooLarge)));
        let _ = sender.join();
    }

    #[test]
    fn a_reply_above_the_client_limit_is_refused() {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MAX_RESPONSE_BYTES + 1
        );
        assert!(
            declared_length(&header).is_some_and(|length| length > MAX_RESPONSE_BYTES),
            "an announced body above the limit must be treated as oversized"
        );
        let allowed = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MAX_RESPONSE_BYTES
        );
        assert!(!declared_length(&allowed).is_some_and(|length| length > MAX_RESPONSE_BYTES));
    }

    #[test]
    fn repeated_checks_share_a_cooldown() {
        let last = AtomicI64::new(0);
        assert!(refresh_allowed(&last, 1_000));
        assert!(!refresh_allowed(&last, 1_004));
        assert!(refresh_allowed(&last, 1_005));
    }

    #[test]
    fn a_long_series_is_thinned_and_keeps_its_last_point() {
        let points: Vec<Point> = (0..10_000).map(point).collect();
        let kept = thinned(points);
        assert!(kept.len() <= MAX_SERIES_POINTS, "{}", kept.len());
        assert_eq!(kept.last().map(|point| point.t), Some(9_999));
        assert_eq!(kept.first().map(|point| point.t), Some(0));

        let short: Vec<Point> = (0..10).map(point).collect();
        assert_eq!(thinned(short.clone()), short);
    }

    /// The payload has to survive a client that is older or newer than the
    /// application: missing fields take defaults, unknown ones are ignored.
    #[test]
    fn a_payload_tolerates_missing_and_unknown_fields() {
        let payload: Payload = serde_json::from_str(r#"{"version":2,"unknown":true}"#)
            .expect("a payload with no platforms parses");
        assert_eq!(payload.version, 2);
        assert!(payload.platforms.is_empty());
        assert_eq!(payload.lang, "");
        assert_eq!(payload.last_check_sec, None);
    }

    /// The whole path a widget takes: bind, ask, parse the reply.
    #[test]
    fn a_request_is_answered_over_the_socket() {
        crate::test_support::state_in_a_scratch_directory();
        // The answer is built from the history in the shared database, so this
        // test and the ones that rebuild it take turns.
        let _db = crate::test_support::database_in_turn();
        let monitor = crate::monitor::Monitor::start(AppConfig::default());
        let server = start_on(monitor.handle(), 0).expect("the interface listens");

        let body = get(server.port, "/widget-status?days=1").expect("the answer arrives");
        let payload: Payload = serde_json::from_str(&body).expect("the answer is a payload");
        assert_eq!(payload.version, VERSION);
        assert_eq!(payload.provider.name, "dsmon2");

        // A path that is not served is refused rather than answered with luck.
        assert!(get(server.port, "/nonsense").is_err());
    }

    #[test]
    fn the_payload_carries_the_readings_the_widget_draws() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        let mut snapshot = Snapshot {
            checking: true,
            service_status: "none".to_owned(),
            ..Snapshot::default()
        };
        let mut balances = Balances::new();
        balances.insert(
            "CNY".to_owned(),
            Balance {
                total_balance: 12.5,
                granted_balance: 2.5,
                topped_up_balance: 10.0,
            },
        );
        snapshot.balances.insert("deepseek".to_owned(), balances);
        snapshot
            .today_spend
            .insert("deepseek".to_owned(), ("CNY".to_owned(), 12.5));

        let mut config = AppConfig::default();
        config.accounts.push(crate::config::AccountConfig {
            id: "deepseek".to_owned(),
            platform: "deepseek".to_owned(),
            name: "DeepSeek".to_owned(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        let payload = payload(&snapshot, &config, 7);

        assert_eq!(payload.version, VERSION);
        assert_eq!(payload.provider.name, "dsmon2");
        assert!(payload.checking);
        assert_eq!(payload.lang, config.ui_language);

        // The top-level compatibility figure follows the filtered platforms,
        // and no key is stored in this scratch directory, so the widget is
        // told about no platform at all — the same rule the sidebar follows.
        assert!(payload.platforms.is_empty());
        assert!(payload.today_spend.is_none());
    }

    /// Two keys of one provider are two entries, each with its own name and
    /// day figure: the widget draws a card per account, not per platform.
    #[test]
    fn two_accounts_of_one_platform_are_two_entries() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        let mut config = AppConfig::default();
        for (id, name) in [("deepseek", "Main"), ("second", "Spare")] {
            config.accounts.push(crate::config::AccountConfig {
                id: id.to_owned(),
                platform: "deepseek".to_owned(),
                name: name.to_owned(),
                billing_day: None,
                show_in_widget: true,
                alert_enabled: true,
                alert_threshold: 0.0,
                monthly_budget: 0.0,
            });
            crate::storage::store_secret(id, "sk-test").expect("a stored key");
        }

        let mut snapshot = Snapshot::default();
        for (id, total) in [("deepseek", 10.0), ("second", 20.0)] {
            let mut balances = Balances::new();
            balances.insert(
                "CNY".to_owned(),
                Balance {
                    total_balance: total,
                    topped_up_balance: total,
                    granted_balance: 0.0,
                },
            );
            snapshot.balances.insert(id.to_owned(), balances);
            snapshot
                .today_spend
                .insert(id.to_owned(), ("CNY".to_owned(), 1.0));
        }

        let payload = payload(&snapshot, &config, 7);
        let entries: Vec<_> = payload
            .platforms
            .iter()
            .filter(|platform| platform.key == "deepseek")
            .collect();
        assert_eq!(entries.len(), 2, "one entry per account");
        assert_eq!(entries[0].account_id, "deepseek");
        assert_eq!(entries[0].account_name, "Main");
        assert_eq!(entries[1].account_id, "second");
        assert_eq!(entries[1].account_name, "Spare");
        assert_eq!(entries[1].balances[0].total_balance, 20.0);
        assert_eq!(
            entries[1]
                .today_spend
                .as_ref()
                .map(|spend| spend.account_id.as_str()),
            Some("second")
        );
        assert_eq!(
            payload
                .today_spend
                .as_ref()
                .map(|spend| spend.account_id.as_str()),
            Some("deepseek")
        );

        for id in ["deepseek", "second"] {
            crate::storage::delete_secret(id).expect("the key is removed");
        }
    }

    /// The platform's own status page rides along with its readings: the
    /// widget draws the status line from it.
    #[test]
    fn a_configured_platform_carries_its_status_page_indicator() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        crate::storage::store_secret("deepseek", "sk-test").expect("a stored key");

        let mut snapshot = Snapshot {
            service_status: "major".to_owned(),
            ..Snapshot::default()
        };
        snapshot
            .platform_status
            .insert("deepseek".to_owned(), "major".to_owned());

        let payload = payload(&snapshot, &config_with("deepseek"), 7);
        let platform = payload
            .platforms
            .iter()
            .find(|platform| platform.key == "deepseek")
            .expect("the configured platform");
        assert_eq!(platform.service_status.as_deref(), Some("major"));

        // The scratch database is shared with every other test in this
        // process, so the key goes away again before the lock is released.
        crate::storage::delete_secret("deepseek").expect("the key is removed");
    }

    /// Providers without a status page carry nothing, so their cards draw no
    /// status line.
    #[test]
    fn a_platform_without_a_status_page_carries_none() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        crate::storage::store_secret("kimi_token_cn", "sk-test").expect("a stored key");

        let payload = payload(&Snapshot::default(), &config_with("kimi_token_cn"), 7);
        let platform = payload
            .platforms
            .iter()
            .find(|platform| platform.key == "kimi_token_cn")
            .expect("the configured platform");
        assert_eq!(platform.service_status, None);

        crate::storage::delete_secret("kimi_token_cn").expect("the key is removed");
    }

    #[test]
    fn payload_follows_widget_order() {
        crate::test_support::state_in_a_scratch_directory();
        let _db = crate::test_support::database_in_turn();

        crate::storage::store_secret("deepseek", "sk-ds-test").expect("ds key");
        crate::storage::store_secret("opencode_go", "sk-og-test").expect("og key");

        let mut config = config_with("deepseek");
        config.accounts.push(crate::config::AccountConfig {
            id: "opencode_go".to_owned(),
            platform: "opencode_go".to_owned(),
            name: String::new(),
            billing_day: None,
            show_in_widget: true,
            alert_enabled: true,
            alert_threshold: 0.0,
            monthly_budget: 0.0,
        });
        config.widget_order = vec!["opencode_go".to_owned(), "deepseek".to_owned()];

        let ids: Vec<String> = payload(&Snapshot::default(), &config, 7)
            .platforms
            .into_iter()
            .map(|platform| platform.account_id)
            .collect();
        assert_eq!(ids, vec!["opencode_go", "deepseek"]);

        crate::storage::delete_secret("deepseek").expect("ds key removed");
        crate::storage::delete_secret("opencode_go").expect("og key removed");
    }
}
