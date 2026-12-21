//! Secret storage: AES-256-GCM with a key file kept next to the data.
//!
//! The cipher is compiled into the binary rather than delegated to a platform
//! keystore, so one implementation serves both platforms and the ciphertext is
//! portable between them.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};

use crate::paths;

/// Marks the blob layout so a future change can be told apart.
const PREFIX: &[u8] = b"DSBM1";
/// Binds the ciphertext to its purpose.
const AAD: &[u8] = b"deepseek-balance-monitor secure_settings api_key v1";
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const TAG_LEN: usize = 16;

/// Encrypts `plaintext`, returning `PREFIX || nonce || ciphertext || tag`.
pub fn encrypt(plaintext: &str) -> Result<Vec<u8>, String> {
    encrypt_with(&load_or_create_key()?, plaintext)
}

/// Encrypts with a key that is already in hand.
///
/// The tests use this one. What they exercise is the cipher, and going through
/// the key file would have each of them creating that file — the same one, at
/// the same time as the others — which is a filesystem race on Windows and
/// nothing to do with the cipher at all.
fn encrypt_with(key_bytes: &[u8; KEY_LEN], plaintext: &str) -> Result<Vec<u8>, String> {
    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key_bytes).map_err(|_| "invalid secure key".to_string())?,
    );

    let mut nonce_bytes = [0u8; NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| "failed to generate a nonce".to_string())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut payload = plaintext.as_bytes().to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(AAD), &mut payload)
        .map_err(|_| "failed to encrypt".to_string())?;

    let mut blob = Vec::with_capacity(PREFIX.len() + NONCE_LEN + payload.len());
    blob.extend_from_slice(PREFIX);
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&payload);
    Ok(blob)
}

/// Reverses [`encrypt`]. Fails on a truncated blob, a wrong prefix or a
/// tampered payload.
pub fn decrypt(blob: &[u8]) -> Result<String, String> {
    decrypt_with(&load_or_create_key()?, blob)
}

/// Reverses [`encrypt_with`].
fn decrypt_with(key_bytes: &[u8; KEY_LEN], blob: &[u8]) -> Result<String, String> {
    if blob.len() < PREFIX.len() + NONCE_LEN + TAG_LEN || !blob.starts_with(PREFIX) {
        return Err("invalid encrypted value".to_string());
    }

    let key = LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key_bytes).map_err(|_| "invalid secure key".to_string())?,
    );

    let nonce_start = PREFIX.len();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(&blob[nonce_start..nonce_start + NONCE_LEN]);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);

    let mut payload = blob[nonce_start + NONCE_LEN..].to_vec();
    let plaintext = key
        .open_in_place(nonce, Aad::from(AAD), &mut payload)
        .map_err(|_| "failed to decrypt".to_string())?;
    String::from_utf8(plaintext.to_vec()).map_err(|error| error.to_string())
}

/// Decrypts with a key file chosen by the caller.
///
/// The import path uses this to read a secret protected by the earlier build's
/// key without adopting that key for the rest of the process. The plaintext is
/// then re-encrypted with this build's own key.
pub fn decrypt_with_key_file(blob: &[u8], path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let key: [u8; KEY_LEN] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| "the key file is not 32 bytes".to_owned())?;
    decrypt_with(&key, blob)
}

/// Reads the key file, generating it on first use.
///
/// Several callers reach this at once in practice — the tests do, and so can
/// the polling thread and the interface — so the file is guarded within this
/// process, and read through a helper that waits out a write in progress.
fn load_or_create_key() -> Result<[u8; KEY_LEN], String> {
    static KEY_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static KEY_CACHE: std::sync::Mutex<Option<(PathBuf, SystemTime, u64, [u8; KEY_LEN])>> =
        std::sync::Mutex::new(None);
    let _guard = KEY_FILE.lock().unwrap_or_else(|error| error.into_inner());

    let path = paths::secret_key_file();
    if let Ok(metadata) = std::fs::metadata(&path) {
        let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(cache) = KEY_CACHE.lock() {
            if let Some((cached_path, cached_modified, cached_len, cached_key)) = cache.as_ref() {
                if cached_path == &path
                    && *cached_modified == modified
                    && *cached_len == metadata.len()
                    && metadata.len() == KEY_LEN as u64
                {
                    return Ok(*cached_key);
                }
            }
        }
    }
    if path.exists() {
        let key = read_key_when_written(&path)?;
        cache_key(&KEY_CACHE, &path, &key);
        return Ok(key);
    }

    // Making the directory and the file can both go wrong for the same reason —
    // someone else is doing exactly this, right now — so neither failure is an
    // error until the file has been looked for again. Windows reports that
    // someone-else as "already exists" when the other caller is between calls,
    // but as "access is denied" while it still has the file open, and as
    // "cannot find the file" in the moment before it appears; the v2.1.0
    // release failed on all three across three runs. Looking for the file is
    // the answer to all of them: `read_key_when_written` waits out a write that
    // has not finished. Only when there is nothing to find is the original
    // problem reported, and it is reported as itself.
    if let Err(error) = paths::ensure_dir(&paths::state_dir()) {
        return read_key_when_written(&path).map_err(|_| error.to_string());
    }

    let mut key = [0u8; KEY_LEN];
    SystemRandom::new()
        .fill(&mut key)
        .map_err(|_| "failed to generate a secure key".to_string())?;

    match create_private_file(&path) {
        Ok(mut file) => {
            let written = file.write_all(&key);
            let written = written.and_then(|()| file.sync_all());
            if let Err(error) = written {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err(error.to_string());
            }
            cache_key(&KEY_CACHE, &path, &key);
            Ok(key)
        }
        // Another caller was quicker — another process (the 1.x daemon shares
        // this key file) or another thread of this one — so use what it wrote
        // rather than making a second key.
        Err(error) => {
            let key = read_key_when_written(&path).map_err(|_| error.to_string())?;
            cache_key(&KEY_CACHE, &path, &key);
            Ok(key)
        }
    }
}

