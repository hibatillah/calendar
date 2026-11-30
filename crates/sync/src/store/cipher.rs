//! Opening the cache file: encryption with SQLCipher (cargo feature `sqlcipher`), upgrading an
//! existing plaintext cache, setting aside a cache nobody can read, and importing the cache of the
//! app's former name.
//!
//! The key is 32 random bytes protected by DPAPI and stored beside the database
//! (`brief_platform::key`). The cache can be fetched from Google again, but it also holds the write
//! and send journals, so no file is ever deleted because this build cannot read it:
//!
//! - a file that is unreadable and has no key beside it (damaged), or whose key cannot be
//!   unprotected (another Windows account), is renamed to `calendar.db.unreadable` (and the key to
//!   `cache.key.unreadable`) and a new cache is started; the old files stay for inspection;
//! - a plain build that meets a file made by an encrypting build (a key file is beside it) stops
//!   with [`Error::CacheEncrypted`] and touches nothing;
//! - an I/O error on any of these files is reported, never treated as "unreadable".
//!
//! Every step that changes files runs under one named mutex, so the tray and the window cannot
//! interleave an upgrade or a reset. Without the `sqlcipher` feature the file is plain SQLite and
//! [`Encryption::Plaintext`] says so.

use crate::Error;
use brief_platform::{instance, paths::CACHE_FILE_NAME};
use rusqlite::{Connection, ErrorCode};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[cfg(feature = "sqlcipher")]
use brief_platform::key::{DatabaseKey, KeyError};

/// Whether this build encrypts the cache. The cargo feature `sqlcipher` turns it on. The tray and
/// the window must be built with the same setting; see docs/architecture.md.
pub const ENCRYPTED_BUILD: bool = cfg!(feature = "sqlcipher");

/// How the open cache is stored on disk. The Privacy page should show this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encryption {
    /// SQLCipher, AES-256, key protected by DPAPI for the current Windows user.
    Encrypted,
    /// Plain SQLite: this build was made without the `sqlcipher` feature.
    Plaintext,
}

/// Mutex name for the upgrade, the reset and the plain-build recovery.
const CACHE_LOCK: &str = r"Local\BriefCacheUpgrade";
const LOCK_WAIT: Duration = Duration::from_secs(30);

/// SQLite's answer when a file is not a database it can read: a wrong or missing key, an encrypted
/// file opened as plaintext, or damage.
fn not_a_database(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _) if failure.code == ErrorCode::NotADatabase
    )
}

/// The first read of a keyed or plain connection, which is where a wrong key shows up.
fn probe(connection: &Connection) -> rusqlite::Result<()> {
    connection.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);

    PathBuf::from(name)
}

/// The database file with its WAL and shared-memory companions.
fn files_of(path: &Path) -> [PathBuf; 3] {
    [
        path.to_owned(),
        sibling(path, "-wal"),
        sibling(path, "-shm"),
    ]
}

fn remove_files(path: &Path) -> io::Result<()> {
    for file in files_of(path) {
        match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }

    Ok(())
}

fn storage_error(path: &Path) -> Error {
    Error::Storage(rusqlite::Error::InvalidPath(path.to_owned()))
}

/// Moves the database and its companions to `<name>.unreadable`, replacing an older set. Nothing
/// is deleted except the previous set-aside copy.
fn set_aside(path: &Path) -> io::Result<()> {
    for file in files_of(path) {
        if !file.exists() {
            continue;
        }
        let target = sibling(&file, ".unreadable");
        match fs::remove_file(&target) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        fs::rename(&file, &target)?;
    }

    Ok(())
}

/// Takes the named mutex, waiting for the other process. A mutex that cannot be created counts as
/// free, so a failure here never stops the app from starting.
fn hold_lock() -> Option<instance::Instance> {
    let started = Instant::now();
    loop {
        match instance::acquire(CACHE_LOCK) {
            Ok(held) => return held,
            Err(instance::AlreadyRunning) if started.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(instance::AlreadyRunning) => return None,
        }
    }
}

/// A crash between the two renames of an upgrade leaves only `<name>.bak`: put it back.
fn recover_interrupted_upgrade(path: &Path) -> Result<(), Error> {
    let backup = sibling(path, ".bak");
    if !path.exists() && backup.exists() {
        let _guard = hold_lock();
        if !path.exists() && backup.exists() {
            fs::rename(&backup, path).map_err(|_| storage_error(path))?;
            tracing::warn!(action = "cache_upgrade_recovered");
        }
    }

    Ok(())
}

