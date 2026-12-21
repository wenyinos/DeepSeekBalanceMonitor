/// Secret names used by the earlier builds, mapped to the platform they belong to.

const LEGACY_SECRET_NAMES: [(&str, &str); 3] = [
    ("api_key", KEY_DEEPSEEK),
    ("opencode_go_api_key", KEY_OPENCODE_GO),
    ("command_code_api_key", KEY_COMMAND_CODE),
];

/// What an import from the earlier build's database brought across.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub secrets: usize,
    /// Keys that were left behind because they cannot be read here — the
    /// earlier Windows build protected its own with DPAPI.
    pub unreadable_secrets: usize,
    pub history_records: usize,
}

/// Copies the earlier build's data into this build's database.
///
/// The earlier database is read through a copy of it, so it is never written
/// to — the CLI, Python and Windows builds keep working beside this one. Safe
/// to run more than once: secrets already present are left alone, and history
/// rows are matched on their timestamp and currency so a second run adds
/// nothing.
pub fn import_from_legacy() -> Result<ImportSummary, String> {
    // Only the earlier Rust build is imported from, and it kept its database
    // where this one keeps its state. The path is named in the error so that a
    // failure says where it looked.
    let legacy_path = paths::legacy_db_file();
    if !legacy_path.exists() {
        return Err(format!("no earlier database at {}", legacy_path.display()));
    }

    let mut target = open_db()?;

    // The earlier database runs in WAL mode, and a read-only open of one needs
    // its log files beside it — which are gone as soon as that version closes,
    // so reading it read-only fails on Windows with "unable to open database
    // file". A copy can be opened normally, and the original is left alone
    // whatever the other version happens to be doing.
    let copy = LegacyCopy::take(&legacy_path)?;
    let source = Connection::open(copy.database()).map_err(|error| error.to_string())?;

    let mut summary = ImportSummary::default();

    // A database that was never given a key has no secure_settings table — the
    // earlier build created it when the first key was stored — so each table is
    // read when it is there rather than being required.
    let secrets_present = table_exists(&source, "secure_settings")?;
    let history_present = table_exists(&source, "balance_history")?;
    if !secrets_present && !history_present {
        return Err(format!(
            "{} is not an earlier database: it holds neither table",
            legacy_path.display()
        ));
    }

    // Everything the import writes lands in one transaction: an interrupted
    // import leaves the target exactly as it was, not half of a key set.
    let tx = target.transaction().map_err(|error| error.to_string())?;

    // The preceding build's key file could still decrypt what this build's
    // key cannot. It is tried only as a read-only fallback, and whatever it
    // opens is re-encrypted with the current key before being stored.
    let legacy_key = paths::earlier_state_dir().join(".secure_settings.key");

    // Secrets first: they are what the user would have to re-enter by hand.
    if secrets_present {
        let mut stmt = source
            .prepare("SELECT key, value, updated_at FROM secure_settings")
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| error.to_string())?;

        let mut insert = tx
            .prepare("INSERT OR IGNORE INTO secure_settings (key, value, updated_at) VALUES (?1, ?2, ?3)")
            .map_err(|error| error.to_string())?;
        for row in rows {
            let (key, value, updated_at) = row.map_err(|error| error.to_string())?;

            let value = match crate::crypto::decrypt(&value) {
                Ok(_) => value,
                Err(_) => match crate::crypto::decrypt_with_key_file(&value, &legacy_key) {
                    Ok(plaintext) => {
                        crate::crypto::encrypt(&plaintext).map_err(|error| error.to_string())?
                    }
                    // A key this build cannot read either is worse than no
                    // key: it would look configured and fail every poll.
                    Err(_) => {
                        summary.unreadable_secrets += 1;
                        continue;
                    }
                },
            };

            let inserted = insert
                .execute(params![platform_name(&key), value, updated_at])
                .map_err(|error| error.to_string())?;
            summary.secrets += inserted;
        }
        drop(insert);
    }

    // Then the balance history.
    if history_present {
        let mut stmt = source
            .prepare(
                "SELECT timestamp, currency, total, topped, granted, service_status FROM balance_history",
            )
            .map_err(|error| error.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, f64>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, f64>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(|error| error.to_string())?;

        let mut insert = tx
            .prepare(
                "INSERT INTO balance_history
                    (account_id, platform, timestamp, currency, total, topped, granted, service_status)
                 SELECT ?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (
                     SELECT 1 FROM balance_history
                     WHERE account_id = ?1 AND timestamp = ?2 AND currency = ?3
                 )",
            )
            .map_err(|error| error.to_string())?;
        for row in rows {
            let (timestamp, currency, total, topped, granted, status) =
                row.map_err(|error| error.to_string())?;
            let inserted = insert
                .execute(params![
                    KEY_DEEPSEEK,
                    timestamp,
                    currency,
                    total,
                    topped,
                    granted,
                    status
                ])
                .map_err(|error| error.to_string())?;
            summary.history_records += inserted;
        }
        drop(insert);
        // Imported rows land before they know an account; the platform they
        // were written under is the first account's id.
        tx.execute(
            "UPDATE balance_history SET account_id = platform WHERE account_id = ''",
            [],
        )
        .map_err(|error| error.to_string())?;
    }

    tx.commit().map_err(|error| error.to_string())?;

    let _ = log_line(&format!(
        "imported from {}: {} keys, {} unreadable, {} history rows",
        legacy_path.display(),
        summary.secrets,
        summary.unreadable_secrets,
        summary.history_records
    ));

    Ok(summary)
}

/// Whether the database holds a table of that name.
fn table_exists(conn: &Connection, name: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![name],
        |row| row.get::<_, i64>(0),
    )
    .map(|found| found == 1)
    .map_err(|error| error.to_string())
}

/// A throwaway copy of the earlier database, removed when it goes out of scope.
struct LegacyCopy {
    directory: std::path::PathBuf,
}

impl LegacyCopy {
    /// Copies the database, and whichever of its log files are beside it.
    fn take(path: &std::path::Path) -> Result<Self, String> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("dsmon-import-{}-{sequence}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;

        let database = directory.join("legacy.db");
        std::fs::copy(path, &database).map_err(|error| error.to_string())?;

        for suffix in ["-wal", "-shm"] {
            let mut side = path.as_os_str().to_owned();
            side.push(suffix);
            let side = std::path::PathBuf::from(side);
            if side.exists() {
                let mut target = database.clone().into_os_string();
                target.push(suffix);
                let _ = std::fs::copy(&side, std::path::PathBuf::from(target));
            }
        }

        Ok(Self { directory })
    }

    fn database(&self) -> std::path::PathBuf {
        self.directory.join("legacy.db")
    }
}

impl Drop for LegacyCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// Maps a legacy secret name onto the platform it belongs to.
fn platform_name(key: &str) -> &str {
    LEGACY_SECRET_NAMES
        .iter()
        .find(|(old, _)| *old == key)
        .map(|(_, new)| *new)
        .unwrap_or(key)
}
