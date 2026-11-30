//! In-memory stand-in for the Credential Manager, used when developing off Windows.

use super::VaultError;
use std::{collections::HashMap, sync::Mutex};

static ENTRIES: Mutex<Option<HashMap<String, Vec<u8>>>> = Mutex::new(None);

pub fn write(target: &str, _user: &str, blob: &[u8]) -> Result<(), VaultError> {
    ENTRIES
        .lock()
        .map_err(|_| VaultError)?
        .get_or_insert_with(HashMap::new)
        .insert(target.to_owned(), blob.to_vec());

    Ok(())
}

pub fn read(target: &str) -> Result<Option<Vec<u8>>, VaultError> {
    Ok(ENTRIES
        .lock()
        .map_err(|_| VaultError)?
        .as_ref()
        .and_then(|entries| entries.get(target).cloned()))
}

pub fn delete(target: &str) -> Result<(), VaultError> {
    if let Some(entries) = ENTRIES.lock().map_err(|_| VaultError)?.as_mut() {
        entries.remove(target);
    }

    Ok(())
}

/// Full target names that start with `prefix`.
pub fn list(prefix: &str) -> Result<Vec<String>, VaultError> {
    Ok(ENTRIES
        .lock()
        .map_err(|_| VaultError)?
        .as_ref()
        .map(|entries| {
            entries
                .keys()
                .filter(|target| target.starts_with(prefix))
                .cloned()
                .collect()
        })
        .unwrap_or_default())
}
