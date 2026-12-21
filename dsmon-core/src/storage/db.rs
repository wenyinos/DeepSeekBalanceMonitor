/// Opens the history database, creating and migrating it as needed.
///
/// One connection at a time does the creating and the migrating. Both are
/// look-then-do statements — read the columns, add the one that is missing —
/// and two connections doing that at once collide twice over: both try to add
/// the same column, so one is told it is already there, and one takes the
/// write lock while the other holds it, which SQLite answers with "database is
/// locked". An upgrade is exactly when both connections arrive together: the
/// polling thread is started before the interface reads its keys, so on the
/// first start after 2.1.2 the interface's own lookup lost that race, read no
/// key at all, and asked the user to enter one. Every later call finds the
/// schema in place and only reads.
pub fn open_db() -> Result<Connection, String> {
    static MIGRATION: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _in_turn = MIGRATION.lock().unwrap_or_else(|error| error.into_inner());

    paths::ensure_dir(&paths::state_dir()).map_err(|error| error.to_string())?;
    let path = paths::history_db_file();
    note_recreated_database(&path);

    let conn = Connection::open(&path).map_err(|error| error.to_string())?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|error| error.to_string())?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|error| error.to_string())?;

    // Once a database has been through the migration, a new connection has
    // nothing left to do: the schema, indexes and one-time repairs are part of
    // the file. `user_version` is the marker, so opening a connection no longer
    // runs every DDL statement and the whole-table repair on each call.
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    if version >= SCHEMA_VERSION {
        mark_initialized().map_err(|error| error.to_string())?;
        return Ok(conn);
    }

    conn.execute(
        "CREATE TABLE IF NOT EXISTS balance_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account_id TEXT NOT NULL DEFAULT '',
            platform TEXT NOT NULL DEFAULT 'deepseek',
            timestamp TEXT NOT NULL,
            currency TEXT NOT NULL,
            total REAL NOT NULL,
            topped REAL NOT NULL,
            granted REAL NOT NULL,
            service_status TEXT NOT NULL DEFAULT 'unknown'
        )",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_balance_history_timestamp ON balance_history (timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_balance_history_currency_timestamp ON balance_history (currency, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS subscription_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            account_id TEXT NOT NULL DEFAULT '',
            timestamp TEXT NOT NULL,
            provider TEXT NOT NULL,
            used REAL NOT NULL,
            cap REAL NOT NULL,
            window TEXT NOT NULL DEFAULT 'monthly'
        )",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS secure_settings (
            key TEXT PRIMARY KEY,
            value BLOB NOT NULL,
            updated_at TEXT NOT NULL
        )",
        [],
    )
    .map_err(|error| error.to_string())?;

    // Every table above is made with the columns it carries now; these add the
    // ones a database from an earlier build is missing. They come after the
    // tables, and before the indexes: the `window` index names a column an
    // older database does not have yet.
    //
    // Rows already present belong to DeepSeek, which was the only provider then.
    add_column_if_missing(
        &conn,
        "balance_history",
        "platform",
        "platform TEXT NOT NULL DEFAULT 'deepseek'",
    )?;
    add_column_if_missing(
        &conn,
        "balance_history",
        "service_status",
        "service_status TEXT NOT NULL DEFAULT 'unknown'",
    )?;
    // Rows already present are monthly ones: that window was the only one this
    // build recorded, so the default says exactly what they are.
    add_column_if_missing(
        &conn,
        "subscription_history",
        "window",
        "window TEXT NOT NULL DEFAULT 'monthly'",
    )?;

    // The account column is what separates two keys of the same platform. A
    // database from before accounts keeps its rows: the platform key was the
    // only account then, and is the first account's id now.
    if !column_exists(&conn, "balance_history", "account_id")?
        || !column_exists(&conn, "subscription_history", "account_id")?
    {
        backup_before_accounts(&conn);
    }
    add_column_if_missing(
        &conn,
        "balance_history",
        "account_id",
        "account_id TEXT NOT NULL DEFAULT ''",
    )?;
    add_column_if_missing(
        &conn,
        "subscription_history",
        "account_id",
        "account_id TEXT NOT NULL DEFAULT ''",
    )?;
    conn.execute(
        "UPDATE balance_history SET account_id = platform WHERE account_id = ''",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "UPDATE subscription_history SET account_id = provider WHERE account_id = ''",
        [],
    )
    .map_err(|error| error.to_string())?;

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_balance_history_account_timestamp
            ON balance_history (account_id, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_balance_history_account_currency_timestamp
            ON balance_history (account_id, currency, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_subscription_history_provider_timestamp
            ON subscription_history (provider, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_subscription_history_timestamp
            ON subscription_history (timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_subscription_history_account_window
            ON subscription_history (account_id, window, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;
    // The window is part of what a query asks for now, so the index that
    // answers it carries the window too.
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_subscription_history_window
            ON subscription_history (provider, window, timestamp)",
        [],
    )
    .map_err(|error| error.to_string())?;

    // Rows written before the clamp rule — by earlier versions of this build,
    // or by an implementation that persisted raw API values — are repaired
    // once: a negative bucket is not usable balance, so each is clamped at 0
    // and the total is re-derived from the clamped buckets (`topped -0.10 +
    // granted 6.00` => 6.00, not the raw sum 5.90). The WHERE clause touches
    // nothing else: platforms whose components are never negative (OpenRouter,
    // where topped_up is the historical gross top-up, not remaining cash) are
    // left alone.
    conn.execute(
        "UPDATE balance_history SET
            total = MAX(0, topped) + MAX(0, granted),
            topped = MAX(0, topped),
            granted = MAX(0, granted)
         WHERE topped < 0 OR granted < 0",
        [],
    )
    .map_err(|error| error.to_string())?;

    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(|error| error.to_string())?;
    mark_initialized().map_err(|error| error.to_string())?;
    Ok(conn)
}

/// Adds a column that databases made before it existed do not carry.
///
/// The look and the alter are two statements, so two connections can both find
/// the column missing and both add it: one succeeds, the other is told the
/// column is already there. That is the state the loser was after, so it is not
/// an error here. The lock in [`open_db`] keeps this process's own connections
/// from racing; another implementation sharing the database is what this is
/// left for.
fn add_column_if_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), String> {
    if column_exists(conn, table, column)? {
        return Ok(());
    }
    match conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {definition}"), []) {
        Ok(_) => Ok(()),
        Err(error) if error.to_string().contains("duplicate column name") => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|error| error.to_string())?;
    let columns = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?;
    for existing in columns {
        if existing.map_err(|error| error.to_string())? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One copy of the database from before the account column was added.
///
/// The migration only adds columns and fills them, so this is a belt to the
/// braces: `VACUUM INTO` writes a consistent copy without disturbing the live
/// one, and a failed copy is logged rather than stopping the start.
fn backup_before_accounts(conn: &Connection) {
    let path = paths::state_dir().join("dsmon.db.before-accounts");
    let _ = std::fs::remove_file(&path);
    if let Err(error) = conn.execute(
        "VACUUM INTO ?1",
        params![path.to_string_lossy().to_string()],
    ) {
        let _ = log_line(&format!(
            "The pre-account backup could not be written: {error}"
        ));
    }
}

/// Flags a database that disappeared while its marker file survived.
fn note_recreated_database(path: &std::path::Path) {
    let marker = paths::history_db_marker_file();
    if marker.exists() && !path.exists() {
        DATABASE_RECREATED.store(true, Ordering::SeqCst);
    }
}

/// Whether the database had to be recreated since the last check. Clears the
/// flag so the notice is shown once.
pub fn take_recreated_notice() -> bool {
    DATABASE_RECREATED.swap(false, Ordering::SeqCst)
}

fn mark_initialized() -> std::io::Result<()> {
    let marker = paths::history_db_marker_file();
    if !marker.exists() {
        std::fs::write(marker, "1\n")?;
    }
    Ok(())
}
