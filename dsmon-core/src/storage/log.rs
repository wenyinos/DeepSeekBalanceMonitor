/// Appends a line to `app.log`.
///
/// A log left alone grows without bound; past 2 MiB it is rotated to
/// `app.log.1`, which keeps one previous generation around. A message is
/// written on one line: newlines are flattened so a multi-line platform error
/// cannot forge log entries.

pub fn log_line(message: &str) -> std::io::Result<()> {
    use std::io::Write;
    paths::ensure_dir(&paths::state_dir())?;
    let path = paths::log_file();
    if std::fs::metadata(&path)
        .map(|meta| meta.len() > 2 * 1024 * 1024)
        .unwrap_or(false)
    {
        let mut old = path.clone().into_os_string();
        old.push(".1");
        let _ = std::fs::rename(&path, std::path::PathBuf::from(old));
    }
    let message = message.replace(['\n', '\r'], " ");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "[{}] {}", time::now(), message)
}

/// Drops log lines older than the retention window.
pub fn prune_logs(retention_days: u64) -> std::io::Result<()> {
    paths::ensure_dir(&paths::state_dir())?;
    let path = paths::log_file();
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };

    let cutoff = Local::now().naive_local() - ChronoDuration::days(retention_days as i64);
    let mut changed = false;
    let mut retained = String::new();
    for line in content.lines() {
        if keep_log_line(line, cutoff) {
            retained.push_str(line);
            retained.push('\n');
        } else {
            changed = true;
        }
    }
    if changed {
        std::fs::write(&path, retained)?;
    }
    Ok(())
}

fn keep_log_line(line: &str, cutoff: chrono::NaiveDateTime) -> bool {
    let Some(timestamp) = line.strip_prefix('[').and_then(|rest| rest.get(..19)) else {
        return true;
    };
    chrono::NaiveDateTime::parse_from_str(timestamp, "%Y-%m-%d %H:%M:%S")
        .map(|logged_at| logged_at >= cutoff)
        .unwrap_or(true)
}