/// Opens (creating if needed) the cache in `directory`.
pub(super) fn open(directory: &Path) -> Result<(Connection, Encryption), Error> {
    fs::create_dir_all(directory).map_err(|_| storage_error(directory))?;
    let path = directory.join(CACHE_FILE_NAME);
    recover_interrupted_upgrade(&path)?;

    open_for_build(directory, &path)
}

#[cfg(not(feature = "sqlcipher"))]
fn open_for_build(directory: &Path, path: &Path) -> Result<(Connection, Encryption), Error> {
    let connection = Connection::open(path)?;
    match probe(&connection) {
        Ok(()) => return Ok((connection, Encryption::Plaintext)),
        Err(error) if not_a_database(&error) => {}
        Err(error) => return Err(error.into()),
    }
    drop(connection);

    // Not readable as plain SQLite. Decide under the mutex, so the other process cannot be midway
    // through its own recovery.
    let _guard = hold_lock();
    let connection = Connection::open(path)?;
    match probe(&connection) {
        Ok(()) => return Ok((connection, Encryption::Plaintext)),
        Err(error) if not_a_database(&error) => {}
        Err(error) => return Err(error.into()),
    }
    drop(connection);
    if directory.join(brief_platform::key::KEY_FILE_NAME).exists() {
        // A key file means an encrypting build made this file: it is not damaged, this build just
        // cannot read it. Do not touch it.
        return Err(Error::CacheEncrypted);
    }

    tracing::warn!(action = "cache_set_aside", reason = "unreadable");
    set_aside(path).map_err(|_| storage_error(path))?;

    Ok((Connection::open(path)?, Encryption::Plaintext))
}

#[cfg(feature = "sqlcipher")]
fn open_for_build(directory: &Path, path: &Path) -> Result<(Connection, Encryption), Error> {
    // The common case needs no lock: a readable key and a file it opens.
    if let Ok(key) = DatabaseKey::load_or_create(directory)
        && let Some(connection) = open_keyed(path, &key)?
    {
        return Ok((connection, Encryption::Encrypted));
    }

    // Anything else changes files, so it happens under the mutex, from a fresh look at the files.
    let _guard = hold_lock();
    let key = match DatabaseKey::load_or_create(directory) {
        Ok(key) => key,
        Err(KeyError::Unreadable) => {
            // DPAPI refused the key file (another Windows account) or it is damaged, so the
            // database it protected can never be opened: keep both aside and start over.
            tracing::warn!(action = "cache_set_aside", reason = "key_unreadable");
            set_aside(path).map_err(|_| Error::Key(KeyError::Storage))?;
            DatabaseKey::set_aside(directory).map_err(|_| Error::Key(KeyError::Storage))?;
            DatabaseKey::load_or_create(directory).map_err(Error::Key)?
        }
        Err(error) => return Err(Error::Key(error)),
    };
    if let Some(connection) = open_keyed(path, &key)? {
        return Ok((connection, Encryption::Encrypted));
    }
    if is_plaintext(path)? {
        upgrade_plaintext(path, &key)?;
        tracing::info!(action = "cache_encrypted");
    } else {
        tracing::warn!(action = "cache_set_aside", reason = "unreadable");
        set_aside(path).map_err(|_| Error::Key(KeyError::Storage))?;
    }

    match open_keyed(path, &key)? {
        Some(connection) => Ok((connection, Encryption::Encrypted)),
        None => Err(Error::Key(KeyError::Unreadable)),
    }
}

