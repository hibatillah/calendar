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
}
