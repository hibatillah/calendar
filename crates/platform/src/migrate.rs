//! One-time move of the data the app kept under `%LOCALAPPDATA%\Calendar` (its name before Brief)
//! into the Brief data folder. The old folder and the old credential entries are only read, never
//! deleted, so the move can be repeated or abandoned without loss.
//!
//! What moves: the cache (through a caller-supplied import, because the cache is SQLite and the
//! sync crate owns that), `preferences.json`, `settings.json` if present, and the Credential
//! Manager entries from the old service name to the new one. Credential Manager entries belong to
//! the Windows user, not to a folder, so they are read and rewritten under the new target names.
//!
//! Safety rules: nothing existing is overwritten; every file is written to a temporary name and
//! renamed; a `pending` marker records that a move started, so an interrupted run resumes and a
//! `done` marker stops all later runs; a Brief folder that already holds a cache or preferences
//! (and has no `pending` marker) is left alone. Two processes starting together take a named mutex.

use crate::{instance, paths::CACHE_FILE_NAME, vault::Vault};
use std::{
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

/// Mutex both processes take around the move.
pub const LOCK_NAME: &str = r"Local\BriefMigration";
const STATE_FILE: &str = "legacy-migration.state";
/// Keys already handled by the credential step, one per line. A key listed here is never copied
/// again, so a credential the user removed (disconnect) does not come back on a retry.
const CREDENTIALS_FILE: &str = "legacy-migration.credentials";
const SMALL_FILES: [&str; 2] = ["preferences.json", "settings.json"];
const LOCK_WAIT: Duration = Duration::from_secs(10);

pub struct Plan<'a> {
    pub legacy_directory: &'a Path,
    pub directory: &'a Path,
    pub legacy_vault: &'a Vault,
    pub vault: &'a Vault,
    pub lock_name: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no old folder: a fresh install.
    NothingToMigrate,
    /// An earlier run finished.
    AlreadyDone,
    /// The Brief folder already had a cache or preferences and no move was in progress.
    KeptExistingData,
    Migrated {
        files: usize,
        cache: bool,
        credentials: usize,
    },
}

/// Which step failed. A failed move stays `pending` and is retried at the next start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrateError {
    Storage,
    Cache,
    Vault,
}

#[derive(PartialEq, Eq)]
enum State {
    Pending,
    Done,
}

/// `import_cache(legacy_directory, directory)` brings the old cache into the new folder and
/// returns whether there was one. It must write atomically: it is skipped on a retry once the new
/// cache file exists. `cached_accounts(directory)` lists the account ids in the new cache; only
/// credentials of those accounts are copied (an entry without a cached account is of no use and
/// may belong to something else), and it is asked only when a cache file exists.
pub fn migrate(
    plan: &Plan,
    import_cache: impl FnOnce(&Path, &Path) -> io::Result<bool>,
    cached_accounts: impl FnOnce(&Path) -> io::Result<Vec<String>>,
) -> Result<Outcome, MigrateError> {
    if !plan.legacy_directory.is_dir() {
        return Ok(Outcome::NothingToMigrate);
    }
    let _lock = hold(plan.lock_name);

    match read_state(plan.directory) {
        Some(State::Done) => return Ok(Outcome::AlreadyDone),
        Some(State::Pending) => {}
        None if holds_data(plan.directory) => {
            write_state(plan.directory, &State::Done)?;
            tracing::info!(action = "legacy_migration", outcome = "kept_existing_data");

            return Ok(Outcome::KeptExistingData);
        }
        None => {
            fs::create_dir_all(plan.directory).map_err(|_| MigrateError::Storage)?;
            write_state(plan.directory, &State::Pending)?;
        }
    }

    let mut files = 0;
    for name in SMALL_FILES {
        if copy_if_missing(plan.legacy_directory, plan.directory, name)
            .map_err(|_| MigrateError::Storage)?
        {
            files += 1;
        }
    }
    let cache = !plan.directory.join(CACHE_FILE_NAME).exists()
        && import_cache(plan.legacy_directory, plan.directory).map_err(|_| MigrateError::Cache)?;
    let accounts = if plan.directory.join(CACHE_FILE_NAME).exists() {
        cached_accounts(plan.directory).map_err(|_| MigrateError::Cache)?
    } else {
        Vec::new()
    };
    let credentials = copy_credentials(plan, &accounts)?;

    write_state(plan.directory, &State::Done)?;
    tracing::info!(
        action = "legacy_migration",
        outcome = "migrated",
        files,
        cache,
        credentials
    );

    Ok(Outcome::Migrated {
        files,
        cache,
        credentials,
    })
}

