/// Reads and decrypts a stored secret. Empty values read as absent.

pub fn read_secret(key: &str) -> Result<Option<String>, String> {
    let conn = open_db()?;
    let encrypted = match conn.query_row(
        "SELECT value FROM secure_settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, Vec<u8>>(0),
    ) {
        Ok(value) => value,
        Err(SqlError::QueryReturnedNoRows) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let value = crypto::decrypt(&encrypted)?;
    Ok((!value.trim().is_empty()).then_some(value))
}

/// The keys that have a stored secret, without decrypting any of them.
///
/// One query for the whole interface, instead of one `read_secret` per
/// account: the widget asks every two seconds and the settings page asks per
/// frame, and each of those used to be a separate AES decryption.
pub fn configured_secret_keys() -> Result<std::collections::BTreeSet<String>, String> {
    let conn = open_db()?;
    let mut stmt = conn
        .prepare("SELECT key FROM secure_settings")
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?;
    let mut keys = std::collections::BTreeSet::new();
    for row in rows {
        keys.insert(row.map_err(|error| error.to_string())?);
    }
    Ok(keys)
}

/// Reads and decrypts every stored secret once.
///
/// The settings page and the widget both need to know which accounts are
/// configured; doing it in one pass avoids `N` separate database opens and
/// decryptions for `N` accounts.
pub fn read_all_secrets() -> Result<std::collections::BTreeMap<String, String>, String> {
    let conn = open_db()?;
    let mut stmt = conn
        .prepare("SELECT key, value FROM secure_settings")
        .map_err(|error| error.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .map_err(|error| error.to_string())?;
    let mut secrets = std::collections::BTreeMap::new();
    for row in rows {
        let (key, encrypted) = row.map_err(|error| error.to_string())?;
        // One unreadable key must not hide every readable one from the
        // settings page; it is counted as missing instead.
        if let Ok(value) = crypto::decrypt(&encrypted) {
            if !value.trim().is_empty() {
                secrets.insert(key, value);
            }
        }
    }
    Ok(secrets)
}

/// Encrypts and stores a secret.
pub fn store_secret(key: &str, value: &str) -> Result<(), String> {
    let encrypted = crypto::encrypt(value.trim())?;
    let conn = open_db()?;
    conn.execute(
        "INSERT OR REPLACE INTO secure_settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
        params![key, encrypted, time::now()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

/// Removes a stored secret.
pub fn delete_secret(key: &str) -> Result<(), String> {
    let conn = open_db()?;
    conn.execute("DELETE FROM secure_settings WHERE key = ?1", params![key])
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// What the text typed into a key field means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput<'a> {
    /// Blank: leave whatever is stored alone.
    Keep,
    /// A single `0`: remove the stored value.
    Clear,
    /// Anything else: store this value.
    Set(&'a str),
}

/// Classifies a key field's contents.
///
/// The fields start empty and never show what is stored, so blank has to mean
/// "no change". `0` is the one value reserved for removal, and the settings page
/// spells that out next to the fields.
pub fn classify_key_input(value: &str) -> KeyInput<'_> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        KeyInput::Keep
    } else if trimmed == "0" {
        KeyInput::Clear
    } else {
        KeyInput::Set(trimmed)
    }
}
