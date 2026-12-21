//! SQLite storage: the balance history table and the encrypted settings table.
//!
//! The schema matches what the previous builds created, so an existing
//! installation keeps its records and API keys after upgrading.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Local};
use rusqlite::{params, Connection, Error as SqlError};

use crate::crypto;
use crate::model::{Balances, HistoryRecord, SubscriptionPoint};
use crate::paths;
use crate::time;

/// A retention cutoff that cannot overflow the calendar: values above a
/// century are clamped rather than handed to `chrono` as a wrapped number.
pub fn days_ago_cutoff(days: u64) -> String {
    time::format_local(Local::now() - ChronoDuration::days(days.min(36_500) as i64))
}

/// Parses a user-entered day count without panicking, clamped to the same
/// century. Empty and non-numeric input is `None`.
pub fn try_days(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().map(|days| days.min(36_500))
}

/// Schema generation written into SQLite's `user_version` once the full
/// migration below has run. Bump it when a future migration is added.
const SCHEMA_VERSION: i64 = 1;

/// The six parameters, in order: account id, currency, cutoff, total, topped,
/// granted.
const DEDUP_SQL: &str = "SELECT EXISTS(
    SELECT 1 FROM balance_history
    WHERE account_id = ?1
      AND currency = ?2
      AND timestamp >= ?3
      AND ABS(total - ?4) < 0.000001
      AND ABS(topped - ?5) < 0.000001
      AND ABS(granted - ?6) < 0.000001
    LIMIT 1
)";

/// Two readings closer than this count as the same one.
const DEDUP_SECONDS: i64 = 120;

/// Subscription allowances move slowly, so identical readings are skipped for
/// longer than balance ones.
const SUBSCRIPTION_DEDUP_SECONDS: i64 = 600;

/// Provider keys used in the `subscription_history` table.
pub const PROVIDER_OPENCODE_GO: &str = "opencode_go";
pub const PROVIDER_COMMAND_CODE: &str = "command_code";

/// Secret names used in the `secure_settings` table: one per platform, named
/// after its catalog key, so adding a platform needs no new constant.
pub const KEY_DEEPSEEK: &str = "deepseek";
pub const KEY_OPENCODE_GO: &str = "opencode_go";
pub const KEY_COMMAND_CODE: &str = "command_code";

static DATABASE_RECREATED: AtomicBool = AtomicBool::new(false);

include!("db.rs");
include!("balance.rs");
include!("subscription.rs");
include!("legacy.rs");
include!("secrets.rs");
include!("log.rs");
include!("backup.rs");
include!("tests.rs");
