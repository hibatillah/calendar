//! Secrets in the Windows Credential Manager: one generic credential per entry.
//!
//! Targets are `<service>/<key>`: refresh tokens use [`GOOGLE_SERVICE`] with the Google account id
//! as the key, the pasted OAuth client secret uses [`CLIENT_SERVICE`]. Blobs stay under the
//! 2560-byte limit because profile data lives in the cache, not here. Access tokens are never
//! stored. Types that hold secrets have no `Debug`, so a secret cannot reach a log by accident.
//!
//! Off Windows the backend is an in-memory map for development and tests.

use serde::{Deserialize, Serialize};
use std::fmt;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;

#[cfg(not(windows))]
mod portable;
#[cfg(not(windows))]
use portable as backend;

pub const GOOGLE_SERVICE: &str = "brief/google";
pub const CLIENT_SERVICE: &str = "brief/google-client";
/// Where the app was called Calendar, refresh tokens lived under this service name. Only the
/// one-time data migration reads it.
pub const LEGACY_GOOGLE_SERVICE: &str = "calendar.google.local";
/// Key of the single pasted OAuth client secret inside [`CLIENT_SERVICE`].
pub const CLIENT_SECRET_KEY: &str = "client-secret";

/// The credential store failed or held something unreadable. Never carries secret values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VaultError;

impl fmt::Display for VaultError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("The credential store is unavailable.")
    }
}

impl std::error::Error for VaultError {}

#[derive(Serialize, Deserialize)]
pub struct Secret {
    pub refresh_token: String,
    /// Space-separated scopes Google actually granted.
    pub scope: String,
}

pub struct Vault {
    service: String,
}