/// Takes the named mutex, waiting for the other process to finish its move. A mutex that cannot
/// be created counts as free, so a failure here never blocks the app.
fn hold(name: &str) -> Option<instance::Instance> {
    let started = Instant::now();
    loop {
        match instance::acquire(name) {
            Ok(held) => return held,
            Err(instance::AlreadyRunning) if started.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(instance::AlreadyRunning) => return None,
        }
    }
}

/// Copies the legacy credential of each cached account once. Returns how many were copied.
fn copy_credentials(plan: &Plan, accounts: &[String]) -> Result<usize, MigrateError> {
    let record_path = plan.directory.join(CREDENTIALS_FILE);
    let handled: Vec<String> = fs::read_to_string(&record_path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut copied = 0;
    for key in plan.legacy_vault.keys().map_err(|_| MigrateError::Vault)? {
        if !accounts.contains(&key) || handled.contains(&key) {
            continue;
        }
        if plan
            .vault
            .copy_one_from(plan.legacy_vault, &key)
            .map_err(|_| MigrateError::Vault)?
        {
            copied += 1;
        }
        // Recorded whether it was copied or already there, and before the next key, so a retry
        // never copies it again after the user removed it.
        let mut record = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&record_path)
            .map_err(|_| MigrateError::Storage)?;
        io::Write::write_all(&mut record, format!("{key}\n").as_bytes())
            .map_err(|_| MigrateError::Storage)?;
    }

    Ok(copied)
}

fn holds_data(directory: &Path) -> bool {
    directory.join(CACHE_FILE_NAME).exists() || directory.join("preferences.json").exists()
}

fn read_state(directory: &Path) -> Option<State> {
    match fs::read_to_string(directory.join(STATE_FILE)).ok()?.trim() {
        "done" => Some(State::Done),
        "pending" => Some(State::Pending),
        _ => None,
    }
}

fn write_state(directory: &Path, state: &State) -> Result<(), MigrateError> {
    let text = if *state == State::Done {
        "done"
    } else {
        "pending"
    };

    fs::write(directory.join(STATE_FILE), text).map_err(|_| MigrateError::Storage)
}

/// Copies `name` through a temporary file unless the destination exists or the source is missing.
fn copy_if_missing(from: &Path, to: &Path, name: &str) -> io::Result<bool> {
    let (source, destination) = (from.join(name), to.join(name));
    if destination.exists() || !source.is_file() {
        return Ok(false);
    }
    // Unique per call, so a leftover of a crashed run is never reused or clashes with a live one.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let temporary = to.join(format!("{name}.migrating.{}.{nanos}", std::process::id()));
    fs::copy(&source, &temporary)?;
    rename_with_retry(&temporary, &destination)?;

    Ok(true)
}

