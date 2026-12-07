//! The calendar events list: what one calendar has from today to about five years ahead, for the
//! panel that opens when a calendar row is clicked.
//!
//! Inside the cache window (about 30 days back to 180 ahead) the list is the synced cache, so edits,
//! pending writes and deletions show at once. Beyond it the list is the calendar's own on-demand
//! read (`brief_sync::Syncer::refresh_upcoming`), stored apart from the sync and read-only here: an
//! event the cache does not hold cannot be edited. The read runs on the sync thread like a write,
//! never on the UI thread, and a failed read keeps the earlier copy and says so.

use super::{snapshot::calendar_key, *};
use brief_google::local_day_start;
use brief_model::event_color;
use brief_sync::UPCOMING_MAX_AGE;
use chrono::Duration;
use chrono_tz::Tz;
use std::collections::HashSet;

/// How many calendars keep their list in the snapshot at once. A list costs a cache read and a
/// copy at every snapshot, so a calendar whose panel is gone is dropped with
/// [`Handle::release_upcoming`] and the oldest one leaves when more are asked for.
const SHOWN_CALENDARS: usize = 3;

/// One calendar's upcoming events as the views see them. Read it with
/// [`Snapshot::upcoming_events`]; an unrequested calendar answers the default (nothing loaded).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpcomingEvents {
    /// From the local start of today, ordered by start, with recurring events expanded. Ids are
    /// view keys like [`Snapshot::events`] (`CalendarEvent::calendar_id` is `account/calendar`,
    /// `event_id` is `account/calendar/event`), so a calendar shared between two accounts stays two
    /// lists. All-day events keep Google's exclusive end and sit on their local days. An event
    /// outside the cache window is `read_only`. Group by the local day of `start`.
    pub events: Arc<[CalendarEvent]>,
    /// A read is queued or running. The events above are the last known ones meanwhile.
    pub loading: bool,
    /// Why the last read failed (safe to show); cleared by the next one that works. The events
    /// above are still the last known ones: show this next to them, never instead of them.
    pub error: Option<String>,
    /// When the on-demand read last worked. `None` until it has: the list is then only the cache
    /// window, and `complete_through` says where it ends. That is not an empty calendar.
    pub fetched_at: Option<DateTime<Utc>>,
    /// The list may be out of date: the read is older than ten minutes or an edit has outdated it,
    /// the last read failed, or Google cannot be reached. Show the events with a "saved" mark.
    pub stale: bool,
    /// Nothing is missing before this instant. A calendar that is empty after it is empty only
    /// from here on; before a read worked this is the end of the cache window.
    pub complete_through: Option<DateTime<Utc>>,
    /// The read stopped at the event cap, so the events after `complete_through` are not loaded.
    pub truncated: bool,
}

/// A read for the sync thread.
pub(super) struct UpcomingJob {
    account_id: String,
    calendar_id: String,
}

/// `(account_id, calendar_id)`.
type CalendarId = (String, String);

/// What the service remembers about the lists in the snapshot; the rows themselves are in the cache.
#[derive(Default)]
pub(super) struct UpcomingTracker {
    /// Calendars whose list goes into the snapshot, most recently requested first.
    shown: VecDeque<CalendarId>,
    /// Calendars with a read queued or running: one request each, however often it is asked for.
    loading: HashSet<CalendarId>,
    /// Why each calendar's last read failed; cleared by its next success.
    errors: HashMap<CalendarId, String>,
}

