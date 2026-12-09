//! What past events suggest for a new one: the guests and the places the user already used, per
//! account. Read from the cached events of that account only, so no scope beyond calendar events
//! is needed and one account's contacts never reach another account's sheet.

use super::{Store, parse_details, seconds_from};
use crate::Error;
use chrono::{DateTime, Utc};
use rusqlite::params;
use std::collections::HashMap;

/// A guest from past events, most used first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttendeeSuggestion {
    pub email: String,
    pub display_name: Option<String>,
    pub times_used: u32,
    pub last_used: DateTime<Utc>,
}

/// A place from past events, most used first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocationSuggestion {
    pub location: String,
    pub times_used: u32,
    pub last_used: DateTime<Utc>,
}

impl Store {
    /// The guests of the account's cached events other than the account itself and rooms, by how
    /// many events they were on, then how recently; at most `limit`.
    pub fn past_attendees(
        &self,
        account_id: &str,
        limit: usize,
    ) -> Result<Vec<AttendeeSuggestion>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT details, start_at FROM events
             WHERE account_id = ?1 AND details IS NOT NULL ORDER BY start_at",
        )?;
        let rows = statement.query_map([account_id], |row| {
            Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut by_address: HashMap<String, AttendeeSuggestion> = HashMap::new();
        for row in rows {
            let (text, start) = row?;
            let (details, start) = (parse_details(text), seconds_from(start));
            for attendee in details.attendees {
                if attendee.is_self || attendee.resource {
                    continue;
                }
                let entry = by_address
                    .entry(attendee.email.to_ascii_lowercase())
                    .or_insert_with(|| AttendeeSuggestion {
                        email: attendee.email.clone(),
                        display_name: None,
                        times_used: 0,
                        last_used: start,
                    });
                entry.times_used += 1;
                // Rows come oldest first, so the name and the date of the latest event win.
                entry.last_used = entry.last_used.max(start);
                if attendee.display_name.is_some() {
                    entry.display_name = attendee.display_name;
                }
            }
        }
        let mut suggestions: Vec<_> = by_address.into_values().collect();
        suggestions.sort_by(|first, second| {
            second
                .times_used
                .cmp(&first.times_used)
                .then(second.last_used.cmp(&first.last_used))
                .then(first.email.cmp(&second.email))
        });
        suggestions.truncate(limit);

        Ok(suggestions)
    }

    /// The non-empty locations of the account's cached events, by use, then recency; at most `limit`.
    pub fn past_locations(
        &self,
        account_id: &str,
        limit: usize,
    ) -> Result<Vec<LocationSuggestion>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT TRIM(location), COUNT(*), MAX(start_at) FROM events
             WHERE account_id = ?1 AND TRIM(location) != ''
             GROUP BY TRIM(location)
             ORDER BY COUNT(*) DESC, MAX(start_at) DESC, TRIM(location) LIMIT ?2",
        )?;
        let suggestions = statement
            .query_map(
                params![account_id, i64::try_from(limit).unwrap_or(i64::MAX)],
                |row| {
                    Ok(LocationSuggestion {
                        location: row.get(0)?,
                        times_used: row.get(1)?,
                        last_used: seconds_from(row.get(2)?),
                    })
                },
            )?
            .collect::<Result<_, _>>()?;

        Ok(suggestions)
    }
}