/// Virus scanners can hold a freshly written file for a moment on Windows; a short retry avoids a
/// failed move that would only repeat at the next start.
fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Err(_) if attempt < 5 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Secret;
    use std::cell::Cell;
    use uuid::Uuid;

    struct Fixture {
        root: std::path::PathBuf,
        legacy: std::path::PathBuf,
        current: std::path::PathBuf,
        legacy_vault: Vault,
        vault: Vault,
        lock: String,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("brief-migrate-test-{}", Uuid::new_v4()));
            let service = |name: &str| format!("brief.test.migrate.{name}.{}", Uuid::new_v4());
            let fixture = Self {
                legacy: root.join("Calendar"),
                current: root.join("Brief"),
                legacy_vault: Vault::new(&service("old")),
                vault: Vault::new(&service("new")),
                lock: format!(r"Local\BriefMigrationTest{}", Uuid::new_v4().simple()),
                root,
            };
            fs::create_dir_all(&fixture.root).unwrap();

            fixture
        }

        fn legacy_data(&self) {
            fs::create_dir_all(&self.legacy).unwrap();
            fs::write(self.legacy.join(CACHE_FILE_NAME), b"legacy-cache").unwrap();
            fs::write(self.legacy.join("preferences.json"), b"{\"old\":true}").unwrap();
            fs::create_dir_all(self.legacy.join("logs")).unwrap();
            fs::write(self.legacy.join("logs").join("calendar.log"), b"log").unwrap();
            for account in ["sub-1", "sub-2", "orphan"] {
                self.legacy_vault
                    .save(
                        account,
                        &Secret {
                            refresh_token: format!("token-{account}"),
                            scope: "scope".into(),
                        },
                    )
                    .unwrap();
            }
        }

        fn run(
            &self,
            import: impl FnOnce(&Path, &Path) -> io::Result<bool>,
        ) -> Result<Outcome, MigrateError> {
            migrate(
                &Plan {
                    legacy_directory: &self.legacy,
                    directory: &self.current,
                    legacy_vault: &self.legacy_vault,
                    vault: &self.vault,
                    lock_name: &self.lock,
                },
                import,
                // The imported cache knows two accounts; the "orphan" credential belongs to none.
                |_| Ok(vec!["sub-1".to_owned(), "sub-2".to_owned()]),
            )
        }

        fn copy_cache(from: &Path, to: &Path) -> io::Result<bool> {
            fs::create_dir_all(to)?;
            fs::copy(from.join(CACHE_FILE_NAME), to.join(CACHE_FILE_NAME))?;

            Ok(true)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            for vault in [&self.legacy_vault, &self.vault] {
                for key in vault.keys().unwrap_or_default() {
                    let _ = vault.delete(&key);
                }
            }
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_fresh_install_has_nothing_to_move_and_creates_nothing() {
        let fixture = Fixture::new();
        let called = Cell::new(false);

        let outcome = fixture.run(|_, _| {
            called.set(true);
            Ok(false)
        });

        assert_eq!(outcome, Ok(Outcome::NothingToMigrate));
        assert!(!called.get());
        assert!(!fixture.current.exists());
    }

    #[test]
    fn old_data_is_copied_once_and_the_old_folder_and_credentials_stay() {
        let fixture = Fixture::new();
        fixture.legacy_data();

        let outcome = fixture.run(Fixture::copy_cache);

        assert_eq!(
            outcome,
            Ok(Outcome::Migrated {
                files: 1,
                cache: true,
                credentials: 2
            })
        );
        assert_eq!(
            fs::read(fixture.current.join(CACHE_FILE_NAME)).unwrap(),
            b"legacy-cache"
        );
        assert_eq!(
            fs::read(fixture.current.join("preferences.json")).unwrap(),
            b"{\"old\":true}"
        );
        assert!(
            !fixture.current.join("logs").exists(),
            "logs are not migrated"
        );
        assert_eq!(
            fixture.vault.load("sub-2").unwrap().unwrap().refresh_token,
            "token-sub-2"
        );
        assert!(
            !fixture.vault.contains("orphan").unwrap(),
            "a credential without a cached account is not copied"
        );
        // Nothing of the old data was removed.
        assert_eq!(
            fs::read(fixture.legacy.join(CACHE_FILE_NAME)).unwrap(),
            b"legacy-cache"
        );
        assert_eq!(fixture.legacy_vault.keys().unwrap().len(), 3);

        // Later starts do nothing, even if the user changes the new files.
        fs::write(fixture.current.join("preferences.json"), b"{\"new\":true}").unwrap();
        let again = fixture.run(|_, _| panic!("a finished move must not import again"));
        assert_eq!(again, Ok(Outcome::AlreadyDone));
        assert_eq!(
            fs::read(fixture.current.join("preferences.json")).unwrap(),
            b"{\"new\":true}"
        );
    }

    #[test]
    fn a_brief_folder_that_already_has_data_wins_over_the_old_one() {
        let fixture = Fixture::new();
        fixture.legacy_data();
        fs::create_dir_all(&fixture.current).unwrap();
        fs::write(fixture.current.join(CACHE_FILE_NAME), b"new-cache").unwrap();

        let outcome = fixture.run(|_, _| panic!("existing data must not be imported over"));

        assert_eq!(outcome, Ok(Outcome::KeptExistingData));
        assert_eq!(
            fs::read(fixture.current.join(CACHE_FILE_NAME)).unwrap(),
            b"new-cache"
        );
        assert!(!fixture.current.join("preferences.json").exists());
        assert!(fixture.vault.keys().unwrap().is_empty());
        assert_eq!(
            fixture.run(|_, _| panic!("decided once")),
            Ok(Outcome::AlreadyDone)
        );
    }

    #[test]
    fn an_interrupted_move_resumes_without_overwriting_what_it_already_copied() {
        let fixture = Fixture::new();
        fixture.legacy_data();

        // The cache import fails after the small files were copied: the move stays pending.
        let failed = fixture.run(|_, _| Err(io::Error::other("disk full")));
        assert_eq!(failed, Err(MigrateError::Cache));
        assert!(fixture.current.join("preferences.json").exists());
        assert!(!fixture.current.join(CACHE_FILE_NAME).exists());
        assert!(fixture.vault.keys().unwrap().is_empty());
        assert!(read_state(&fixture.current).is_some_and(|state| state == State::Pending));

        // Something the user changed in the meantime survives the retry.
        fs::write(
            fixture.current.join("preferences.json"),
            b"{\"edited\":true}",
        )
        .unwrap();
        let resumed = fixture.run(Fixture::copy_cache);

        assert_eq!(
            resumed,
            Ok(Outcome::Migrated {
                files: 0,
                cache: true,
                credentials: 2
            })
        );
        assert_eq!(
            fs::read(fixture.current.join(CACHE_FILE_NAME)).unwrap(),
            b"legacy-cache"
        );
        assert_eq!(
            fs::read(fixture.current.join("preferences.json")).unwrap(),
            b"{\"edited\":true}"
        );
    }

    #[test]
    fn a_credential_the_user_removed_is_not_copied_again_by_a_retry() {
        let fixture = Fixture::new();
        fixture.legacy_data();
        fs::create_dir_all(&fixture.current).unwrap();
        fs::write(fixture.current.join(STATE_FILE), "pending").unwrap();
        fs::write(fixture.current.join(CACHE_FILE_NAME), b"already-imported").unwrap();
        // An earlier run copied sub-1; the user disconnected it (it is not in the vault now).
        fs::write(fixture.current.join(CREDENTIALS_FILE), "sub-1\n").unwrap();

        let outcome = fixture.run(|_, _| panic!("the cache file already exists"));

        assert_eq!(
            outcome,
            Ok(Outcome::Migrated {
                files: 1,
                cache: false,
                credentials: 1
            })
        );
        assert!(!fixture.vault.contains("sub-1").unwrap());
        assert!(fixture.vault.contains("sub-2").unwrap());
    }

    #[test]
    fn a_crash_after_the_cache_was_placed_does_not_import_it_again() {
        let fixture = Fixture::new();
        fixture.legacy_data();
        fs::create_dir_all(&fixture.current).unwrap();
        fs::write(fixture.current.join(STATE_FILE), "pending").unwrap();
        fs::write(fixture.current.join(CACHE_FILE_NAME), b"already-imported").unwrap();

        let outcome = fixture.run(|_, _| panic!("the cache file already exists"));

        assert_eq!(
            outcome,
            Ok(Outcome::Migrated {
                files: 1,
                cache: false,
                credentials: 2
            })
        );
        assert_eq!(
            fs::read(fixture.current.join(CACHE_FILE_NAME)).unwrap(),
            b"already-imported"
        );
    }
}
