//! When a sync last succeeded, kept in the cache so the tray, the window and the next start all
//! show the same time.

use super::Store;
use crate::Error;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};

const KEY: &str = "last_successful_sync";

impl Store {
    /// The latest time at least one account finished a calendar sync without an error. `None`
    /// until one did.
    pub fn last_successful_sync(&self) -> Result<Option<DateTime<Utc>>, Error> {
        let seconds: Option<String> = self
            .connection
            .query_row("SELECT value FROM meta WHERE key = ?1", [KEY], |row| {
                row.get(0)
            })
            .optional()?;

        Ok(seconds
            .and_then(|seconds| seconds.parse::<i64>().ok())
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0)))
    }

    /// Records `at` unless a later time is already there (the other process may have synced).
    pub fn record_successful_sync(&self, at: DateTime<Utc>) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2
             WHERE CAST(value AS INTEGER) < CAST(?2 AS INTEGER)",
            params![KEY, at.timestamp().to_string()],
        )?;

        Ok(())
    }
}
