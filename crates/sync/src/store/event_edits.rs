//! What the richer event writes need besides the events themselves: the rule of each repeating
//! series the user looked at, and the destination of a journaled calendar move.

use super::{Store, apply, journal::insert_operation};
use crate::{Error, Operation, OperationState};
use brief_google::EventChange;
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

/// A series master as Google last reported it. Masters are never cached as events (the cache
/// holds the expanded occurrences), so the rule is kept here, keyed by the master's provider id,
/// which every occurrence names as its `recurring_event_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesRecord {
    /// The `recurrence` lines: the rule plus any `EXDATE`/`RDATE` lines.
    pub recurrence: Vec<String>,
    /// The local date the first occurrence starts on, which rules without explicit parts mean.
    pub start_date: NaiveDate,
    /// The IANA zone of the series (the zone its rule runs in).
    pub timezone: String,
    /// The master's `etag` when it was read: the version of the series the user saw. A whole-series
    /// write is refused as stale when Google's master has another one. Empty: never read.
    pub etag: String,
}

/// A series rule to keep in the transaction that finishes a write.
pub struct SeriesUpdate<'a> {
    pub calendar_id: &'a str,
    pub series_id: &'a str,
    pub record: &'a SeriesRecord,
}

fn write_series(
    connection: &Connection,
    account_id: &str,
    calendar_id: &str,
    series_id: &str,
    record: &SeriesRecord,
) -> Result<(), Error> {
    connection.execute(
        "INSERT OR REPLACE INTO series (account_id, calendar_id, series_id, recurrence, start_date, timezone, etag)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            account_id,
            calendar_id,
            series_id,
            serde_json::to_string(&record.recurrence).unwrap_or_else(|_| "[]".into()),
            record.start_date.to_string(),
            record.timezone,
            record.etag
        ],
    )?;

    Ok(())
}

impl Store {
    pub fn save_series(
        &self,
        account_id: &str,
        calendar_id: &str,
        series_id: &str,
        record: &SeriesRecord,
    ) -> Result<(), Error> {
        write_series(&self.connection, account_id, calendar_id, series_id, record)
    }

    /// The `etag` the stored rule of a series was read with; `None` when no rule is stored.
    pub fn series_etag(
        &self,
        account_id: &str,
        calendar_id: &str,
        series_id: &str,
    ) -> Result<Option<String>, Error> {
        let etag = self
            .connection
            .query_row(
                "SELECT etag FROM series WHERE account_id = ?1 AND calendar_id = ?2 AND series_id = ?3",
                [account_id, calendar_id, series_id],
                |row| row.get(0),
            )
            .optional()?;

        Ok(etag)
    }

    /// Every known series, by account, calendar and series id.
    pub fn series(&self) -> Result<HashMap<(String, String, String), SeriesRecord>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT account_id, calendar_id, series_id, recurrence, start_date, timezone, etag FROM series",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                (row.get(0)?, row.get(1)?, row.get(2)?),
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut records = HashMap::new();
        for row in rows {
            let (key, recurrence, start_date, timezone, etag) = row?;
            // A row this build cannot read is skipped; loading the series again rewrites it.
            if let (Ok(recurrence), Ok(start_date)) = (
                serde_json::from_str(&recurrence),
                start_date.parse::<NaiveDate>(),
            ) {
                records.insert(
                    key,
                    SeriesRecord {
                        recurrence,
                        start_date,
                        timezone,
                        etag,
                    },
                );
            }
        }

        Ok(records)
    }

    /// Forgets series nobody has an occurrence of any more.
    pub(super) fn prune_series(&self) -> Result<(), Error> {
        self.connection.execute(
            "DELETE FROM series WHERE NOT EXISTS (
                SELECT 1 FROM events WHERE events.account_id = series.account_id
                AND events.calendar_id = series.calendar_id
                AND events.recurring_event_id = series.series_id)",
            [],
        )?;

        Ok(())
    }

    /// [`Store::begin_operation`] for a move, which also notes where it goes, in one transaction:
    /// a journal row for a move that does not say its destination could only be settled wrongly.
    pub fn begin_move_operation(
        &mut self,
        operation: &Operation,
        destination_calendar_id: &str,
    ) -> Result<Operation, Error> {
        let transaction = self.connection.transaction()?;
        insert_operation(&transaction, operation)?;
        transaction.execute(
            "INSERT OR IGNORE INTO operation_moves (operation_id, destination_calendar_id) VALUES (?1, ?2)",
            [operation.operation_id.as_str(), destination_calendar_id],
        )?;
        transaction.commit()?;

        Ok(self
            .operation(&operation.operation_id)?
            .expect("the row was just inserted or already present"))
    }

    /// The calendar a journaled operation moves its event to; `None` for any other write.
    pub fn move_destination(&self, operation_id: &str) -> Result<Option<String>, Error> {
        let destination = self
            .connection
            .query_row(
                "SELECT destination_calendar_id FROM operation_moves WHERE operation_id = ?1",
                [operation_id],
                |row| row.get(0),
            )
            .optional()?;

        Ok(destination)
    }

    /// [`Store::finish_operation`] for an outcome that touches more than one calendar (a move
    /// removes the event from the source and adds it to the destination), in one transaction.
    /// `series` are the series rules the answer carried: each is kept and its calendar's sync token
    /// dropped (the next sync reads the occurrences), in the same transaction, so a storage error
    /// leaves the journal open instead of a half-finished write.
    pub fn finish_operation_across(
        &mut self,
        operation: &Operation,
        state: OperationState,
        changes: &[(&str, EventChange)],
        series: &[SeriesUpdate],
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        for (calendar_id, change) in changes {
            apply(
                &transaction,
                &operation.account_id,
                calendar_id,
                std::slice::from_ref(change),
            )?;
        }
        for update in series {
            write_series(
                &transaction,
                &operation.account_id,
                update.calendar_id,
                update.series_id,
                update.record,
            )?;
            transaction.execute(
                "UPDATE calendars SET sync_token = NULL WHERE account_id = ?1 AND calendar_id = ?2",
                [operation.account_id.as_str(), update.calendar_id],
            )?;
        }
        transaction.execute(
            "UPDATE operations SET state = ?2 WHERE operation_id = ?1",
            [operation.operation_id.as_str(), state.as_str()],
        )?;
        transaction.commit()?;

        Ok(())
    }
}
