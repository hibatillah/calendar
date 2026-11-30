//! The key that encrypts the local cache: 32 random bytes, protected with the Windows Data
//! Protection API (DPAPI, current-user scope) and stored beside the database as `cache.key`.
//!
//! Only the Windows user who created the file can unprotect it, so the cache is unreadable when the
//! files are copied to another account or machine. Off Windows the file holds the key in the clear
//! behind a marker; that stand-in exists so the workspace builds and tests there, nothing more.
//! The key type has no `Debug`, so a key cannot reach a log by accident.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

#[cfg(windows)]
mod dpapi;
#[cfg(windows)]
use dpapi as backend;

#[cfg(not(windows))]
mod portable;
#[cfg(not(windows))]
use portable as backend;

pub const KEY_FILE_NAME: &str = "cache.key";
const KEY_BYTES: usize = 32;

/// The key file could not be read, created or unprotected. Never carries key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// The file exists but cannot be unprotected: another Windows user, a reinstalled profile or a
    /// damaged file. The database it protected cannot be opened any more.
    Unreadable,
    /// The directory or file could not be written.
    Storage,
}

impl fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unreadable => "The cache key cannot be read by this Windows account.",
            Self::Storage => "The cache key could not be stored.",
        })
    }
}

impl std::error::Error for KeyError {}

#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseKey([u8; KEY_BYTES]);

impl DatabaseKey {
    /// The key in SQLCipher's raw form, `x'<64 hex digits>'`, which skips the password KDF.
    pub fn sqlcipher_literal(&self) -> String {
        let hex: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();

        format!("x'{hex}'")
    }

    /// Reads the existing key, or creates and stores a new one. Safe to call from both processes
    /// at once: the first writer wins and the other reads its key.
    pub fn load_or_create(directory: &Path) -> Result<Self, KeyError> {
        if let Some(key) = Self::load(directory)? {
            return Ok(key);
        }
        fs::create_dir_all(directory).map_err(|_| KeyError::Storage)?;

        let key = Self(backend::random_bytes().map_err(|_| KeyError::Storage)?);
        let protected = backend::protect(&key.0).map_err(|_| KeyError::Storage)?;
        let final_path = key_path(directory);
        // Unique per call (the key itself differs), so threads and processes never share a temporary file.
        let suffix: String = key.0[..6]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let temporary = directory.join(format!("{KEY_FILE_NAME}.{suffix}.tmp"));
        fs::write(&temporary, protected).map_err(|_| KeyError::Storage)?;
        // A hard link fails when the name exists, so two creators can never replace each other.
        let linked = fs::hard_link(&temporary, &final_path);
        let _ = fs::remove_file(&temporary);

        match linked {
            Ok(()) => Ok(key),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                Self::load(directory)?.ok_or(KeyError::Storage)
            }
            Err(_) => Err(KeyError::Storage),
        }
    }

    /// `Ok(None)` when no key file exists. `KeyError::Unreadable` only when the file was read but
    /// cannot be unprotected (DPAPI refused it, or it is damaged); an I/O error is `Storage`.
    pub fn load(directory: &Path) -> Result<Option<Self>, KeyError> {
        let protected = match fs::read(key_path(directory)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            // A sharing violation, a scanner holding the file or a permission error says nothing
            // about the key itself: report it as storage trouble so nothing is rebuilt over it.
            Err(_) => return Err(KeyError::Storage),
        };
        let bytes = backend::unprotect(&protected).map_err(|_| KeyError::Unreadable)?;
        let key: [u8; KEY_BYTES] = bytes.try_into().map_err(|_| KeyError::Unreadable)?;

        Ok(Some(Self(key)))
    }

    /// Renames an unusable key file to `cache.key.unreadable` (replacing an older one) so a new key
    /// can be created without destroying the old file.
    pub fn set_aside(directory: &Path) -> io::Result<()> {
        let from = key_path(directory);
        let to = directory.join(format!("{KEY_FILE_NAME}.unreadable"));
        if !from.exists() {
            return Ok(());
        }
        match fs::remove_file(&to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }

        fs::rename(from, to)
    }
}

fn key_path(directory: &Path) -> PathBuf {
    directory.join(KEY_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> PathBuf {
        let path = std::env::temp_dir().join(format!("brief-key-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();

        path
    }

    #[test]
    fn a_key_is_created_once_and_reused_by_later_opens() {
        let directory = directory();

        assert!(DatabaseKey::load(&directory).unwrap().is_none());
        let first = DatabaseKey::load_or_create(&directory).unwrap();
        let second = DatabaseKey::load_or_create(&directory).unwrap();
        let loaded = DatabaseKey::load(&directory).unwrap().unwrap();

        assert!(first == second && second == loaded);
        let literal = first.sqlcipher_literal();
        assert_eq!(literal.len(), 2 + 64 + 1);
        assert!(literal.starts_with("x'") && literal.ends_with('\''));
        let other = directory.join("elsewhere");
        assert!(DatabaseKey::load_or_create(&other).unwrap() != first);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_key_file_is_dpapi_protected_not_the_raw_key() {
        let directory = directory();
        let key = DatabaseKey::load_or_create(&directory).unwrap();
        let stored = fs::read(key_path(&directory)).unwrap();

        assert!(
            !stored.windows(KEY_BYTES).any(|window| window == key.0),
            "the raw key must not appear in the file"
        );
        assert!(stored.len() > KEY_BYTES);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_damaged_key_file_is_unreadable_and_removal_allows_a_new_key() {
        let directory = directory();
        let original = DatabaseKey::load_or_create(&directory).unwrap();
        fs::write(key_path(&directory), b"not a protected blob").unwrap();

        assert_eq!(
            DatabaseKey::load_or_create(&directory).err(),
            Some(KeyError::Unreadable),
            "a damaged key is never silently replaced"
        );
        DatabaseKey::set_aside(&directory).unwrap();
        DatabaseKey::set_aside(&directory).unwrap();
        assert!(DatabaseKey::load_or_create(&directory).unwrap() != original);
        assert_eq!(
            fs::read(directory.join(format!("{KEY_FILE_NAME}.unreadable"))).unwrap(),
            b"not a protected blob",
            "the old file is kept"
        );
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn an_io_error_reading_the_key_file_is_storage_trouble_not_an_unreadable_key() {
        let directory = directory();
        // A directory where the file should be: reading it fails, whatever the platform.
        fs::create_dir_all(key_path(&directory)).unwrap();

        assert_eq!(DatabaseKey::load(&directory).err(), Some(KeyError::Storage));
        assert_eq!(
            DatabaseKey::load_or_create(&directory).err(),
            Some(KeyError::Storage)
        );
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn two_creators_at_once_end_up_with_the_same_key() {
        let directory = directory();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let directory = directory.clone();
                std::thread::spawn(move || DatabaseKey::load_or_create(&directory).unwrap())
            })
            .collect();
        let keys: Vec<DatabaseKey> = handles.into_iter().map(|h| h.join().unwrap()).collect();

        assert!(keys.windows(2).all(|pair| pair[0] == pair[1]));
        fs::remove_dir_all(&directory).unwrap();
    }
}