impl Vault {
    /// Production code passes a `*_SERVICE` constant; tests pass their own name so real entries are
    /// never touched.
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_owned(),
        }
    }

    fn target(&self, key: &str) -> String {
        format!("{}/{key}", self.service)
    }

    pub fn save(&self, account_id: &str, secret: &Secret) -> Result<(), VaultError> {
        let blob = serde_json::to_vec(secret).map_err(|_| VaultError)?;

        backend::write(&self.target(account_id), account_id, &blob)
    }

    /// `Ok(None)` when no entry exists; an unreadable or corrupt entry is an error.
    pub fn load(&self, account_id: &str) -> Result<Option<Secret>, VaultError> {
        match backend::read(&self.target(account_id))? {
            Some(blob) => serde_json::from_slice(&blob)
                .map(Some)
                .map_err(|_| VaultError),
            None => Ok(None),
        }
    }

    /// Stores a plain text value, such as the OAuth client secret.
    pub fn save_text(&self, key: &str, value: &str) -> Result<(), VaultError> {
        backend::write(&self.target(key), key, value.as_bytes())
    }

    pub fn load_text(&self, key: &str) -> Result<Option<String>, VaultError> {
        match backend::read(&self.target(key))? {
            Some(blob) => String::from_utf8(blob).map(Some).map_err(|_| VaultError),
            None => Ok(None),
        }
    }

    /// The keys stored under this vault's service, for example the account ids with a token.
    pub fn keys(&self) -> Result<Vec<String>, VaultError> {
        let prefix = format!("{}/", self.service);

        Ok(backend::list(&prefix)?
            .into_iter()
            .filter_map(|target| target.strip_prefix(&prefix).map(str::to_owned))
            .collect())
    }

    /// Copies one entry of `source` byte for byte, overwriting nothing: `false` when this vault
    /// already has `key` or `source` does not. `source` is not changed.
    pub fn copy_one_from(&self, source: &Vault, key: &str) -> Result<bool, VaultError> {
        if backend::read(&self.target(key))?.is_some() {
            return Ok(false);
        }
        let Some(blob) = backend::read(&source.target(key))? else {
            return Ok(false);
        };
        backend::write(&self.target(key), key, &blob)?;

        Ok(true)
    }

    /// Whether an entry exists, without decoding it.
    pub fn contains(&self, key: &str) -> Result<bool, VaultError> {
        Ok(backend::read(&self.target(key))?.is_some())
    }

    /// A missing entry counts as deleted.
    pub fn delete(&self, key: &str) -> Result<(), VaultError> {
        backend::delete(&self.target(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_per_account_and_deletes_under_a_test_owned_service() {
        let vault = Vault::new(&format!("brief.test.{}", uuid::Uuid::new_v4()));
        let secret = |token: &str| Secret {
            refresh_token: token.into(),
            scope: "scope".into(),
        };

        assert!(vault.load("one").unwrap().is_none());
        vault.save("one", &secret("token-one")).unwrap();
        vault.save("two", &secret("token-two")).unwrap();
        vault.save("one", &secret("token-one-again")).unwrap();

        assert_eq!(
            vault.load("one").unwrap().unwrap().refresh_token,
            "token-one-again"
        );
        assert_eq!(
            vault.load("two").unwrap().unwrap().refresh_token,
            "token-two"
        );
        vault.delete("one").unwrap();
        vault.delete("one").unwrap();
        vault.delete("two").unwrap();
        assert!(vault.load("one").unwrap().is_none());
        assert!(vault.load("two").unwrap().is_none());
    }

    #[test]
    fn writes_from_several_threads_are_all_readable_afterwards() {
        const THREADS: usize = 16;
        const ROUNDS: usize = 3;
        let vault = std::sync::Arc::new(Vault::new(&format!(
            "brief.test.threads.{}",
            uuid::Uuid::new_v4()
        )));
        let workers: Vec<_> = (0..THREADS)
            .map(|worker| {
                let vault = vault.clone();
                std::thread::spawn(move || {
                    let key = format!("account-{worker}");
                    let mut unreadable = 0;
                    for _ in 0..ROUNDS {
                        let secret = Secret {
                            refresh_token: format!("token-{worker}"),
                            scope: "scope".into(),
                        };
                        vault.save(&key, &secret).unwrap();
                        if !vault.contains(&key).unwrap() {
                            unreadable += 1;
                        }
                        vault.delete(&key).unwrap();
                    }

                    unreadable
                })
            })
            .collect();
        let results: Vec<_> = workers.into_iter().map(|worker| worker.join()).collect();
        // A worker that panicked part-way leaves its entry behind; the store is shared and small.
        for key in vault.keys().unwrap_or_default() {
            let _ = vault.delete(&key);
        }
        let unreadable: usize = results.into_iter().map(|result| result.unwrap()).sum();

        assert_eq!(unreadable, 0, "a saved entry must read back at once");
    }

    #[test]
    fn text_values_are_stored_apart_from_account_secrets() {
        let vault = Vault::new(&format!("brief.test.{}", uuid::Uuid::new_v4()));

        assert!(vault.load_text(CLIENT_SECRET_KEY).unwrap().is_none());
        vault.save_text(CLIENT_SECRET_KEY, "pasted").unwrap();
        assert_eq!(
            vault.load_text(CLIENT_SECRET_KEY).unwrap().as_deref(),
            Some("pasted")
        );
        vault.delete(CLIENT_SECRET_KEY).unwrap();
        assert!(vault.load_text(CLIENT_SECRET_KEY).unwrap().is_none());
    }

    #[test]
    fn keys_are_listed_per_service_and_copying_keeps_existing_entries() {
        let service = |name: &str| format!("brief.test.{name}.{}", uuid::Uuid::new_v4());
        let (old, new) = (Vault::new(&service("old")), Vault::new(&service("new")));
        let secret = |token: &str| Secret {
            refresh_token: token.into(),
            scope: "scope".into(),
        };
        old.save("one", &secret("old-one")).unwrap();
        old.save("two", &secret("old-two")).unwrap();
        new.save("two", &secret("new-two")).unwrap();

        let mut keys = old.keys().unwrap();
        keys.sort();
        assert_eq!(keys, ["one", "two"]);
        assert!(Vault::new(&service("empty")).keys().unwrap().is_empty());

        assert!(new.copy_one_from(&old, "one").unwrap());
        assert!(!new.copy_one_from(&old, "one").unwrap());
        assert!(!new.copy_one_from(&old, "two").unwrap());
        assert!(!new.copy_one_from(&old, "missing").unwrap());
        assert!(new.contains("one").unwrap() && !new.contains("missing").unwrap());
        assert_eq!(new.load("one").unwrap().unwrap().refresh_token, "old-one");
        assert_eq!(
            new.load("two").unwrap().unwrap().refresh_token,
            "new-two",
            "an entry the new vault already has is not overwritten"
        );
        assert_eq!(old.load("two").unwrap().unwrap().refresh_token, "old-two");
        for key in ["one", "two"] {
            old.delete(key).unwrap();
            new.delete(key).unwrap();
        }
    }
}
