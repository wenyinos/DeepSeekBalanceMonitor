//! Filesystem locations for configuration and state.
//!
//! This build keeps everything in a directory of its own, named after its
//! executable. The earlier builds keep theirs under a name of their own, and
//! that separation is the point: this build used to share their directory, where
//! its `config.json` and log were written over theirs and theirs over its.

use std::path::{Path, PathBuf};

#[cfg(test)]
use std::sync::OnceLock;

/// Directory this build keeps its files under.
const APP_DIR: &str = "dsmon2";

/// Redirects every path function to one scratch root during tests.
#[cfg(test)]
pub static TEST_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Sets the scratch root every path function should answer from.
///
/// Returns whether this call installed the root. The first caller wins, which
/// keeps all tests in one process looking at the same directory without
/// mutating the environment while other threads read it.
#[cfg(test)]
pub fn set_test_root(root: PathBuf) -> bool {
    TEST_ROOT.set(root).is_ok()
}

#[cfg(test)]
fn test_root() -> Option<PathBuf> {
    TEST_ROOT.get().cloned()
}

#[cfg(not(test))]
fn test_root() -> Option<PathBuf> {
    None
}

/// Directory the earlier builds use, for finding their data — and for moving
/// this build's files out of it, once.
#[cfg(unix)]
const EARLIER_DIR: &str = "deepseek-balance-monitor";

/// Directory name used under `%APPDATA%` by the earlier Windows build.
#[cfg(windows)]
const EARLIER_DIR: &str = "DeepSeek Balance Monitor";

#[cfg(windows)]
fn base_dir(env_var: &str, _fallback: &str) -> PathBuf {
    match std::env::var_os(env_var) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from("."),
    }
}

#[cfg(unix)]
fn base_dir(env_var: &str, fallback: &str) -> PathBuf {
    if let Some(value) = std::env::var_os(env_var) {
        if !value.is_empty() {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                return path;
            }
        }
    }
    let home = match std::env::var_os("HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from("."),
    };
    home.join(fallback)
}

/// Configuration directory: `%APPDATA%\dsmon2` on Windows,
/// `$XDG_CONFIG_HOME/dsmon2` on Linux.
pub fn config_dir() -> PathBuf {
    if let Some(root) = test_root() {
        return root.join("config").join(APP_DIR);
    }
    #[cfg(windows)]
    {
        base_dir("APPDATA", "").join(APP_DIR)
    }
    #[cfg(unix)]
    {
        base_dir("XDG_CONFIG_HOME", ".config").join(APP_DIR)
    }
}

/// State directory holding the log, the history database and the secret key.
///
/// Windows keeps everything in the configuration directory; Linux follows the
/// XDG split and uses `$XDG_STATE_HOME/dsmon2`.
pub fn state_dir() -> PathBuf {
    if let Some(root) = test_root() {
        #[cfg(windows)]
        {
            let _ = root;
            return config_dir();
        }
        #[cfg(unix)]
        {
            return root.join("state").join(APP_DIR);
        }
    }
    #[cfg(windows)]
    {
        config_dir()
    }
    #[cfg(unix)]
    {
        base_dir("XDG_STATE_HOME", ".local/state").join(APP_DIR)
    }
}

/// The directory the earlier builds keep their configuration in.
///
/// Nothing is written here; it is where this build's own files may still be
/// sitting, waiting to be moved to [`config_dir`].
pub fn earlier_config_dir() -> PathBuf {
    if let Some(root) = test_root() {
        return root.join("config").join(EARLIER_DIR);
    }
    #[cfg(windows)]
    {
        base_dir("APPDATA", "").join(EARLIER_DIR)
    }
    #[cfg(unix)]
    {
        base_dir("XDG_CONFIG_HOME", ".config").join(EARLIER_DIR)
    }
}

/// The directory the earlier builds keep their state in.
pub fn earlier_state_dir() -> PathBuf {
    if let Some(root) = test_root() {
        #[cfg(windows)]
        {
            return earlier_config_dir();
        }
        #[cfg(unix)]
        {
            return root.join("state").join(EARLIER_DIR);
        }
    }
    #[cfg(windows)]
    {
        earlier_config_dir()
    }
    #[cfg(unix)]
    {
        base_dir("XDG_STATE_HOME", ".local/state").join(EARLIER_DIR)
    }
}

