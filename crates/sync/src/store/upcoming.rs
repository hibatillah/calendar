//! The on-demand "upcoming events" read of one calendar (see `sync::upcoming`), kept apart from
//! `events`: those rows belong to the `syncToken` sync, which replaces or deletes them, while these
//! are a bounded long-range copy that a sync never touches and that never touches a pending edit.
//! A calendar's rows leave with the calendar and with the account.

use super::{EVENT_COLUMNS, Store, details_json, read_event, reminders_json, seconds};
use crate::Error;
use brief_google::GoogleEvent;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{OptionalExtension, params};

/// How many calendars keep an upcoming copy; the least recently fetched ones go first.
const KEPT_CALENDARS: i64 = 12;
/// A copy this old is dropped at the next fetch of any calendar.
const KEPT_FOR: Duration = Duration::days(30);

/// What one fetch recorded about a calendar's upcoming copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpcomingState {
    pub fetched_at: DateTime<Utc>,
    /// The read covered events ending after this (the local start of the day of the fetch) and
    /// starting before `window_end`.
    pub window_start: DateTime<Utc>,
    pub window_end: DateTime<Utc>,
    /// Nothing is missing before this instant. `window_end` for a complete read; for one cut at the
    /// event cap, the start of the last event kept.
    pub complete_through: DateTime<Utc>,
    pub truncated: bool,
    /// An edit to this calendar went through after the fetch: the copy is out of date.
    pub dirty: bool,
    /// The display zone the all-day rows were built in; a copy made in another zone is not reused.
    pub zone: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpcomingCache {
    pub state: UpcomingState,
    /// Ordered by start.
    pub events: Vec<GoogleEvent>,
}

impl Store {
    /// Replaces the calendar's upcoming copy in one transaction, so a failure leaves the previous
    /// copy as it was, and trims copies that are old or beyond the kept number of calendars.
    pub fn store_upcoming(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        events: &[GoogleEvent],
        state: &UpcomingState,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        // Deleting the state row removes its events with it.
        transaction.execute(
            "DELETE FROM upcoming_state WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id],
        )?;
        transaction.execute(
            "INSERT INTO upcoming_state (account_id, calendar_id, fetched_at, window_start, window_end,
                                         complete_through, truncated, dirty, zone)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
            params![
                account_id,
                calendar_id,
                state.fetched_at.timestamp(),
                state.window_start.timestamp(),
                state.window_end.timestamp(),
                state.complete_through.timestamp(),
                state.truncated,
                state.zone
            ],
        )?;
        let mut insert = transaction.prepare(&format!(
            "INSERT OR REPLACE INTO upcoming_events ({EVENT_COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"
        ))?;
        for google in events {
            let event = &google.event;
            insert.execute(params![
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
        drop(insert);
        transaction.execute(
            "DELETE FROM upcoming_state WHERE fetched_at < ?1 OR (account_id, calendar_id) NOT IN
               (SELECT account_id, calendar_id FROM upcoming_state ORDER BY fetched_at DESC LIMIT ?2)",
            params![(state.fetched_at - KEPT_FOR).timestamp(), KEPT_CALENDARS],
        )?;
        transaction.commit()?;

        Ok(())
    }

    /// What the last fetch of the calendar recorded, without its events.
    pub fn upcoming_state(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<UpcomingState>, Error> {
        let state = self
            .connection
            .query_row(
                "SELECT fetched_at, window_start, window_end, complete_through, truncated, dirty, zone
                 FROM upcoming_state WHERE account_id = ?1 AND calendar_id = ?2",
                [account_id, calendar_id],
                |row| {
                    Ok(UpcomingState {
                        fetched_at: seconds(row, 0)?,
                        window_start: seconds(row, 1)?,
                        window_end: seconds(row, 2)?,
                        complete_through: seconds(row, 3)?,
                        truncated: row.get(4)?,
                        dirty: row.get(5)?,
                        zone: row.get(6)?,
                    })
                },
            )
            .optional()?;

        Ok(state)
    }

    /// The calendar's upcoming copy, or `None` when it was never fetched (or was trimmed).
    pub fn upcoming(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<UpcomingCache>, Error> {
        let Some(state) = self.upcoming_state(account_id, calendar_id)? else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare(&format!(
            "SELECT {EVENT_COLUMNS} FROM upcoming_events
             WHERE account_id = ?1 AND calendar_id = ?2 ORDER BY start_at, event_id"
        ))?;
        let events = statement
            .query_map([account_id, calendar_id], read_event)?
            .map(|cached| cached.map(|cached| cached.google))
            .collect::<Result<_, _>>()?;

        Ok(Some(UpcomingCache { state, events }))
    }

    /// An edit went through for this calendar: its upcoming copy is out of date and the next load
    /// fetches again. The copy stays visible meanwhile.
    pub fn mark_upcoming_dirty(&self, account_id: &str, calendar_id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE upcoming_state SET dirty = 1 WHERE account_id = ?1 AND calendar_id = ?2",
            [account_id, calendar_id],
        )?;

        Ok(())
    }
}
