#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_key_field_input() {
        assert_eq!(classify_key_input(""), KeyInput::Keep);
        assert_eq!(classify_key_input("   "), KeyInput::Keep);
        assert_eq!(classify_key_input("0"), KeyInput::Clear);
        assert_eq!(classify_key_input(" 0 "), KeyInput::Clear);
        assert_eq!(classify_key_input("sk-abc"), KeyInput::Set("sk-abc"));
        assert_eq!(classify_key_input(" sk-abc "), KeyInput::Set("sk-abc"));
    }

    /// Runs the dedup statement against an in-memory table. A placeholder that
    /// does not match its parameters fails right here, rather than silently
    /// breaking every history write at runtime.
    #[test]
    fn the_dedup_statement_matches_its_parameters() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite opens");
        conn.execute_batch(
            "CREATE TABLE balance_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                account_id TEXT NOT NULL DEFAULT '',
                platform TEXT NOT NULL DEFAULT 'deepseek',
                timestamp TEXT NOT NULL,
                currency TEXT NOT NULL,
                total REAL NOT NULL,
                topped REAL NOT NULL,
                granted REAL NOT NULL,
                service_status TEXT NOT NULL DEFAULT 'unknown'
            );",
        )
        .expect("schema creates");

        let found: i64 = conn
            .query_row(
                DEDUP_SQL,
                params!["deepseek", "CNY", "2026-01-01 00:00:00", 1.0, 2.0, 3.0],
                |row| row.get(0),
            )
            .expect("statement accepts six parameters");
        assert_eq!(found, 0, "an empty table holds no duplicate");

        conn.execute(
            "INSERT INTO balance_history (account_id, platform, timestamp, currency, total, topped, granted, service_status)
             VALUES ('deepseek', 'deepseek', '2026-01-01 00:00:00', 'CNY', 1.0, 2.0, 3.0, 'unknown')",
            [],
        )
        .expect("row inserts");

        let found: i64 = conn
            .query_row(
                DEDUP_SQL,
                params!["deepseek", "CNY", "2026-01-01 00:00:00", 1.0, 2.0, 3.0],
                |row| row.get(0),
            )
            .expect("statement still runs");
        assert_eq!(found, 1, "the row just written counts as a duplicate");
    }

    /// Both cleanup statements, run against a throwaway database: the cutoff
    /// keeps what is inside the window and drops what is outside it.
    #[test]
    fn a_cleanup_keeps_the_window_and_drops_the_rest() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite opens");
        conn.execute_batch(
            "CREATE TABLE balance_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                platform TEXT NOT NULL DEFAULT 'deepseek',
                timestamp TEXT NOT NULL,
                currency TEXT NOT NULL,
                total REAL NOT NULL,
                topped REAL NOT NULL,
                granted REAL NOT NULL,
                service_status TEXT NOT NULL DEFAULT 'unknown'
            );
            CREATE TABLE subscription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                provider TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                used REAL NOT NULL,
                cap REAL NOT NULL
            );
            INSERT INTO balance_history (timestamp, currency, total, topped, granted)
                VALUES ('2026-01-01 00:00:00', 'CNY', 1.0, 1.0, 0.0),
                       ('2026-09-14 00:00:00', 'CNY', 2.0, 2.0, 0.0);
            INSERT INTO subscription_history (provider, timestamp, used, cap)
                VALUES ('opencode_go', '2026-01-01 00:00:00', 1.0, 100.0),
                       ('opencode_go', '2026-09-14 00:00:00', 2.0, 100.0);",
        )
        .expect("schema and rows are created");

        let cutoff = "2026-08-15 00:00:00";
        assert_eq!(
            conn.execute(CLEAR_BALANCE_SQL, params![cutoff]).unwrap(),
            1,
            "one balance row falls outside the window"
        );
        assert_eq!(
            conn.execute(CLEAR_SUBSCRIPTION_SQL, params![cutoff])
                .unwrap(),
            1,
            "one subscription row falls outside the window"
        );

        let kept: String = conn
            .query_row("SELECT MIN(timestamp) FROM balance_history", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kept, "2026-09-14 00:00:00");
    }

    #[test]
    fn sizes_read_the_way_a_settings_page_wants() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn keeps_recent_log_lines_only() {
        let cutoff =
            chrono::NaiveDateTime::parse_from_str("2026-01-02 00:00:00", "%Y-%m-%d %H:%M:%S")
                .unwrap();
        assert!(keep_log_line("[2026-01-02 12:00:00] later", cutoff));
        assert!(!keep_log_line("[2026-01-01 23:59:59] earlier", cutoff));
        assert!(keep_log_line("no timestamp here", cutoff));
    }

    /// Starts from no database at all, whatever another test left behind.
    fn remove_history_database() {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", paths::history_db_file().display()));
        }
    }

    fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
        conn.prepare(&format!("PRAGMA table_info({table})"))
            .expect("the table is there")
            .query_map([], |row| row.get::<_, String>(1))
            .expect("the columns list")
            .filter_map(Result::ok)
            .any(|name| name == column)
    }

    /// Opening a database that does not exist yet must not alter a table that
    /// is not there. The `window` migration ran before the table it belongs to
    /// was created, so a fresh installation could not open its own database.
    #[test]
    fn opens_a_database_that_does_not_exist_yet() {
        let _in_turn = crate::test_support::database_in_turn();
        crate::test_support::state_in_a_scratch_directory();
        remove_history_database();

        let conn = open_db().expect("a fresh database opens");
        assert!(
            has_column(&conn, "subscription_history", "window"),
            "the table is made with the column the migrations add"
        );
    }

    /// A database written before accounts keeps its rows: the platform key it
    /// was written under is the first account's id, and the migration adds the
    /// column, fills it, and leaves a copy from before the change.
    #[test]
    fn an_old_database_keeps_its_rows_under_the_account_column() {
        let _in_turn = crate::test_support::database_in_turn();
        crate::test_support::state_in_a_scratch_directory();
        remove_history_database();
        paths::ensure_dir(&paths::state_dir()).expect("the state directory is made");

        let path = paths::history_db_file();
        let old = Connection::open(&path).expect("an old database is made");
        old.execute_batch(
            "CREATE TABLE balance_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                platform TEXT NOT NULL DEFAULT 'deepseek',
                timestamp TEXT NOT NULL,
                currency TEXT NOT NULL,
                total REAL NOT NULL,
                topped REAL NOT NULL,
                granted REAL NOT NULL,
                service_status TEXT NOT NULL DEFAULT 'unknown'
            );
            INSERT INTO balance_history (platform, timestamp, currency, total, topped, granted)
                VALUES ('deepseek', '2026-01-01 00:00:00', 'CNY', 1.0, 1.0, 0.0);",
        )
        .expect("the old schema and row are written");
        drop(old);

        let conn = open_db().expect("the old database opens");
        assert!(has_column(&conn, "balance_history", "account_id"));
        let account: String = conn
            .query_row(
                "SELECT account_id FROM balance_history LIMIT 1",
                [],
                |row| row.get(0),
            )
            .expect("the row is there");
        assert_eq!(account, "deepseek", "the platform key is the first account");
        assert!(
            paths::state_dir().join("dsmon.db.before-accounts").exists(),
            "a copy from before the migration is kept"
        );
    }

    /// The look-then-alter is two statements, so two connections can both find
    /// the column missing and both add it. Being told it is already there is
    /// the state the loser of that race wanted, not a failure: on the first
    /// start after the 2.1.2 upgrade the interface's own key lookup lost
    /// exactly that race, read no key at all, and asked for one.
    #[test]
    fn two_connections_migrating_at_once_both_succeed() {
        let _in_turn = crate::test_support::database_in_turn();
        crate::test_support::state_in_a_scratch_directory();
        remove_history_database();

        // A database from before these columns existed.
        paths::ensure_dir(&paths::state_dir()).expect("the state directory");
        let old = Connection::open(paths::history_db_file()).expect("an older database");
        old.execute_batch(
            "CREATE TABLE balance_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                currency TEXT NOT NULL,
                total REAL NOT NULL,
                topped REAL NOT NULL,
                granted REAL NOT NULL
            );
            CREATE TABLE subscription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                provider TEXT NOT NULL,
                used REAL NOT NULL,
                cap REAL NOT NULL
            );",
        )
        .expect("the schema of an earlier build");
        drop(old);

        // Both go at once, the way the polling thread and the interface do.
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    open_db().map(|_| ())
                })
            })
            .collect();

        for handle in handles {
            handle
                .join()
                .expect("the thread finishes")
                .expect("both connections migrate the same database");
        }
    }

    /// Stored rows carrying a negative bucket are repaired when the database
    /// opens: the display must read 6.00, not the raw sum 5.90.
    #[test]
    fn negative_buckets_are_repaired_on_open() {
        let _in_turn = crate::test_support::database_in_turn();
        crate::test_support::state_in_a_scratch_directory();
        remove_history_database();

        paths::ensure_dir(&paths::state_dir()).expect("the state directory");
        let old = Connection::open(paths::history_db_file()).expect("a database");
        old.execute_batch(
            "CREATE TABLE balance_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                platform TEXT NOT NULL DEFAULT 'deepseek',
                timestamp TEXT NOT NULL,
                currency TEXT NOT NULL,
                total REAL NOT NULL,
                topped REAL NOT NULL,
                granted REAL NOT NULL,
                service_status TEXT NOT NULL DEFAULT 'unknown'
            );
            INSERT INTO balance_history (timestamp, currency, total, topped, granted)
            VALUES ('2026-01-01 10:00:00', 'CNY', 5.90, -0.10, 6.00);",
        )
        .expect("the schema of an earlier build");
        drop(old);

        let conn = open_db().expect("the database opens");
        let (total, topped, granted): (f64, f64, f64) = conn
            .query_row(
                "SELECT total, topped, granted FROM balance_history LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("the row is there");
        assert_eq!((total, topped, granted), (6.0, 0.0, 6.0));
    }
}