/// The entry a desktop reads at login, for starting with the session.
///
/// Always under the user's own autostart directory: the XDG one on Linux, and
/// nothing at all on Windows, where the registry holds the same idea.
///
/// `name` is the file's stem rather than a whole file name, so that each
/// program gets an entry of its own: the application and the widget start with
/// the session independently of one another.
pub fn autostart_file(name: &str) -> PathBuf {
    if let Some(root) = test_root() {
        return root
            .join("config")
            .join("autostart")
            .join(format!("{name}.desktop"));
    }
    base_dir("XDG_CONFIG_HOME", ".config")
        .join("autostart")
        .join(format!("{name}.desktop"))
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn log_file() -> PathBuf {
    state_dir().join("app.log")
}

/// The database this build owns.
pub fn history_db_file() -> PathBuf {
    state_dir().join("dsmon.db")
}

/// The database the earlier builds keep, in their own directory.
///
/// Opened read-only, and only by an explicit import: this build never writes
/// there, so the other versions keep working alongside it.
pub fn legacy_db_file() -> PathBuf {
    earlier_state_dir().join("balance_history.db")
}

pub fn history_db_marker_file() -> PathBuf {
    state_dir().join(".dsmon.db.initialized")
}

pub fn secret_key_file() -> PathBuf {
    state_dir().join(".secure_settings.key")
}

/// Creates a directory (and its parents) if it does not exist yet.
///
/// The configuration and state directories hold secrets, so on Unix they are
/// kept owner-only. An existing directory is tightened when it is looser than
/// that; a permission change that fails is not fatal.
pub fn ensure_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        if path == config_dir().as_path() || path == state_dir().as_path() {
            return create_private_dir(path);
        }
    }
    std::fs::create_dir_all(path)
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let Ok(metadata) = std::fs::metadata(path) else {
                return Ok(());
            };
            if !metadata.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "path exists and is not a directory",
                ));
            }
            let mode = metadata.permissions().mode() & 0o777;
            let tightened = mode & 0o700;
            if tightened != mode {
                let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(tightened));
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The directories are read out of the environment on every call, and the
    // crypto tests move them to a scratch directory. Asking for that
    // redirection first is what keeps it from landing between the two sides of
    // a comparison below.
    use crate::test_support::state_in_a_scratch_directory;

    #[test]
    fn config_file_sits_in_the_config_directory() {
        state_in_a_scratch_directory();

        assert_eq!(config_file(), config_dir().join("config.json"));
    }

    #[test]
    fn state_files_sit_in_the_state_directory() {
        state_in_a_scratch_directory();

        assert_eq!(log_file(), state_dir().join("app.log"));
        assert_eq!(secret_key_file(), state_dir().join(".secure_settings.key"));
    }

    #[test]
    fn this_build_keeps_its_own_database() {
        state_in_a_scratch_directory();

        // The earlier builds keep `balance_history.db`; this build must not
        // write there.
        assert_eq!(history_db_file(), state_dir().join("dsmon.db"));
        assert_ne!(
            history_db_file(),
            state_dir().join("balance_history.db"),
            "the earlier builds' database is off limits"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_state_next_to_config() {
        state_in_a_scratch_directory();

        assert_eq!(state_dir(), config_dir());
    }

    /// The two versions must not share a directory: this build used to write
    /// its own `config.json` and log over the earlier build's, in the place the
    /// earlier build reads them from.
    #[test]
    fn this_build_keeps_out_of_the_earlier_builds_directory() {
        state_in_a_scratch_directory();

        assert_ne!(config_dir(), earlier_config_dir());
        assert_ne!(state_dir(), earlier_state_dir());
        assert_eq!(
            legacy_db_file(),
            earlier_state_dir().join("balance_history.db"),
            "the import reads the database where the earlier build keeps it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn config_and_state_directories_are_private() {
        use std::os::unix::fs::PermissionsExt;

        state_in_a_scratch_directory();
        for directory in [config_dir(), state_dir()] {
            ensure_dir(&directory).expect("the directory is made");
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755))
                .expect("the directory can be loosened for the test");
            ensure_dir(&directory).expect("the existing directory is tightened");
            let mode = std::fs::metadata(&directory)
                .expect("the directory exists")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700, "{directory:?} should be owner-only");
        }
    }
}
