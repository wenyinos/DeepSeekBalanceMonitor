/// The marker a settings-page restore leaves for the next start.

const RESTORE_MARKER: &str = ".restore-pending";

/// Copies the live database, the key file and the configuration into a new
/// folder, so a restore can put all three back together.
pub fn backup_now(parent: &std::path::Path) -> Result<std::path::PathBuf, String> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let directory = parent.join(format!("dsmon-backup-{stamp}"));
    let temporary = parent.join(format!(
        "dsmon-backup-{stamp}.tmp-{}-{sequence}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temporary);
    std::fs::create_dir_all(&temporary).map_err(|error| error.to_string())?;

    let result = (|| -> Result<(), String> {
        let database = temporary.join("dsmon.db");
        let conn = open_db()?;
        conn.execute(
            "VACUUM INTO ?1",
            params![database.to_string_lossy().to_string()],
        )
        .map_err(|error| error.to_string())?;
        drop(conn);

        let key = paths::secret_key_file();
        if key.exists() {
            copy_private(&key, &temporary.join(".secure_settings.key"))?;
        }

        let config = paths::config_file();
        if config.exists() {
            std::fs::copy(&config, temporary.join("config.json"))
                .map_err(|error| error.to_string())?;
        }

        if directory.exists() {
            return Err(format!(
                "the backup folder {} already exists",
                directory.display()
            ));
        }
        std::fs::rename(&temporary, &directory).map_err(|error| error.to_string())
    })();

    match result {
        Ok(()) => Ok(directory),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&temporary);
            Err(error)
        }
    }
}

/// Copies a file that has to stay private (the key file) with `0o600` from
/// the moment it exists, rather than copying first and fixing permissions
/// afterwards.
fn copy_private(source: &std::path::Path, target: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    let mut source_file = std::fs::File::open(source).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    let mut target_file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(target)
            .map_err(|error| error.to_string())?
    };
    #[cfg(not(unix))]
    let mut target_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|error| error.to_string())?;
    std::io::copy(&mut source_file, &mut target_file).map_err(|error| error.to_string())?;
    target_file.flush().map_err(|error| error.to_string())?;
    target_file.sync_all().map_err(|error| error.to_string())
}

/// Validates a backup folder and asks the next start to put it in place.
pub fn request_restore(source: &std::path::Path) -> Result<(), String> {
    if !source.join("dsmon.db").is_file() {
        return Err("the folder has no dsmon.db".to_owned());
    }
    let key = source.join(".secure_settings.key");
    let key_len = std::fs::metadata(&key)
        .map_err(|error| format!("the key file cannot be read: {error}"))?
        .len();
    if key_len != 32 {
        return Err("the key file is not a 32-byte key".to_owned());
    }
    let state = paths::state_dir();
    let canonical_source = source.canonicalize().map_err(|error| error.to_string())?;
    let canonical_state = state.canonicalize().unwrap_or(state);
    if canonical_source == canonical_state {
        return Err("a backup cannot be restored onto the live state directory".to_owned());
    }
    let marker = paths::state_dir().join(RESTORE_MARKER);
    paths::ensure_dir(&paths::state_dir()).map_err(|error| error.to_string())?;
    std::fs::write(&marker, source.display().to_string()).map_err(|error| error.to_string())
}

/// Applies a restore that was requested from the settings page.
///
/// Runs before the database is opened: replacing a live SQLite file under its
/// connections is not something the next WAL frame would survive.
pub fn apply_pending_restore() -> Result<Option<std::path::PathBuf>, String> {
    let marker = paths::state_dir().join(RESTORE_MARKER);
    if !marker.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&marker).map_err(|error| error.to_string())?;
    let source = std::path::PathBuf::from(text.trim());
    if !source.is_dir() {
        let _ = std::fs::remove_file(&marker);
        let _ = log_line(&format!(
            "The requested restore folder {} is gone; the request was dropped.",
            source.display()
        ));
        return Ok(None);
    }
    let source_db = source.join("dsmon.db");
    let source_key = source.join(".secure_settings.key");
    if !source_db.is_file() || !source_key.is_file() {
        return Err(format!(
            "the restore folder {} is no longer complete",
            source.display()
        ));
    }
    if std::fs::metadata(&source_key)
        .map(|meta| meta.len() != 32)
        .unwrap_or(true)
    {
        return Err("the backup's key file is not a 32-byte key".to_owned());
    }

    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let database = paths::history_db_file();
    let config = paths::config_file();
    let key = paths::secret_key_file();
    paths::ensure_dir(&paths::state_dir()).map_err(|error| error.to_string())?;
    paths::ensure_dir(&paths::config_dir()).map_err(|error| error.to_string())?;

    let mut moved: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    let rollback = |moved: &[(std::path::PathBuf, std::path::PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
    };

    for suffix in ["", "-wal", "-shm"] {
        let mut current = database.clone().into_os_string();
        current.push(suffix);
        let current = std::path::PathBuf::from(current);
        if current.exists() {
            let mut keep = current.clone().into_os_string();
            keep.push(format!(".before-restore-{stamp}"));
            let keep = std::path::PathBuf::from(keep);
            std::fs::rename(&current, &keep).map_err(|error| error.to_string())?;
            moved.push((current, keep));
        }
    }
    if config.exists() {
        let mut keep = config.clone().into_os_string();
        keep.push(format!(".before-restore-{stamp}"));
        let keep = std::path::PathBuf::from(keep);
        std::fs::rename(&config, &keep).map_err(|error| error.to_string())?;
        moved.push((config.clone(), keep));
    }
    if key.exists() {
        let mut keep = key.clone().into_os_string();
        keep.push(format!(".before-restore-{stamp}"));
        let keep = std::path::PathBuf::from(keep);
        std::fs::rename(&key, &keep).map_err(|error| error.to_string())?;
        moved.push((key.clone(), keep));
    }

    let copied = (|| -> Result<(), String> {
        std::fs::copy(&source_db, &database).map_err(|error| error.to_string())?;
        copy_private(&source_key, &key)?;
        let source_config = source.join("config.json");
        if source_config.exists() {
            std::fs::copy(&source_config, &config).map_err(|error| error.to_string())?;
        }
        Ok(())
    })();

    if let Err(error) = copied {
        rollback(&moved);
        return Err(error);
    }

    std::fs::remove_file(&marker).map_err(|error| error.to_string())?;
    Ok(Some(source))
}
