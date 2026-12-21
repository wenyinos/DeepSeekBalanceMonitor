/// Appends the current balances, skipping readings identical to a recent one.

pub fn save_balance_history(
    account_id: &str,
    platform: &str,
    balances: &Balances,
    service_status: &str,
) -> Result<(), String> {
    let mut conn = open_db()?;
    let timestamp = time::now();
    let dedup_cutoff = time::format_local(Local::now() - ChronoDuration::seconds(DEDUP_SECONDS));
    let tx = conn.transaction().map_err(|error| error.to_string())?;

    for (currency, balance) in balances {
        let duplicate: i64 = tx
            .query_row(
                DEDUP_SQL,
                params![
                    account_id,
                    currency.as_str(),
                    &dedup_cutoff,
                    balance.total_balance,
                    balance.topped_up_balance,
                    balance.granted_balance
                ],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if duplicate != 0 {
            continue;
        }

        tx.execute(
            "INSERT INTO balance_history (account_id, platform, timestamp, currency, total, topped, granted, service_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                account_id,
                platform,
                &timestamp,
                currency.as_str(),
                balance.total_balance,
                balance.topped_up_balance,
                balance.granted_balance,
                service_status
            ],
        )
        .map_err(|error| error.to_string())?;
    }

    tx.commit().map_err(|error| error.to_string())
}

/// The most recent `limit` records within `days`, oldest first.
pub fn recent_balance_history(
    account_id: &str,
    days: u64,
    limit: usize,
) -> Result<Vec<HistoryRecord>, String> {
    let conn = open_db()?;
    let cutoff = days_ago_cutoff(days);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, currency, total, topped, granted, service_status FROM (
                SELECT timestamp, currency, total, topped, granted, service_status
                FROM balance_history
                WHERE account_id = ?1 AND timestamp >= ?2
                ORDER BY timestamp DESC
                LIMIT ?3
             ) ORDER BY timestamp ASC",
        )
        .map_err(|error| error.to_string())?;
    collect(stmt.query_map(params![account_id, cutoff, limit], record_from_row))
}

/// Records within `days`, optionally filtered to one currency, oldest first.
pub fn history_records(
    account_id: &str,
    days: u64,
    currency: Option<&str>,
    limit: usize,
) -> Result<Vec<HistoryRecord>, String> {
    let conn = open_db()?;
    let cutoff = days_ago_cutoff(days);
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);

    let mut stmt = match currency {
        Some(_) => conn
            .prepare(
                "SELECT timestamp, currency, total, topped, granted, service_status FROM balance_history \
                 WHERE account_id = ?1 AND timestamp >= ?2 AND currency = ?3 ORDER BY timestamp ASC LIMIT ?4",
            )
            .map_err(|error| error.to_string())?,
        None => conn
            .prepare(
                "SELECT timestamp, currency, total, topped, granted, service_status FROM balance_history \
                 WHERE account_id = ?1 AND timestamp >= ?2 ORDER BY timestamp ASC LIMIT ?3",
            )
            .map_err(|error| error.to_string())?,
    };

    match currency {
        Some(currency) => collect(stmt.query_map(
            params![account_id, cutoff, currency, limit],
            record_from_row,
        )),
        None => collect(stmt.query_map(params![account_id, cutoff, limit], record_from_row)),
    }
}

/// Records from a given local timestamp onward, oldest first.
///
/// The day figures use this with today's midnight: the earlier build summed a
/// calendar day's drops, not a rolling twenty-four hours.
pub fn history_records_since(
    account_id: &str,
    since: &str,
    limit: usize,
) -> Result<Vec<HistoryRecord>, String> {
    let conn = open_db()?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, currency, total, topped, granted, service_status FROM balance_history \
             WHERE account_id = ?1 AND timestamp >= ?2 ORDER BY timestamp ASC LIMIT ?3",
        )
        .map_err(|error| error.to_string())?;
    collect(stmt.query_map(params![account_id, since, limit], record_from_row))
}

