/// Appends a monthly-allowance reading taken now.

pub fn save_subscription_usage(
    account_id: &str,
    provider: &str,
    window: &str,
    used: f64,
    cap: f64,
) -> Result<(), String> {
    let timestamp = time::now();
    save_subscription_usage_at(account_id, provider, window, used, cap, &timestamp)
}

/// Appends a reading with an explicit timestamp.
///
/// Separate from [`save_subscription_usage`] so imports and demo data can fill in
/// the past. Identical readings inside the dedup window are still skipped, so an
/// idle allowance does not fill the table.
pub fn save_subscription_usage_at(
    account_id: &str,
    provider: &str,
    window: &str,
    used: f64,
    cap: f64,
    timestamp: &str,
) -> Result<(), String> {
    let mut conn = open_db()?;
    let moment = time::parse_local(timestamp)
        .ok_or_else(|| format!("invalid subscription timestamp: {timestamp}"))?;
    let cutoff = time::format_local(moment - ChronoDuration::seconds(SUBSCRIPTION_DEDUP_SECONDS));
    let tx = conn.transaction().map_err(|error| error.to_string())?;

    let duplicate: i64 = tx
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM subscription_history
                WHERE account_id = ?1
                  AND provider = ?2
                  AND window = ?3
                  AND timestamp >= ?4
                  AND timestamp <= ?7
                  AND ABS(used - ?5) < 0.000001
                  AND ABS(cap - ?6) < 0.000001
                LIMIT 1
            )",
            params![account_id, provider, window, &cutoff, used, cap, timestamp],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if duplicate != 0 {
        return Ok(());
    }

    tx.execute(
        "INSERT INTO subscription_history (account_id, timestamp, provider, used, cap, window)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![account_id, &timestamp, provider, used, cap, window],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

/// Readings for one provider within `days`, oldest first.
pub fn subscription_usage_history(
    account_id: &str,
    provider: &str,
    window: &str,
    days: u64,
) -> Result<Vec<SubscriptionPoint>, String> {
    let conn = open_db()?;
    let cutoff = days_ago_cutoff(days);
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, used, cap FROM subscription_history
             WHERE account_id = ?1 AND provider = ?2 AND window = ?3 AND timestamp >= ?4
             ORDER BY timestamp ASC",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![account_id, provider, window, cutoff], |row| {
            Ok(SubscriptionPoint {
                timestamp: row.get(0)?,
                used: row.get(1)?,
                cap: row.get(2)?,
            })
        })
        .map_err(|error| error.to_string())?;

    let mut points = Vec::new();
    for row in rows {
        points.push(row.map_err(|error| error.to_string())?);
    }
    Ok(points)
}

/// Readings for one provider's window from a given local timestamp onward,
/// oldest first.
///
/// The day figure for a package plan uses this with today's midnight, the
/// same calendar-day window the balance figure uses.
pub fn subscription_usage_since(
    account_id: &str,
    provider: &str,
    window: &str,
    since: &str,
) -> Result<Vec<SubscriptionPoint>, String> {
    let conn = open_db()?;
    let mut stmt = conn
        .prepare(
            "SELECT timestamp, used, cap FROM subscription_history
             WHERE account_id = ?1 AND provider = ?2 AND window = ?3 AND timestamp >= ?4
             ORDER BY timestamp ASC",
        )
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map(params![account_id, provider, window, since], |row| {
            Ok(SubscriptionPoint {
                timestamp: row.get(0)?,
                used: row.get(1)?,
                cap: row.get(2)?,
            })
        })
        .map_err(|error| error.to_string())?;

    let mut points = Vec::new();
    for row in rows {
        points.push(row.map_err(|error| error.to_string())?);
    }
    Ok(points)
}

/// Drops subscription readings older than the retention window.
pub fn prune_subscription_history(retention_days: u64) -> Result<(), String> {
    let conn = open_db()?;
    let cutoff = time::format_local(Local::now() - ChronoDuration::days(retention_days as i64));
    conn.execute(
        "DELETE FROM subscription_history WHERE timestamp < ?1",
        params![cutoff],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}