impl Handle {
    /// Opens a calendar's list: the next snapshots carry `Snapshot::upcoming_events(account_id,
    /// calendar_id)`. The answer is the snapshot after the read, and a list from the cache window
    /// comes at once if no sync is running; until a snapshot names the calendar, treat
    /// `fetched_at == None && error == None` as loading. A copy younger than ten minutes that no
    /// edit has outdated is reused without a request; otherwise Google is read once (not
    /// repeated while one is queued or running). Calling it again for a failed or old list is the
    /// retry and the refresh.
    pub fn load_upcoming(&self, account_id: &str, calendar_id: &str) {
        let key = (account_id.to_owned(), calendar_id.to_owned());
        {
            let mut tracker = self.inner.upcoming.lock().unwrap();
            tracker.shown.retain(|shown| *shown != key);
            tracker.shown.push_front(key.clone());
            tracker.shown.truncate(SHOWN_CALENDARS);
            if !tracker.loading.insert(key) {
                return;
            }
        }

        self.inner
            .upcoming_jobs
            .lock()
            .unwrap()
            .push_back(UpcomingJob {
                account_id: account_id.to_owned(),
                calendar_id: calendar_id.to_owned(),
            });
        let _ = self.sync.send(Message::Run);
    }

    /// The panel for this calendar is closed: later snapshots no longer carry its list. The copy
    /// stays in the cache for the next open.
    pub fn release_upcoming(&self, account_id: &str, calendar_id: &str) {
        let key = (account_id.to_owned(), calendar_id.to_owned());
        self.inner
            .upcoming
            .lock()
            .unwrap()
            .shown
            .retain(|shown| *shown != key);
    }
}

impl Snapshot {
    /// The calendar's upcoming events; see [`UpcomingEvents`]. Cheap to call: the events are shared.
    pub fn upcoming_events(&self, account_id: &str, calendar_id: &str) -> UpcomingEvents {
        self.extras
            .upcoming
            .get(&calendar_key(account_id, calendar_id))
            .cloned()
            .unwrap_or_default()
    }
}

impl Inner {
    /// One read on the sync thread, then the snapshot that carries its outcome.
    pub(super) fn run_upcoming_job(
        &self,
        job: UpcomingJob,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
    ) {
        let result = syncer.refresh_upcoming(
            store,
            &job.account_id,
            &job.calendar_id,
            Utc::now(),
            refresh_token(vault),
        );
        self.finish_upcoming(job, result.err().map(|error| error.to_string()));
        self.publish(store, vault);
    }

    /// Answers a read that cannot run (no OAuth client, so no credential).
    pub(super) fn reject_upcoming_job(&self, job: UpcomingJob) {
        self.finish_upcoming(job, Some(Error::Vault.to_string()));
    }

    fn finish_upcoming(&self, job: UpcomingJob, error: Option<String>) {
        let key = (job.account_id, job.calendar_id);
        let mut tracker = self.upcoming.lock().unwrap();
        tracker.loading.remove(&key);
        match error {
            Some(message) => tracker.errors.insert(key, message),
            None => tracker.errors.remove(&key),
        };
    }

    /// An edit to the calendar went through (or may have): its far copy is out of date, and the
    /// next load reads again.
    pub(super) fn mark_upcoming_dirty<T>(
        &self,
        store: &Store,
        account_id: &str,
        calendar_id: &str,
        outcome: &Result<T, WriteError>,
    ) {
        if matches!(outcome, Ok(_) | Err(WriteError::Unknown))
            && let Err(error) = store.mark_upcoming_dirty(account_id, calendar_id)
        {
            tracing::warn!(action = "upcoming_mark_dirty_failed", %error);
        }
    }

    /// Disconnect: nothing about the account's lists stays behind (its rows go with the account).
    pub(super) fn forget_account_upcoming(&self, account_id: &str) {
        let mut tracker = self.upcoming.lock().unwrap();
        tracker.shown.retain(|(account, _)| account != account_id);
        tracker.loading.retain(|(account, _)| account != account_id);
        tracker
            .errors
            .retain(|(account, _), _| account != account_id);
    }

