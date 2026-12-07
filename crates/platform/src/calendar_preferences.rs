//! `calendar-preferences.json`: the calendar choices of `brief_model::CalendarPreferences`.
//!
//! A file of its own, not part of the UI's `preferences.json`, because the UI rewrites that whole
//! document and would drop fields it does not know. The window's service writes this file; the tray
//! only reads it (per-calendar reminders).

use brief_model::CalendarPreferences;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub const FILE_NAME: &str = "calendar-preferences.json";

fn path_in(directory: &Path) -> PathBuf {
    directory.join(FILE_NAME)
}

/// Why the file could not be turned into choices.
#[derive(Debug)]
pub enum ReadFailure {
    /// The file exists but could not be read (a scanner holds it, a permission error).
    Io(io::Error),
    /// The bytes are not a preferences document: empty, truncated or damaged.
    Damaged,
}

/// The saved choices. A missing file is the defaults.
pub fn read_from(directory: &Path) -> Result<CalendarPreferences, ReadFailure> {
    match fs::read(path_in(directory)) {
        Ok(bytes) => serde_json::from_slice::<CalendarPreferences>(&bytes)
            .map(CalendarPreferences::sanitized)
            .map_err(|_| ReadFailure::Damaged),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CalendarPreferences::default()),
        Err(error) => Err(ReadFailure::Io(error)),
    }
}

/// The saved choices. A missing file is the defaults; `None` means the file exists but cannot be
/// read or parsed right now (being replaced, or damaged), so a reader that already holds values
/// keeps them.
pub fn load_from(directory: &Path) -> Option<CalendarPreferences> {
    read_from(directory).ok()
}

/// What the window's service starts with, and whether it may write the file back.
#[derive(Debug, PartialEq)]
pub struct WriterStart {
    pub preferences: CalendarPreferences,
    /// False while the file exists but is neither readable nor safely moved aside: saving the
    /// defaults over it would destroy the user's choices, so the writer must not save.
    pub may_save: bool,
}

/// Reads the file for the process that writes it. An unreadable file is tried twice (a scanner or
/// the other process may hold it for a moment). A file that is still not readable for I/O reasons
/// stops saving. A file whose bytes are damaged (empty, truncated) is renamed to
/// `calendar-preferences.json.corrupt-<unix seconds>` so a copy survives, and the defaults start
/// fresh; if even that rename fails, saving stops as well.
pub fn start_writer(directory: &Path) -> WriterStart {
    let read = || read_from(directory);
    let failure = match read().or_else(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));

        read()
    }) {
        Ok(preferences) => {
            return WriterStart {
                preferences,
                may_save: true,
            };
        }
        Err(failure) => failure,
    };
    let may_save = match failure {
        ReadFailure::Io(_) => false,
        ReadFailure::Damaged => set_damaged_file_aside(directory).is_ok(),
    };
    tracing::warn!(action = "calendar_preferences_unreadable", may_save);

    WriterStart {
        preferences: CalendarPreferences::default(),
        may_save,
    }
}

fn set_damaged_file_aside(directory: &Path) -> io::Result<PathBuf> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let path = path_in(directory);
    let aside = path.with_extension(format!("json.corrupt-{seconds}"));
    fs::rename(&path, &aside)?;

    Ok(aside)
}

/// [`load_from`] the data directory. Without one, the defaults.
pub fn load() -> Option<CalendarPreferences> {
    match crate::paths::data_directory() {
        Some(directory) => load_from(&directory),
        None => Some(CalendarPreferences::default()),
    }
}

/// Written beside the file and renamed over it, so the tray never reads half a document.
pub fn save_to(directory: &Path, preferences: &CalendarPreferences) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let path = path_in(directory);
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(preferences).map_err(io::Error::other)?;
    let mut file = fs::File::create(&temporary)?;
    file.write_all(&bytes)?;
    // The bytes must be on disk before the rename, or a crash can leave an empty file in place.
    file.sync_all()?;
    drop(file);

    fs::rename(&temporary, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory() -> PathBuf {
        std::env::temp_dir().join(format!("brief-calendar-prefs-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn saved_choices_round_trip_and_leave_no_temporary_file() {
        let directory = temporary_directory();
        assert_eq!(load_from(&directory), Some(CalendarPreferences::default()));

        let mut preferences = CalendarPreferences::default();
        preferences
            .set_reminders_enabled("account", "work", false)
            .unwrap();
        preferences.set_default_calendar("account", "work").unwrap();
        save_to(&directory, &preferences).unwrap();

        assert_eq!(load_from(&directory), Some(preferences));
        assert!(!path_in(&directory).with_extension("json.tmp").exists());
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_not_read_as_the_defaults() {
        let directory = temporary_directory();
        fs::create_dir_all(&directory).unwrap();
        fs::write(path_in(&directory), "{not json").unwrap();

        // A reader keeps what it had instead of turning every reminder back on.
        assert_eq!(load_from(&directory), None);
        fs::remove_dir_all(&directory).unwrap();
    }

    fn set_aside_copies(directory: &Path) -> Vec<PathBuf> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("calendar-preferences.json.corrupt-"))
            })
            .collect()
    }

    #[test]
    fn a_zero_length_file_is_set_aside_and_not_silently_overwritten_by_defaults() {
        let directory = temporary_directory();
        fs::create_dir_all(&directory).unwrap();
        fs::write(path_in(&directory), "").unwrap();

        let start = start_writer(&directory);

        assert_eq!(start.preferences, CalendarPreferences::default());
        assert!(start.may_save);
        assert_eq!(
            set_aside_copies(&directory).len(),
            1,
            "a copy of the unreadable file is kept"
        );
        assert!(!path_in(&directory).exists());
        save_to(&directory, &start.preferences).unwrap();
        assert_eq!(load_from(&directory), Some(CalendarPreferences::default()));
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_damaged_file_is_kept_as_a_copy_with_its_bytes() {
        let directory = temporary_directory();
        fs::create_dir_all(&directory).unwrap();
        fs::write(path_in(&directory), "{not json").unwrap();

        let start = start_writer(&directory);

        assert!(start.may_save);
        let copies = set_aside_copies(&directory);
        assert_eq!(fs::read_to_string(&copies[0]).unwrap(), "{not json");
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_stops_saving_and_is_left_alone() {
        let directory = temporary_directory();
        // A directory in the file's place cannot be read as a file, as if another program held it.
        fs::create_dir_all(path_in(&directory)).unwrap();

        let start = start_writer(&directory);

        assert!(!start.may_save);
        assert!(path_in(&directory).is_dir());
        assert!(set_aside_copies(&directory).is_empty());
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_readable_file_starts_the_writer_with_its_choices() {
        let directory = temporary_directory();
        let mut preferences = CalendarPreferences::default();
        preferences.set_default_calendar("account", "work").unwrap();
        save_to(&directory, &preferences).unwrap();

        assert_eq!(
            start_writer(&directory),
            WriterStart {
                preferences,
                may_save: true
            }
        );
        fs::remove_dir_all(&directory).unwrap();
    }
}
