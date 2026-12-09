//! The few settings the tray reads from `preferences.json`. The UI owns the file and writes the
//! whole document; the tray only reads these fields and ignores the rest.

use serde::Deserialize;
use std::path::Path;

/// The app's theme choice, as the UI writes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct TrayPreferences {
    /// Toasts for event reminders.
    pub reminders: bool,
    /// Toasts for new Inbox mail.
    pub mail_toasts: bool,
    /// Whether the Windows Run entry should exist.
    pub start_with_windows: bool,
    /// Theme of the right-click menu.
    pub theme: ThemePreference,
}

impl Default for TrayPreferences {
    /// Matches the UI's defaults, which apply when the file is missing or unreadable.
    fn default() -> Self {
        Self {
            reminders: true,
            mail_toasts: true,
            start_with_windows: false,
            theme: ThemePreference::System,
        }
    }
}

impl TrayPreferences {
    /// The current file, or `None` when it exists but cannot be read or parsed right now (the UI is
    /// replacing it, or it is damaged): the caller keeps the values it had. A missing file is the
    /// defaults.
    pub fn load() -> Option<Self> {
        match brief_platform::paths::data_directory() {
            Some(directory) => Self::read(&directory.join("preferences.json")),
            None => Some(Self::default()),
        }
    }

    fn read(path: &Path) -> Option<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).ok(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Self::default()),
            Err(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_reads_its_fields_and_ignores_the_rest() {
        let directory =
            std::env::temp_dir().join(format!("brief-tray-prefs-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("preferences.json");

        assert_eq!(
            TrayPreferences::read(&path),
            Some(TrayPreferences::default())
        );

        std::fs::write(
            &path,
            r#"{"reminders":false,"start_with_windows":true,"theme":"Dark","working_hours":{}}"#,
        )
        .unwrap();
        assert_eq!(
            TrayPreferences::read(&path),
            Some(TrayPreferences {
                reminders: false,
                mail_toasts: true,
                start_with_windows: true,
                theme: ThemePreference::Dark,
            })
        );

        // A damaged file is not read as "everything default": the caller keeps what it had.
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(TrayPreferences::read(&path), None);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
