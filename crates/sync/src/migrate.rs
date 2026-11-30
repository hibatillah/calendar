//! The one-time move from the data folder and credential names of the app's former name
//! (`%LOCALAPPDATA%\Calendar`, Credential Manager service `calendar.google.local`) to Brief's.
//! The rules live in `brief_platform::migrate`; this wires in the SQLite cache import, because the
//! cache is a SQLite file and this crate owns that.

use crate::{Store, data_directory, store::import_legacy_cache};
use brief_platform::{
    migrate::{self, MigrateError, Outcome, Plan},
    paths::legacy_data_directory,
    vault::{GOOGLE_SERVICE, LEGACY_GOOGLE_SERVICE, Vault},
};
use std::path::Path;

/// Moves the old app's cache, preferences and refresh tokens into Brief's folder and Credential
/// Manager names, once. Call it at the start of every process before the cache is opened: it is
/// idempotent, takes a named mutex so the tray and the window cannot run it twice at once, and
/// costs one directory check when there is nothing to do. The old folder and old credentials are
/// left in place. A failure is retried at the next start; the app works without it.
///
/// Refresh tokens move as they are. Google ties a refresh token to the OAuth client that issued
/// it, so they work only if the client id and secret saved in Settings are the same client the
/// old build used; otherwise the account shows "Reconnect Google" and its cached data stays.
pub fn migrate_legacy_data() -> Result<Outcome, MigrateError> {
    let (Some(legacy), Some(current)) = (legacy_data_directory(), data_directory()) else {
        return Ok(Outcome::NothingToMigrate);
    };

    migrate_between(
        &legacy,
        &current,
        &Vault::new(LEGACY_GOOGLE_SERVICE),
        &Vault::new(GOOGLE_SERVICE),
        migrate::LOCK_NAME,
    )
}

fn migrate_between(
    legacy_directory: &Path,
    directory: &Path,
    legacy_vault: &Vault,
    vault: &Vault,
    lock_name: &str,
) -> Result<Outcome, MigrateError> {
    migrate::migrate(
        &Plan {
            legacy_directory,
            directory,
            legacy_vault,
            vault,
            lock_name,
        },
        import_legacy_cache,
        // Opening the imported cache also encrypts it in a build that supports that, and tells
        // which accounts it holds: only their credentials are copied.
        |directory| {
            let accounts = Store::open(directory)
                .and_then(|store| store.accounts())
                .map_err(|error| std::io::Error::other(error.to_string()))?;

            Ok(accounts
                .into_iter()
                .map(|account| account.account_id)
                .collect())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use brief_platform::{paths::CACHE_FILE_NAME, vault::Secret};
    use rusqlite::Connection;
    use std::fs;

    #[test]
    fn the_old_cache_accounts_and_tokens_arrive_and_the_old_data_stays() {
        let root =
            std::env::temp_dir().join(format!("brief-sync-migrate-{}", uuid::Uuid::new_v4()));
        let (legacy, current) = (root.join("Calendar"), root.join("Brief"));
        fs::create_dir_all(&legacy).unwrap();
        // The legacy cache is a plain SQLite file in WAL mode, as the old build wrote it.
        {
            let connection = Connection::open(legacy.join(CACHE_FILE_NAME)).unwrap();
            connection
                .execute_batch(
                    "PRAGMA journal_mode = WAL;
                     CREATE TABLE accounts (account_id TEXT PRIMARY KEY, email TEXT NOT NULL,
                         name TEXT NOT NULL, picture TEXT NOT NULL) WITHOUT ROWID;
                     INSERT INTO accounts VALUES ('legacy-sub', 'old@example.com', 'Old', '');",
                )
                .unwrap();
        }
        let service =
            |name: &str| format!("brief.test.sync-migrate.{name}.{}", uuid::Uuid::new_v4());
        let (legacy_vault, vault) = (Vault::new(&service("old")), Vault::new(&service("new")));
        for key in ["legacy-sub", "orphan"] {
            legacy_vault
                .save(
                    key,
                    &Secret {
                        refresh_token: format!("{key}-token"),
                        scope: "scope".into(),
                    },
                )
                .unwrap();
        }
        let lock = format!(
            r"Local\BriefSyncMigrationTest{}",
            uuid::Uuid::new_v4().simple()
        );

        let outcome = migrate_between(&legacy, &current, &legacy_vault, &vault, &lock);

        assert_eq!(
            outcome,
            Ok(Outcome::Migrated {
                files: 0,
                cache: true,
                credentials: 1
            })
        );
        let store = Store::open(&current).unwrap();
        assert_eq!(store.accounts().unwrap()[0].email, "old@example.com");
        assert_eq!(
            vault.load("legacy-sub").unwrap().unwrap().refresh_token,
            "legacy-sub-token"
        );
        assert!(
            !vault.contains("orphan").unwrap(),
            "only credentials of cached accounts are copied"
        );
        // The old folder and the old credential are still there.
        assert!(legacy.join(CACHE_FILE_NAME).is_file());
        assert_eq!(
            legacy_vault
                .load("legacy-sub")
                .unwrap()
                .unwrap()
                .refresh_token,
            "legacy-sub-token"
        );
        assert_eq!(
            migrate_between(&legacy, &current, &legacy_vault, &vault, &lock),
            Ok(Outcome::AlreadyDone)
        );

        drop(store);
        for key in ["legacy-sub", "orphan"] {
            legacy_vault.delete(key).unwrap();
        }
        vault.delete("legacy-sub").unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