    /// Adds the lists of the calendars in `shown` to a snapshot built from the same cache.
    pub(super) fn attach_upcoming(
        &self,
        snapshot: &mut Snapshot,
        store: &Store,
        now: DateTime<Utc>,
    ) {
        let (shown, loading, errors) = {
            let tracker = self.upcoming.lock().unwrap();
            (
                tracker.shown.clone(),
                tracker.loading.clone(),
                tracker.errors.clone(),
            )
        };
        for key in shown {
            let (account_id, calendar_id) = &key;
            let view_key = calendar_key(account_id, calendar_id);
            let Some(color) = snapshot
                .accounts
                .iter()
                .filter(|account| account.account_id == *account_id)
                .flat_map(|account| &account.calendars)
                .find(|calendar| calendar.key == view_key)
                .map(|calendar| calendar.color)
            else {
                continue;
            };
            let upcoming = upcoming_of(
                snapshot,
                store,
                &key,
                &view_key,
                color,
                (loading.contains(&key), errors.get(&key).cloned()),
                now,
            );
            snapshot.extras.upcoming.insert(view_key, upcoming);
        }
    }
}

/// The cache window's events of the calendar, then the read's events from where the window ends.
fn upcoming_of(
    snapshot: &mut Snapshot,
    store: &Store,
    (account_id, calendar_id): &CalendarId,
    view_key: &str,
    color: u32,
    (loading, error): (bool, Option<String>),
    now: DateTime<Utc>,
) -> UpcomingEvents {
    let day_start = local_day_start(now, snapshot.zone.unwrap_or(Tz::UTC));
    let covered_end = snapshot.covered.map(|(_, end)| end);
    let mut events: Vec<CalendarEvent> = snapshot
        .events
        .iter()
        .filter(|event| event.calendar_id == view_key && event.end > day_start)
        .cloned()
        .collect();

    let (cache, error) = match store.upcoming(account_id, calendar_id) {
        Ok(cache) => (cache, error),
        Err(failure) => (None, error.or_else(|| Some(failure.to_string()))),
    };
    if let Some(cache) = &cache {
        for google in &cache.events {
            // Inside the cache window the synced copy is the truth (edits, deletions, new events).
            let inside_cache = covered_end.is_some_and(|end| google.event.start < end);
            if inside_cache || google.event.end <= day_start {
                continue;
            }

            let event_id = format!("{view_key}/{}", google.event.event_id);
            if google.recurring_event_id.is_some() {
                snapshot.recurring.insert(event_id.clone());
            }
            if let Some(reminders @ EventReminders::Custom(_)) = &google.reminders {
                snapshot
                    .extras
                    .event_reminders
                    .insert(event_id.clone(), reminders.clone());
            }
            let own_color = google.color_id.as_deref().and_then(event_color);
            if let (Some(color_id), Some(_)) = (&google.color_id, own_color) {
                snapshot
                    .extras
                    .event_color_ids
                    .insert(event_id.clone(), color_id.clone());
            }
            events.push(CalendarEvent {
                event_id,
                calendar_id: view_key.to_owned(),
                color: own_color.map_or(color, |own| own.rgb),
                // The cache holds no row to write against.
                read_only: true,
                ..google.event.clone()
            });
        }
    }

    let aged = |cache: &brief_sync::UpcomingCache| {
        let age = now - cache.state.fetched_at;

        cache.state.dirty || age < Duration::zero() || age >= UPCOMING_MAX_AGE
    };
    let stale = cache.as_ref().is_some_and(aged)
        || error.is_some()
        || snapshot.extras.connectivity.is_offline();
    // The window's events are complete to its end even when the read was cut before that.
    let complete_through = match (&cache, covered_end) {
        (Some(cache), Some(end)) => Some(cache.state.complete_through.max(end)),
        (Some(cache), None) => Some(cache.state.complete_through),
        (None, end) => end,
    };

    UpcomingEvents {
        events: events.into(),
        loading,
        error,
        fetched_at: cache.as_ref().map(|cache| cache.state.fetched_at),
        stale,
        complete_through,
        truncated: cache.is_some_and(|cache| cache.state.truncated),
    }
}
