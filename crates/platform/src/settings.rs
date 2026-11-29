//! `settings.json`: the few values both processes read before anything else. Secrets never go
//! here; the OAuth client secret lives in the credential vault.

use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The user's own Google "Desktop app" OAuth client id (`*.apps.googleusercontent.com`).
    pub google_client_id: String,
    /// Set once the first-run flow is finished or skipped.
    pub first_run_done: bool,
}

fn settings_path() -> Option<PathBuf> {
    crate::paths::data_directory().map(|directory| directory.join("settings.json"))
}

impl Settings {
    /// Missing or unreadable settings mean defaults; the file is rewritten on the next save.
    pub fn load() -> Self {
        settings_path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = settings_path() else {
            return Err(io::Error::other("no data directory"));
        };
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;

        fs::write(path, bytes)
    }
}

/// Whether `value` looks like a Desktop-app client id. Format only; Google decides the rest.
pub fn is_client_id(value: &str) -> bool {
    let value = value.trim();

    value.ends_with(".apps.googleusercontent.com")
        && value.len() > ".apps.googleusercontent.com".len()
        && !value.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ids_are_checked_by_shape_only() {
        assert!(is_client_id("123-abc.apps.googleusercontent.com"));
        assert!(is_client_id("  123-abc.apps.googleusercontent.com "));
        assert!(!is_client_id(".apps.googleusercontent.com"));
        assert!(!is_client_id("123-abc@gmail.com"));
        assert!(!is_client_id("12 3.apps.googleusercontent.com"));
    }
}
