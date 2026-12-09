//! SQLite cache: accounts, calendars with their sync state, events and the write journal.
//!
//! Everything is namespaced by `account_id`, so a calendar shared between two accounts is two
//! separate cached calendars. Refresh tokens are never stored here (see `vault`). Two processes
//! (tray and window) may open the same file: WAL plus `busy_timeout`, and every write transaction
//! is short.

use crate::Error;
use brief_calendar::CalendarEvent;
use brief_google::{Account, Calendar, CalendarEntry, EventChange, GoogleEvent};
use brief_model::{EventDetails, EventReminders, ReminderOverride, popup_lead_minutes};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use std::{collections::HashMap, path::Path, time::Duration};

mod cipher;
mod event_edits;
mod journal;
mod mail;
mod suggestions;
mod sync_time;
mod upcoming;
mod zone;

pub use cipher::{ENCRYPTED_BUILD, Encryption, import_legacy_cache};
pub use event_edits::{SeriesRecord, SeriesUpdate};
pub use journal::{Operation, OperationKind, OperationState};
pub use mail::{CachedMail, MailCursor, SendRecord, SendState};
pub use suggestions::{AttendeeSuggestion, LocationSuggestion};
pub use upcoming::{UpcomingCache, UpcomingState};

const SCHEMA: &str = "
PRAGMA user_version = 1;
CREATE TABLE IF NOT EXISTS accounts (
    account_id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    name TEXT NOT NULL,
    picture TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS calendars (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    calendar_id TEXT NOT NULL,
    summary TEXT NOT NULL,
    is_primary INTEGER NOT NULL,
    access_role TEXT NOT NULL,
    background_color TEXT NOT NULL,
    time_zone TEXT NOT NULL,
    sync_token TEXT,
    window_start INTEGER,
    window_end INTEGER,
    default_reminders TEXT,
    PRIMARY KEY (account_id, calendar_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS events (
    account_id TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    title TEXT NOT NULL,
    start_at INTEGER NOT NULL,
    end_at INTEGER NOT NULL,
    timezone TEXT NOT NULL,
    all_day INTEGER NOT NULL,
    description TEXT NOT NULL,
    location TEXT NOT NULL,
    color INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    read_only INTEGER NOT NULL,
    etag TEXT NOT NULL,
    recurring_event_id TEXT,
    operation_id TEXT,
    color_id TEXT,
    reminders TEXT,
    details TEXT,
    PRIMARY KEY (account_id, calendar_id, event_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES calendars(account_id, calendar_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS upcoming_state (
    account_id TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    window_start INTEGER NOT NULL,
    window_end INTEGER NOT NULL,
    complete_through INTEGER NOT NULL,
    truncated INTEGER NOT NULL,
    dirty INTEGER NOT NULL DEFAULT 0,
    zone TEXT NOT NULL,
    PRIMARY KEY (account_id, calendar_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES calendars(account_id, calendar_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS upcoming_events (
    account_id TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    title TEXT NOT NULL,
    start_at INTEGER NOT NULL,
    end_at INTEGER NOT NULL,
    timezone TEXT NOT NULL,
    all_day INTEGER NOT NULL,
    description TEXT NOT NULL,
    location TEXT NOT NULL,
    color INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    read_only INTEGER NOT NULL,
    etag TEXT NOT NULL,
    recurring_event_id TEXT,
    operation_id TEXT,
    color_id TEXT,
    reminders TEXT,
    details TEXT,
    PRIMARY KEY (account_id, calendar_id, event_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES upcoming_state(account_id, calendar_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS operations (
    operation_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    calendar_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS series (
    account_id TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    series_id TEXT NOT NULL,
    recurrence TEXT NOT NULL,
    start_date TEXT NOT NULL,
    timezone TEXT NOT NULL,
    etag TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (account_id, calendar_id, series_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES calendars(account_id, calendar_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS operation_moves (
    operation_id TEXT PRIMARY KEY REFERENCES operations(operation_id) ON DELETE CASCADE,
    destination_calendar_id TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS mail_state (
    account_id TEXT PRIMARY KEY REFERENCES accounts(account_id) ON DELETE CASCADE,
    history_id TEXT,
    synced_at INTEGER
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS mail_labels (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    label_id TEXT NOT NULL,
    name TEXT NOT NULL,
    is_system INTEGER NOT NULL,
    PRIMARY KEY (account_id, label_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS mail_messages (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    message_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    from_name TEXT NOT NULL,
    from_address TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    received_at INTEGER NOT NULL,
    unread INTEGER NOT NULL,
    starred INTEGER NOT NULL,
    has_attachments INTEGER NOT NULL,
    folder TEXT NOT NULL,
    labels TEXT NOT NULL,
    to_line TEXT NOT NULL,
    cc_line TEXT NOT NULL,
    rfc_message_id TEXT NOT NULL,
    references_header TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS mail_messages_received ON mail_messages (received_at);
CREATE TABLE IF NOT EXISTS mail_bodies (
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    blocks TEXT NOT NULL,
    attachments TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id),
    FOREIGN KEY (account_id, message_id) REFERENCES mail_messages(account_id, message_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS mail_sends (
    operation_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    rfc_message_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    state TEXT NOT NULL,
    message_id TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    issued INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
";

const EVENT_COLUMNS: &str = "account_id, calendar_id, event_id, title, start_at, end_at, timezone, all_day, description, location, color, revision, read_only, etag, recurring_event_id, operation_id, color_id, reminders, details";

/// A cached range, start and end.
type Window = (DateTime<Utc>, DateTime<Utc>);

/// What the next incremental sync needs, plus the range the cached events cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncState {
    pub sync_token: String,
    pub window_start: DateTime<Utc>,
    pub window_end: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CachedEvent {
    pub account_id: String,
    pub google: GoogleEvent,
}

pub struct Store {
    connection: Connection,
    encryption: Encryption,
}

fn seconds(row: &Row, index: usize) -> rusqlite::Result<DateTime<Utc>> {
    let value: i64 = row.get(index)?;

    DateTime::from_timestamp(value, 0).ok_or(rusqlite::Error::IntegralValueOutOfRange(index, value))
}

fn seconds_from(value: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(value, 0).unwrap_or_default()
}

impl Store {
    /// Opens `calendar.db` in `directory`, creating the directory and schema when missing. A build
    /// with the `sqlcipher` feature encrypts the file (and upgrades a plaintext one); any build
    /// rebuilds a file it cannot read, because the cache can be fetched again.
    pub fn open(directory: &Path) -> Result<Self, Error> {
        let (connection, encryption) = cipher::open(directory)?;

        Self::configure(connection, encryption)
    }

    /// Breaks the send journal, to test what happens when the store fails after a request was made.
    #[cfg(test)]
    pub(crate) fn break_send_journal(&self) {
        self.connection
            .execute_batch("DROP TABLE mail_sends")
            .unwrap();
    }

    /// Makes every update of the write journal fail, to test a write that Google accepted and the
    /// store then could not record. [`Store::mend_write_journal`] undoes it.
    #[cfg(test)]
    pub(crate) fn break_write_journal(&self) {
        self.connection
            .execute_batch(
                "CREATE TRIGGER block_journal_updates BEFORE UPDATE ON operations
                 BEGIN SELECT RAISE(ABORT, 'disk is full'); END",
            )
            .unwrap();
    }

    #[cfg(test)]
    pub(crate) fn mend_write_journal(&self) {
        self.connection
            .execute_batch("DROP TRIGGER block_journal_updates")
            .unwrap();
    }

    /// How the file on disk is stored; show it on the Privacy page.
    pub fn encryption(&self) -> Encryption {
        self.encryption
    }

    /// For tests, here and in dependants (`test-support`); never touches the disk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_memory() -> Self {
        Self::configure(Connection::open_in_memory().unwrap(), Encryption::Plaintext).unwrap()
    }

    fn configure(connection: Connection, encryption: Encryption) -> Result<Self, Error> {
        // Wait for the other process instead of failing; set before the first write.
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        // About 0.5 MiB of page cache instead of the 2 MiB default.
        connection.pragma_update(None, "cache_size", -512)?;
        connection.execute_batch(SCHEMA)?;
        add_missing_columns(&connection)?;

        Ok(Self {
            connection,
            encryption,
        })
    }

    pub fn upsert_account(&self, account: &Account) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO accounts (account_id, email, name, picture) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET email = ?2, name = ?3, picture = ?4",
            params![
                account.account_id,
                account.email,
                account.name,
                account.picture
            ],
        )?;

        Ok(())
    }

    pub fn accounts(&self) -> Result<Vec<Account>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT account_id, email, name, picture FROM accounts ORDER BY email")?;
        let accounts = statement
            .query_map([], |row| {
                Ok(Account {
                    account_id: row.get(0)?,
                    email: row.get(1)?,
                    name: row.get(2)?,
                    picture: row.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        Ok(accounts)
    }

    /// Disconnect: removes the account with its calendars, events and journal.
    pub fn remove_account(&self, account_id: &str) -> Result<(), Error> {
        self.connection
            .execute("DELETE FROM accounts WHERE account_id = ?1", [account_id])?;

        Ok(())
    }

    /// Stores the account's current calendar list. Calendars missing from it are removed with
    /// their events; sync state of the others is kept.
    pub fn replace_calendars(
        &mut self,
        account_id: &str,
        calendars: &[Calendar],
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        let cached_ids: Vec<String> = transaction
            .prepare("SELECT calendar_id FROM calendars WHERE account_id = ?1")?
            .query_map([account_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for removed in cached_ids
            .iter()
            .filter(|cached| !calendars.iter().any(|calendar| &calendar.id == *cached))
        {
            transaction.execute(
                "DELETE FROM calendars WHERE account_id = ?1 AND calendar_id = ?2",
                [account_id, removed],
            )?;
        }
        for calendar in calendars {
            transaction.execute(
                "INSERT INTO calendars (account_id, calendar_id, summary, is_primary, access_role, background_color, time_zone)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(account_id, calendar_id) DO UPDATE SET
                   summary = ?3, is_primary = ?4, access_role = ?5, background_color = ?6, time_zone = ?7",
                params![
                    account_id,
                    calendar.id,
                    calendar.summary,
                    calendar.primary,
                    calendar.access_role,
                    calendar.background_color,
                    calendar.time_zone
                ],
            )?;
        }
        transaction.commit()?;

        Ok(())
    }

    pub fn calendars(&self, account_id: &str) -> Result<Vec<Calendar>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT calendar_id, summary, is_primary, access_role, background_color, time_zone
             FROM calendars WHERE account_id = ?1 ORDER BY is_primary DESC, summary, calendar_id",
        )?;
        let calendars = statement
            .query_map([account_id], |row| {
                Ok(Calendar {
                    id: row.get(0)?,
                    summary: row.get(1)?,
                    primary: row.get(2)?,
                    access_role: row.get(3)?,
                    background_color: row.get(4)?,
                    time_zone: row.get(5)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        Ok(calendars)
    }

    /// Stores the default reminders of the calendars in `entries` (a calendar missing from the
    /// cache is skipped). Call it with the list that was just fetched.
    pub fn set_default_reminders(
        &mut self,
        account_id: &str,
        entries: &[CalendarEntry],
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        for entry in entries {
            transaction.execute(
                "UPDATE calendars SET default_reminders = ?3 WHERE account_id = ?1 AND calendar_id = ?2",
                params![
                    account_id,
                    entry.calendar.id,
                    // `NULL` (unknown) when Google did not send the field, never an empty list.
                    entry
                        .default_reminders
                        .as_ref()
                        .and_then(|reminders| serde_json::to_string(reminders).ok())
                ],
            )?;
        }
        transaction.commit()?;

        Ok(())
    }

    /// The default reminders of every calendar whose defaults were read.
    pub fn default_reminders(&self) -> Result<CalendarDefaultReminders, Error> {
        let mut statement = self.connection.prepare(
            "SELECT account_id, calendar_id, default_reminders FROM calendars
             WHERE default_reminders IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut by_calendar = HashMap::new();
        for row in rows {
            let (account_id, calendar_id, text) = row?;
            if let Ok(reminders) = serde_json::from_str(&text) {
                by_calendar.insert((account_id, calendar_id), reminders);
            }
        }

        Ok(CalendarDefaultReminders { by_calendar })
    }

    /// Records the colour Google confirmed for a calendar (a `#rrggbb` string, like the list
    /// entry's `backgroundColor`) on the calendar and on its cached events, so the cache matches
    /// Google before the next sync reads it again. Other calendars and accounts are untouched.
    pub fn set_calendar_color(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        background_color: &str,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "UPDATE calendars SET background_color = ?3 WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id, background_color],
        )?;
        if let Some(color) = brief_model::parse_hex_color(background_color) {
            transaction.execute(
                "UPDATE events SET color = ?3 WHERE account_id = ?1 AND calendar_id = ?2",
                params![account_id, calendar_id, color],
            )?;
        }
        transaction.commit()?;

        Ok(())
    }

    /// `None` until the first full sync of the calendar succeeded, and after `clear_sync_token`.
    pub fn sync_state(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<SyncState>, Error> {
        let state = self
            .connection
            .query_row(
                "SELECT sync_token, window_start, window_end FROM calendars
                 WHERE account_id = ?1 AND calendar_id = ?2 AND sync_token IS NOT NULL",
                [account_id, calendar_id],
                |row| {
                    Ok(SyncState {
                        sync_token: row.get(0)?,
                        window_start: seconds(row, 1)?,
                        window_end: seconds(row, 2)?,
                    })
                },
            )
            .optional()?;

        Ok(state)
    }

    /// The range the cached events of a calendar cover, whether or not it still has a sync token.
    /// A dropped token (410, zone change, reminders migration) only forces the next full sync; the
    /// events stay cached and visible, so their range must stay readable. `None` until the first
    /// full sync of the calendar succeeded.
    pub fn cached_window(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<Window>, Error> {
        let window = self
            .connection
            .query_row(
                "SELECT window_start, window_end FROM calendars
                 WHERE account_id = ?1 AND calendar_id = ?2
                   AND window_start IS NOT NULL AND window_end IS NOT NULL",
                [account_id, calendar_id],
                |row| Ok((seconds(row, 0)?, seconds(row, 1)?)),
            )
            .optional()?;

        Ok(window)
    }

    /// After a 410: the token is dead but the cached events stay visible until the resync replaces them.
    pub fn clear_sync_token(&self, account_id: &str, calendar_id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE calendars SET sync_token = NULL WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id],
        )?;

        Ok(())
    }

    /// Replaces all cached events of the calendar and records the new state in one transaction,
    /// so a failure leaves the previous events and token untouched.
    pub fn store_full_sync(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        changes: &[EventChange],
        state: &SyncState,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM events WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id],
        )?;
        apply(&transaction, account_id, calendar_id, changes)?;
        transaction.execute(
            "UPDATE calendars SET sync_token = ?3, window_start = ?4, window_end = ?5
             WHERE account_id = ?1 AND calendar_id = ?2",
            params![
                account_id,
                calendar_id,
                state.sync_token,
                state.window_start.timestamp(),
                state.window_end.timestamp()
            ],
        )?;
        transaction.commit()?;

        Ok(())
    }

    /// Applies changes in order and advances the token in one transaction.
    pub fn store_incremental_sync(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        changes: &[EventChange],
        sync_token: &str,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        apply(&transaction, account_id, calendar_id, changes)?;
        transaction.execute(
            "UPDATE calendars SET sync_token = ?3 WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id, sync_token],
        )?;
        transaction.commit()?;

        Ok(())
    }

    /// Drops events that ended before `cutoff`; incremental sync cannot be bounded, so this keeps
    /// the cache inside its window.
    pub fn prune_ended_before(&self, cutoff: DateTime<Utc>) -> Result<(), Error> {
        self.connection
            .execute("DELETE FROM events WHERE end_at < ?1", [cutoff.timestamp()])?;
        self.prune_series()?;

        Ok(())
    }

    /// Events overlapping `[from, to)` across all accounts, ordered by start.
    pub fn events_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<CachedEvent>, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {EVENT_COLUMNS} FROM events WHERE end_at > ?1 AND start_at < ?2
             ORDER BY start_at, account_id, event_id"
        ))?;
        let events = statement
            .query_map([from.timestamp(), to.timestamp()], read_event)?
            .collect::<Result<_, _>>()?;

        Ok(events)
    }

    /// One cached event, as Google last reported it.
    pub fn event(
        &self,
        account_id: &str,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<Option<CachedEvent>, Error> {
        let event = self
            .connection
            .query_row(
                &format!(
                    "SELECT {EVENT_COLUMNS} FROM events
                     WHERE account_id = ?1 AND calendar_id = ?2 AND event_id = ?3"
                ),
                [account_id, calendar_id, event_id],
                read_event,
            )
            .optional()?;

        Ok(event)
    }

    /// True when a cached instance belongs to the recurring series `series_id` (a provider id).
    /// Expanded reads never contain the series itself, so this is how a series id is recognised.
    pub fn has_instances_of(
        &self,
        account_id: &str,
        calendar_id: &str,
        series_id: &str,
    ) -> Result<bool, Error> {
        let found = self
            .connection
            .query_row(
                "SELECT 1 FROM events
                 WHERE account_id = ?1 AND calendar_id = ?2 AND recurring_event_id = ?3 LIMIT 1",
                [account_id, calendar_id, series_id],
                |_| Ok(()),
            )
            .optional()?;

        Ok(found.is_some())
    }
}

/// Columns added after the first release. `CREATE TABLE IF NOT EXISTS` leaves an existing table
/// alone, so a cache made by an older build gets them here, once.
///
/// The tray and the window may open the same file at the same moment, so the checks, the `ALTER`s
/// and the token drop run in one `BEGIN IMMEDIATE` transaction: the second process waits for the
/// first (busy timeout) and then finds nothing left to do.
fn add_missing_columns(connection: &Connection) -> Result<(), Error> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    add_column_if_missing(&transaction, "events", "color_id", "TEXT")?;
    add_column_if_missing(&transaction, "calendars", "default_reminders", "TEXT")?;
    add_column_if_missing(&transaction, "series", "etag", "TEXT NOT NULL DEFAULT ''")?;
    if add_column_if_missing(&transaction, "events", "reminders", "TEXT")? {
        // Events cached before reminders were read have none recorded, and an incremental sync
        // only returns changed events. Dropping the tokens makes every calendar do one full sync,
        // which fills them in; the cached events stay visible meanwhile. Only the process that
        // added the column drops them, so a later start never drops a token a sync stored.
        transaction.execute_batch("UPDATE calendars SET sync_token = NULL")?;
    }
    if add_column_if_missing(&transaction, "events", "details", "TEXT")? {
        // Same for guests, availability, visibility and the video link: one full sync per calendar
        // reads them. The long-range copies of the calendar events list lack them too, so they
        // are fetched again when the list is next opened.
        transaction.execute_batch("UPDATE calendars SET sync_token = NULL")?;
        add_column_if_missing(&transaction, "upcoming_events", "details", "TEXT")?;
        transaction.execute_batch("DELETE FROM upcoming_state")?;
    }
    transaction.commit()?;

    Ok(())
}

/// Adds the column when the table lacks it. Returns whether this call added it: a column that is
/// already there, or that another connection added meanwhile ("duplicate column name"), is
/// migrated, not an error.
fn add_column_if_missing(
    connection: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<bool, Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |row| row.get(0),
    )?;
    if present {
        return Ok(false);
    }

    match connection.execute_batch(&format!(
        "ALTER TABLE {table} ADD COLUMN {column} {definition}"
    )) {
        Ok(()) => Ok(true),
        Err(rusqlite::Error::SqliteFailure(_, Some(message)))
            if message.contains("duplicate column name") =>
        {
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

/// `None` (SQL `NULL`) is "Google did not say"; a value this build cannot read is the same.
fn reminders_json(reminders: Option<&EventReminders>) -> Option<String> {
    reminders.and_then(|reminders| serde_json::to_string(reminders).ok())
}

fn parse_reminders(text: Option<String>) -> Option<EventReminders> {
    text.and_then(|text| serde_json::from_str(&text).ok())
}

/// `NULL` when the event has nothing but the defaults, so most rows store no text at all.
fn details_json(details: &EventDetails) -> Option<String> {
    if details.is_default() {
        return None;
    }

    serde_json::to_string(details).ok()
}

/// A value this build cannot read is the defaults; the next full sync writes it again.
fn parse_details(text: Option<String>) -> EventDetails {
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The default reminders of every cached calendar, by account and calendar. A calendar missing
/// here has not had its defaults read yet (a cache from an older build before its first sync).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalendarDefaultReminders {
    by_calendar: HashMap<(String, String), Vec<ReminderOverride>>,
}

impl CalendarDefaultReminders {
    /// `None` when the calendar's defaults are not known; `Some(&[])` when it has none.
    pub fn of_calendar(&self, account_id: &str, calendar_id: &str) -> Option<&[ReminderOverride]> {
        self.by_calendar
            .get(&(account_id.to_owned(), calendar_id.to_owned()))
            .map(Vec::as_slice)
    }

    /// Popup lead times in minutes for a cached event, longest first: its own reminders, else its
    /// calendar's defaults, else the legacy fallback while neither is known.
    pub fn lead_minutes(&self, cached: &CachedEvent) -> Vec<u32> {
        popup_lead_minutes(
            cached.google.reminders.as_ref(),
            self.of_calendar(&cached.account_id, &cached.google.event.calendar_id),
        )
    }
}

fn read_event(row: &Row) -> rusqlite::Result<CachedEvent> {
    Ok(CachedEvent {
        account_id: row.get(0)?,
        google: GoogleEvent {
            event: CalendarEvent {
                calendar_id: row.get(1)?,
                event_id: row.get(2)?,
                title: row.get(3)?,
                start: seconds(row, 4)?,
                end: seconds(row, 5)?,
                timezone: row.get(6)?,
                all_day: row.get(7)?,
                description: row.get(8)?,
                location: row.get(9)?,
                color: row.get(10)?,
                revision: row.get(11)?,
                read_only: row.get(12)?,
            },
            etag: row.get(13)?,
            recurring_event_id: row.get(14)?,
            operation_id: row.get(15)?,
            color_id: row.get(16)?,
            reminders: parse_reminders(row.get(17)?),
            details: parse_details(row.get(18)?),
        },
    })
}

/// Upserts and deletions in the order Google sent them. A deleted id also removes instances whose
/// `recurring_event_id` is that id, in case Google reports a whole series as one tombstone.
fn apply(
    transaction: &Transaction,
    account_id: &str,
    calendar_id: &str,
    changes: &[EventChange],
) -> rusqlite::Result<()> {
    let mut upsert = transaction.prepare(&format!(
        "INSERT OR REPLACE INTO events ({EVENT_COLUMNS})
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"
    ))?;
    let mut delete = transaction.prepare(
        "DELETE FROM events WHERE account_id = ?1 AND calendar_id = ?2
         AND (event_id = ?3 OR recurring_event_id = ?4)",
    )?;

    for change in changes {
        match change {
            EventChange::Upsert(google) => {
                let event = &google.event;
                upsert.execute(params![
                    account_id,
                    calendar_id,
                    event.event_id,
                    event.title,
                    event.start.timestamp(),
                    event.end.timestamp(),
                    event.timezone,
                    event.all_day,
                    event.description,
                    event.location,
                    event.color,
                    event.revision,
                    event.read_only,
                    google.etag,
                    google.recurring_event_id,
                    google.operation_id,
                    google.color_id,
                    reminders_json(google.reminders.as_ref()),
                    details_json(&google.details)
                ])?;
            }
            EventChange::Deleted { event_id } => {
                let provider_id = event_id
                    .rsplit_once(':')
                    .map_or(event_id.as_str(), |parts| parts.1);
                delete.execute(params![account_id, calendar_id, event_id, provider_id])?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests;
