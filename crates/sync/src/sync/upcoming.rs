//! The long-range read of one calendar's upcoming events, for the "calendar events" list.
//!
//! The `syncToken` sync keeps about a year back and a year ahead for every calendar. This is a second,
//! on-demand read of ONE calendar from today to five years ahead (`events.list` with
//! `singleEvents=true`, ordered by start, paginated, capped), stored in its own tables
//! (`store/upcoming.rs`). It is not a sync path: it has no sync token, never runs on a schedule,
//! never writes to `events` or the journal, and so cannot overwrite a pending edit or disturb the
//! sync token. A failed fetch changes nothing, so the earlier copy stays. See docs/google.md.

use super::Syncer;
use crate::{Error, Store, UpcomingState, align_cache_zone};
use chrono::{DateTime, Duration, Utc};

/// How far ahead the read looks; recurring series are expanded up to here.
pub const UPCOMING_HORIZON: Duration = Duration::days(5 * 365 + 1);
/// The most events one read keeps. A calendar with more is cut at the earliest part and says so.
pub const UPCOMING_CAP: usize = 500;
/// A copy younger than this is reused without a request.
pub const UPCOMING_MAX_AGE: Duration = Duration::minutes(10);

/// What a load did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpcomingRefresh {
    /// The stored copy is recent enough: no request was made.
    Fresh,
    /// Google was read and the copy replaced; `truncated` says it hit the event cap.
    Fetched { truncated: bool },
}

impl Syncer {
    /// Makes sure the calendar has an upcoming copy younger than [`UPCOMING_MAX_AGE`] that no edit
    /// has outdated, reading Google when it has not. `Err` means nothing changed: the earlier copy
    /// (if any) is kept, and a failed read is never stored as an empty list.
    pub fn refresh_upcoming(
        &mut self,
        store: &mut Store,
        account_id: &str,
        calendar_id: &str,
        now: DateTime<Utc>,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<UpcomingRefresh, Error> {
        let result =
            self.refresh_upcoming_inner(store, account_id, calendar_id, now, &refresh_token);
        tracing::info!(
            action = "upcoming_refresh",
            account_id,
            outcome = result.as_ref().map_or_else(
                |error| error.to_string(),
                |refresh| match refresh {
                    UpcomingRefresh::Fresh => "fresh".into(),
                    UpcomingRefresh::Fetched { truncated: true } =>
                        "fetched, cut at the cap".into(),
                    UpcomingRefresh::Fetched { truncated: false } => "fetched".into(),
                }
            )
        );
        if let Err(error) = &result {
            self.forget_token_after(account_id, error);
        }

        result
    }

    fn refresh_upcoming_inner(
        &mut self,
        store: &mut Store,
        account_id: &str,
        calendar_id: &str,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<UpcomingRefresh, Error> {
        let calendar = store
            .calendars(account_id)?
            .into_iter()
            .find(|calendar| calendar.id == calendar_id)
            .ok_or(Error::Google(brief_google::Error::NotFound))?;
        // The same zone the sync uses, so all-day days land on the same dates as in the cache.
        let zone = align_cache_zone(store, (self.zone_source)())?;
        if let Some(state) = store.upcoming_state(account_id, calendar_id)?
            && is_fresh(&state, zone.name(), now)
        {
            return Ok(UpcomingRefresh::Fresh);
        }

        self.google.set_display_zone(zone);
        let access_token = self.access_token(account_id, refresh_token)?;
        let window = self.google.events_in_window(
            &access_token,
            &calendar,
            now,
            UPCOMING_HORIZON,
            UPCOMING_CAP,
        )?;
        // Ordered by start, so a cut list is complete up to its last start and nothing later.
        let complete_through = match (window.truncated, window.events.last()) {
            (true, Some(last)) => last.event.start,
            (true, None) => window.window_start,
            (false, _) => window.window_end,
        };
        let state = UpcomingState {
            fetched_at: now,
            window_start: window.window_start,
            window_end: window.window_end,
            complete_through,
            truncated: window.truncated,
            dirty: false,
            zone: zone.name().to_owned(),
        };
        store.store_upcoming(account_id, calendar_id, &window.events, &state)?;

        Ok(UpcomingRefresh::Fetched {
            truncated: window.truncated,
        })
    }
}

/// Younger than the maximum age (a clock that moved back counts as old), not outdated by an edit,
/// and built in the zone in force now.
fn is_fresh(state: &UpcomingState, zone_name: &str, now: DateTime<Utc>) -> bool {
    let age = now - state.fetched_at;

    !state.dirty && state.zone == zone_name && age >= Duration::zero() && age < UPCOMING_MAX_AGE
}

#[cfg(test)]
mod tests;