/// Currencies that appear in the last `days` of history.
pub fn history_currencies(account_id: &str, days: u64) -> Result<Vec<String>, String> {
    let conn = open_db()?;
    let cutoff = days_ago_cutoff(days);
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT currency FROM balance_history WHERE account_id = ?1 AND timestamp >= ?2 ORDER BY currency",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![account_id, cutoff], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    let mut currencies = Vec::new();
    for row in rows {
        currencies.push(row.map_err(|error| error.to_string())?);
    }
    Ok(currencies)
}

/// What a manual cleanup removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cleared {
    pub balance_rows: usize,
    pub subscription_rows: usize,
    /// Bytes the file gave back, which is what a delete on its own would not.
    pub reclaimed: u64,
}

/// Bytes the database occupies, the write-ahead log included.
///
/// The log is part of what sits on disk, so reporting the main file alone
/// would understate what a growing history costs.
pub fn database_size() -> u64 {
    let base = paths::history_db_file();
    ["", "-wal"]
        .iter()
        .filter_map(|suffix| {
            let mut path = base.clone().into_os_string();
            path.push(suffix);
            std::fs::metadata(path).ok().map(|meta| meta.len())
        })
        .sum()
}

/// Renders a byte count the way a settings page wants to read it.
pub fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;

    let bytes = bytes as f64;
    if bytes >= MIB {
        format!("{:.1} MB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{:.0} KB", bytes / KIB)
    } else {
        format!("{bytes:.0} B")
    }
}

/// The two statements a cleanup runs. Constants so a test can run them against
/// a throwaway database instead of the one in use.
const CLEAR_BALANCE_SQL: &str = "DELETE FROM balance_history WHERE timestamp < ?1";
const CLEAR_SUBSCRIPTION_SQL: &str = "DELETE FROM subscription_history WHERE timestamp < ?1";

/// Drops every record older than `days` and compacts the file.
///
/// Each poll already prunes at the retention setting, but a `DELETE` only frees
/// pages *inside* the file, so its size on disk stays. This is the pass that
/// hands the space back.
pub fn clear_older_than(days: u64) -> Result<Cleared, String> {
    let before = database_size();
    let conn = open_db()?;
    let cutoff = days_ago_cutoff(days);

    let balance_rows = conn
        .execute(CLEAR_BALANCE_SQL, params![cutoff])
        .map_err(|error| error.to_string())?;
    let subscription_rows = conn
        .execute(CLEAR_SUBSCRIPTION_SQL, params![cutoff])
        .map_err(|error| error.to_string())?;

    // Compaction cannot run inside a transaction, and the log has to be folded
    // back into the file first for its pages to be reclaimed too.
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")
        .map_err(|error| error.to_string())?;
    drop(conn);

    Ok(Cleared {
        balance_rows,
        subscription_rows,
        reclaimed: before.saturating_sub(database_size()),
    })
}

/// Drops records older than the retention window.
pub fn prune_balance_history(retention_days: u64) -> Result<(), String> {
    let conn = open_db()?;
    let cutoff = time::format_local(Local::now() - ChronoDuration::days(retention_days as i64));
    conn.execute(
        "DELETE FROM balance_history WHERE timestamp < ?1",
        params![cutoff],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        timestamp: row.get(0)?,
        currency: row.get(1)?,
        total: row.get(2)?,
        topped: row.get(3)?,
        granted: row.get(4)?,
        service_status: row.get(5)?,
    })
}

fn collect(
    rows: Result<
        rusqlite::MappedRows<'_, impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<HistoryRecord>>,
        SqlError,
    >,
) -> Result<Vec<HistoryRecord>, String> {
    let mut records = Vec::new();
    for row in rows.map_err(|error| error.to_string())? {
        records.push(row.map_err(|error| error.to_string())?);
    }
    Ok(records)
}