/// A connection with `key` applied. `None` when the file exists but the key does not open it; a
/// file that does not exist yet opens as a new encrypted database.
#[cfg(feature = "sqlcipher")]
pub(super) fn open_keyed(path: &Path, key: &DatabaseKey) -> Result<Option<Connection>, Error> {
    let connection = Connection::open(path)?;
    // Raw 256-bit key: SQLCipher skips the password KDF for `x'<hex>'`.
    connection.execute_batch(&format!("PRAGMA key = \"{}\";", key.sqlcipher_literal()))?;

    match probe(&connection) {
        Ok(()) => Ok(Some(connection)),
        Err(error) if not_a_database(&error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

#[cfg(feature = "sqlcipher")]
fn is_plaintext(path: &Path) -> Result<bool, Error> {
    let connection = Connection::open(path)?;

    match probe(&connection) {
        Ok(()) => Ok(true),
        Err(error) if not_a_database(&error) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Re-encrypts a plaintext cache with `sqlcipher_export` into a new file and checks that it opens
/// with the key. Then the plaintext file is renamed to `<name>.bak`, the new file renamed into
/// place and the backup removed; a crash between the renames leaves the backup, which the next
/// open puts back (`recover_interrupted_upgrade`), so there is never a moment without a database.
/// If another process still has the plaintext file open, its rename fails and nothing changes.
#[cfg(feature = "sqlcipher")]
fn upgrade_plaintext(path: &Path, key: &DatabaseKey) -> Result<(), Error> {
    let staging = sibling(path, ".upgrading");
    remove_files(&staging).map_err(|_| Error::Key(KeyError::Storage))?;
    {
        let source = Connection::open(path)?;
        let user_version: i64 = source.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        source.execute(
            "ATTACH DATABASE ?1 AS encrypted KEY ?2",
            rusqlite::params![staging.to_string_lossy(), key.sqlcipher_literal()],
        )?;
        source.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
        source.execute_batch(&format!(
            "PRAGMA encrypted.user_version = {user_version}; DETACH DATABASE encrypted;"
        ))?;
    }
    if open_keyed(&staging, key)?.is_none() {
        let _ = remove_files(&staging);

        return Err(Error::Key(KeyError::Unreadable));
    }

    let backup = sibling(path, ".bak");
    remove_files(&backup).map_err(|_| Error::Key(KeyError::Storage))?;
    if fs::rename(path, &backup).is_err() {
        let _ = remove_files(&staging);

        return Err(Error::Key(KeyError::Storage));
    }
    // The old file's WAL companions belong to the plaintext database, not to the new file.
    for companion in [sibling(path, "-wal"), sibling(path, "-shm")] {
        let _ = fs::remove_file(companion);
    }
    if fs::rename(&staging, path).is_err() {
        let _ = fs::rename(&backup, path);

        return Err(Error::Key(KeyError::Storage));
    }
    let _ = remove_files(&backup);

    Ok(())
}

/// Brings the cache of the app's former name into `directory` as a plain SQLite file and returns
/// whether there was one. The old files are copied to a staging folder first and read from there,
/// so the old cache is never opened, locked or checkpointed, and SQLite merges its WAL itself. The
/// next `Store::open` of `directory` encrypts the result when this build supports that.
pub fn import_legacy_cache(legacy_directory: &Path, directory: &Path) -> io::Result<bool> {
    let legacy_path = legacy_directory.join(CACHE_FILE_NAME);
    if !legacy_path.is_file() {
        return Ok(false);
    }
    fs::create_dir_all(directory)?;
    let staging_directory = directory.join("legacy-import");
    let _ = fs::remove_dir_all(&staging_directory);
    fs::create_dir_all(&staging_directory)?;
    let staged = staging_directory.join(CACHE_FILE_NAME);
    for (from, to) in files_of(&legacy_path).into_iter().zip(files_of(&staged)) {
        match fs::copy(&from, &to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }

    let produced = directory.join(format!("{CACHE_FILE_NAME}.importing"));
    let _ = remove_files(&produced);
    let imported = copy_through_sqlite(&staged, &produced);
    let _ = fs::remove_dir_all(&staging_directory);
    if let Err(error) = imported {
        let _ = remove_files(&produced);
        tracing::warn!(action = "legacy_cache_unreadable");

        return match error {
            // The old cache is damaged: nothing to bring over, the cache is rebuilt from Google.
            rusqlite::Error::SqliteFailure(failure, _)
                if matches!(
                    failure.code,
                    ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt
                ) =>
            {
                Ok(false)
            }
            // Anything else (disk full, busy) may pass: report it so the move is retried.
            other => Err(io::Error::other(other)),
        };
    }

    fs::rename(&produced, directory.join(CACHE_FILE_NAME))?;

    Ok(true)
}

/// A consistent single-file copy of `source`, including whatever its WAL held.
fn copy_through_sqlite(source: &Path, produced: &Path) -> rusqlite::Result<()> {
    let connection = Connection::open(source)?;
    probe(&connection)?;
    connection.execute("VACUUM INTO ?1", [produced.to_string_lossy()])?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    fn directory() -> PathBuf {
        let path = std::env::temp_dir().join(format!("brief-cache-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();

        path
    }

    fn plain_cache_with_an_account(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA user_version = 1;
                 CREATE TABLE accounts (account_id TEXT PRIMARY KEY, email TEXT NOT NULL,
                     name TEXT NOT NULL, picture TEXT NOT NULL) WITHOUT ROWID;
                 INSERT INTO accounts VALUES ('legacy-account', 'old@example.com', 'Old', '');",
            )
            .unwrap();
    }

    #[test]
    fn a_damaged_cache_file_is_set_aside_not_deleted_and_the_app_starts_with_an_empty_cache() {
        let directory = directory();
        let damaged = vec![0x5a; 4096];
        fs::write(directory.join(CACHE_FILE_NAME), &damaged).unwrap();

        let store = Store::open(&directory).unwrap();

        assert!(store.accounts().unwrap().is_empty());
        assert_eq!(
            fs::read(directory.join(format!("{CACHE_FILE_NAME}.unreadable"))).unwrap(),
            damaged,
            "the unreadable file is kept, so a journal in it is not destroyed"
        );
        drop(store);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn an_interrupted_upgrade_leaves_a_backup_that_the_next_open_puts_back() {
        let directory = directory();
        let path = directory.join(CACHE_FILE_NAME);
        // The crash happened after the plaintext file was renamed to .bak and before the new file
        // took its place: only the backup exists.
        plain_cache_with_an_account(&sibling(&path, ".bak"));
        assert!(!path.exists());

        let store = Store::open(&directory).unwrap();

        assert_eq!(store.accounts().unwrap()[0].account_id, "legacy-account");
        assert!(!sibling(&path, ".bak").exists());
        drop(store);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn the_legacy_cache_is_imported_through_sqlite_and_the_original_is_untouched() {
        let (legacy, current) = (directory(), directory());
        let legacy_file = legacy.join(CACHE_FILE_NAME);
        plain_cache_with_an_account(&legacy_file);
        let before = fs::read(&legacy_file).unwrap();

        assert!(import_legacy_cache(&legacy, &current).unwrap());

        let store = Store::open(&current).unwrap();
        let accounts = store.accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].account_id, "legacy-account");
        assert_eq!(fs::read(&legacy_file).unwrap(), before);
        assert!(!current.join("legacy-import").exists());
        assert!(
            !current
                .join(format!("{CACHE_FILE_NAME}.importing"))
                .exists()
        );
        drop(store);
        for path in [legacy, current] {
            fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn a_missing_or_damaged_legacy_cache_imports_nothing() {
        let (legacy, current) = (directory(), directory());

        assert!(!import_legacy_cache(&legacy, &current).unwrap());
        fs::write(legacy.join(CACHE_FILE_NAME), vec![0x5a; 4096]).unwrap();
        assert!(!import_legacy_cache(&legacy, &current).unwrap());
        assert!(!current.join(CACHE_FILE_NAME).exists());
        for path in [legacy, current] {
            fs::remove_dir_all(path).unwrap();
        }
    }

    /// A build without encryption must not destroy a cache that an encrypting build made.
    #[cfg(not(feature = "sqlcipher"))]
    #[test]
    fn a_plain_build_refuses_an_encrypted_cache_and_leaves_it_and_its_key_alone() {
        let directory = directory();
        // What an encrypting build leaves: a file of random-looking bytes and a key file beside it.
        let encrypted: Vec<u8> = (0..8192_u32)
            .map(|n| (n.wrapping_mul(2654435761) >> 7) as u8)
            .collect();
        let key_file = directory.join(brief_platform::key::KEY_FILE_NAME);
        fs::write(directory.join(CACHE_FILE_NAME), &encrypted).unwrap();
        fs::write(&key_file, b"protected key blob").unwrap();

        let opened = Store::open(&directory);

        assert!(matches!(opened, Err(Error::CacheEncrypted)));
        assert_eq!(
            fs::read(directory.join(CACHE_FILE_NAME)).unwrap(),
            encrypted
        );
        assert_eq!(fs::read(&key_file).unwrap(), b"protected key blob");
        assert!(
            !directory
                .join(format!("{CACHE_FILE_NAME}.unreadable"))
                .exists()
        );
        fs::remove_dir_all(&directory).unwrap();
    }

    /// The rest needs SQLCipher, so it only runs in a build made with `--features sqlcipher`.
    #[cfg(feature = "sqlcipher")]
    mod encrypted {
        use super::*;

        const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";

        #[test]
        fn a_new_cache_is_encrypted_and_reopens_with_the_stored_key() {
            let directory = directory();

            let store = Store::open(&directory).unwrap();
            assert_eq!(store.encryption(), Encryption::Encrypted);
            store
                .upsert_account(&brief_google::Account {
                    account_id: "a".into(),
                    email: "a@example.com".into(),
                    name: "A".into(),
                    picture: String::new(),
                })
                .unwrap();
            drop(store);

            let bytes = fs::read(directory.join(CACHE_FILE_NAME)).unwrap();
            assert!(
                !bytes.starts_with(SQLITE_HEADER),
                "the file must not be plain SQLite"
            );
            assert!(!bytes.windows(13).any(|window| window == b"a@example.com"));
            assert!(directory.join(brief_platform::key::KEY_FILE_NAME).is_file());
            let reopened = Store::open(&directory).unwrap();
            assert_eq!(reopened.accounts().unwrap().len(), 1);
            drop(reopened);
            fs::remove_dir_all(&directory).unwrap();
        }

        #[test]
        fn the_wrong_key_cannot_open_the_file() {
            let directory = directory();
            drop(Store::open(&directory).unwrap());
            let other = DatabaseKey::load_or_create(&directory.join("other")).unwrap();

            let opened = open_keyed(&directory.join(CACHE_FILE_NAME), &other).unwrap();

            assert!(opened.is_none(), "a different key must not read the cache");
            let plain = Connection::open(directory.join(CACHE_FILE_NAME)).unwrap();
            assert!(probe(&plain).is_err(), "no key must not read it either");
            drop((opened, plain));
            fs::remove_dir_all(&directory).unwrap();
        }

        #[test]
        fn a_plaintext_cache_is_upgraded_in_place_keeping_its_rows() {
            let directory = directory();
            let path = directory.join(CACHE_FILE_NAME);
            plain_cache_with_an_account(&path);
            assert!(fs::read(&path).unwrap().starts_with(SQLITE_HEADER));

            let store = Store::open(&directory).unwrap();

            assert_eq!(store.encryption(), Encryption::Encrypted);
            assert_eq!(store.accounts().unwrap()[0].account_id, "legacy-account");
            drop(store);
            assert!(!fs::read(&path).unwrap().starts_with(SQLITE_HEADER));
            assert!(!sibling(&path, ".upgrading").exists());
            assert!(!sibling(&path, ".bak").exists());
            fs::remove_dir_all(&directory).unwrap();
        }

        #[test]
        fn a_key_that_cannot_be_unprotected_sets_both_files_aside_and_starts_over() {
            let directory = directory();
            drop(Store::open(&directory).unwrap());
            let key_file = directory.join(brief_platform::key::KEY_FILE_NAME);
            let database = fs::read(directory.join(CACHE_FILE_NAME)).unwrap();
            fs::write(&key_file, b"damaged").unwrap();

            let store = Store::open(&directory).unwrap();

            assert!(store.accounts().unwrap().is_empty());
            assert_eq!(store.encryption(), Encryption::Encrypted);
            assert_eq!(
                fs::read(directory.join(format!("{CACHE_FILE_NAME}.unreadable"))).unwrap(),
                database
            );
            assert_eq!(
                fs::read(
                    directory.join(format!("{}.unreadable", brief_platform::key::KEY_FILE_NAME))
                )
                .unwrap(),
                b"damaged"
            );
            drop(store);
            fs::remove_dir_all(&directory).unwrap();
        }

        #[test]
        fn an_io_error_on_the_key_file_stops_the_open_and_deletes_nothing() {
            let directory = directory();
            drop(Store::open(&directory).unwrap());
            let database = fs::read(directory.join(CACHE_FILE_NAME)).unwrap();
            let key_file = directory.join(brief_platform::key::KEY_FILE_NAME);
            fs::remove_file(&key_file).unwrap();
            fs::create_dir_all(&key_file).unwrap();

            let opened = Store::open(&directory);

            assert!(matches!(opened, Err(Error::Key(KeyError::Storage))));
            assert_eq!(fs::read(directory.join(CACHE_FILE_NAME)).unwrap(), database);
            fs::remove_dir_all(&directory).unwrap();
        }
    }
}