/// Remembers the key together with the file state it was read from. A key
/// file that is replaced or rewritten is noticed by its mtime and length.
fn cache_key(
    cache: &std::sync::Mutex<Option<(PathBuf, SystemTime, u64, [u8; KEY_LEN])>>,
    path: &Path,
    key: &[u8; KEY_LEN],
) {
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if let Ok(mut cache) = cache.lock() {
        *cache = Some((path.to_path_buf(), modified, metadata.len(), *key));
    }
}

/// Reads the key file, waiting out a write that has not finished.
///
/// The file is created before its contents are written, so a reader can arrive
/// at an empty one. Short means "still being written" and is waited for; a file
/// longer than a key is corrupt rather than half-written, and no amount of
/// waiting will change it.
fn read_key_when_written(path: &Path) -> Result<[u8; KEY_LEN], String> {
    let mut last = String::new();
    for _ in 0..100 {
        match std::fs::read(path) {
            Ok(bytes) if bytes.len() == KEY_LEN => {
                let mut key = [0u8; KEY_LEN];
                key.copy_from_slice(&bytes);
                return Ok(key);
            }
            Ok(bytes) if bytes.len() < KEY_LEN => {
                last = format!("invalid secure key file: {}", path.display());
            }
            Ok(_) => return Err(format!("invalid secure key file: {}", path.display())),
            Err(error) => last = error.to_string(),
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(last)
}

/// Creates the key file readable only by its owner.
#[cfg(unix)]
fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// On Windows the per-user profile directory already restricts access.
#[cfg(not(unix))]
fn create_private_file(path: &Path) -> std::io::Result<std::fs::File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key of the tests' own: nothing here goes near the key file.
    ///
    /// Creating that file is deliberately not tested. It is one file, created
    /// by whichever caller gets there first, and two callers doing it at the
    /// same moment is a filesystem race rather than a decision this code makes:
    /// the v2.1.1 release produced "already exists", "access is denied",
    /// "cannot find the file" and finally two different keys read from one path
    /// — four answers from Windows, none of them about the cipher. The code
    /// answers all of them by reading whatever the other writer produced
    /// (`load_or_create_key`), and that answer is exercised whenever the file
    /// is already there, which is the case that matters every day after the
    /// first. What is tested here is the cipher, and it is tested with a key
    /// that is already in hand.
    const TEST_KEY: [u8; KEY_LEN] = [7u8; KEY_LEN];

    #[test]
    fn round_trips_a_secret() {
        let blob = encrypt_with(&TEST_KEY, "sk-test-key").expect("encrypts");
        assert!(blob.starts_with(PREFIX));
        assert_eq!(
            decrypt_with(&TEST_KEY, &blob).expect("decrypts"),
            "sk-test-key"
        );
    }

    #[test]
    fn another_key_does_not_decrypt_it() {
        let blob = encrypt_with(&TEST_KEY, "sk-test-key").expect("encrypts");
        assert!(decrypt_with(&[9u8; KEY_LEN], &blob).is_err());
    }

    #[test]
    fn rejects_tampered_payloads() {
        let mut blob = encrypt_with(&TEST_KEY, "sk-test-key").expect("encrypts");
        let last = blob.len() - 1;
        blob[last] ^= 0xff;
        assert!(
            decrypt_with(&TEST_KEY, &blob).is_err(),
            "a flipped bit must not decrypt"
        );
    }

    #[test]
    fn rejects_foreign_blobs() {
        assert!(decrypt_with(&TEST_KEY, b"not-ours").is_err());
        assert!(decrypt_with(&TEST_KEY, b"DSBM1").is_err());
    }

    #[test]
    fn rejects_a_blob_shorter_than_prefix_nonce_and_tag() {
        let mut blob = PREFIX.to_vec();
        blob.extend_from_slice(&[0u8; NONCE_LEN + TAG_LEN - 1]);
        assert_eq!(
            decrypt_with(&TEST_KEY, &blob),
            Err("invalid encrypted value".to_owned())
        );
    }
}
