//! What the event sheet reads beyond the event itself, and the jobs behind it: guests, video
//! link, availability and visibility (`Snapshot::event_details`), how a series repeats
//! (`Snapshot::series_repeat`, read from Google on request with `Handle::load_series`), the guests
//! and places of past events (`Snapshot::attendee_suggestions`, `Snapshot::location_suggestions`,
//! read from the cache on request with `Handle::load_suggestions`, never on every publish), and the
//! writes that carry them (`Handle::write_event`, `Handle::move_event`).

use super::{snapshot::split_event_key, *};
use brief_calendar::recurrence::{Anchor, Recurrence};
use brief_model::EventDetails;
use brief_sync::{AttendeeSuggestion, EventExtras, LocationSuggestion, MoveRequest};
use chrono::NaiveDate;
use chrono_tz::Tz;
use std::sync::Arc;

/// Most guests kept per account for suggestions; a longer address book is cut at the least used.
const SUGGESTED_ATTENDEES: usize = 200;
/// Most places kept per account for suggestions.
const SUGGESTED_LOCATIONS: usize = 100;

/// How a repeating series repeats, as its master says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesRepeat {
    /// The rule when the sheet can edit all of it; `unsupported_rule` says it cannot.
    pub recurrence: Recurrence,
    /// The local date of the series' first occurrence.
    pub start_date: NaiveDate,
    /// The IANA zone the rule runs in.
    pub timezone: String,
}

/// The guests and places an account used before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountSuggestions {
    pub attendees: Vec<AttendeeSuggestion>,
    pub locations: Vec<LocationSuggestion>,
}

/// The parts of a [`Snapshot`] behind the event sheet's extra fields.
#[derive(Clone, Default)]
pub struct EventFieldExtras {
    /// Event view key to its details. Events with nothing but the defaults are absent. Shared, so
    /// a copy of the snapshot does not copy every guest list.
    pub details: HashMap<String, Arc<EventDetails>>,
    /// Account id to what its past events suggest, as of the last `Handle::load_suggestions`.
    pub suggestions: HashMap<String, Arc<AccountSuggestions>>,
    /// Event view key to the key of its series, only while the series rule is known.
    pub event_series: HashMap<String, Arc<str>>,
    /// Series key (`account/calendar/series id`) to its rule.
    pub series: HashMap<Arc<str>, SeriesRepeat>,
    /// Event view key to why the last `Handle::load_series` failed.
    pub series_errors: HashMap<String, String>,
}

impl Snapshot {
    /// The guests, availability, visibility and video link of an event by view key; the defaults
    /// (no guests, busy, default visibility, no link) when it has none of them.
    pub fn event_details(&self, event_id: &str) -> EventDetails {
        self.extras
            .event_fields
            .details
            .get(event_id)
            .map(|details| EventDetails::clone(details))
            .unwrap_or_default()
    }

    /// How the series an occurrence belongs to repeats. `None` until `Handle::load_series` has
    /// read it (or when the event is not part of a series).
    pub fn series_repeat(&self, event_id: &str) -> Option<&SeriesRepeat> {
        let fields = &self.extras.event_fields;

        fields
            .event_series
            .get(event_id)
            .and_then(|series| fields.series.get(series))
    }

    /// Why the last `Handle::load_series` of this occurrence failed, until a later one succeeds.
    #[allow(
        dead_code,
        reason = "the event sheet does not show a failed series read yet"
    )]
    pub fn series_error(&self, event_id: &str) -> Option<&str> {
        self.extras
            .event_fields
            .series_errors
            .get(event_id)
            .map(String::as_str)
    }

    /// Guests from the account's past events whose address or name starts with `typed`, most used
    /// first, then most recent. An empty `typed` gives the most used ones. Never another account's.
    pub fn attendee_suggestions(
        &self,
        account_id: &str,
        typed: &str,
        limit: usize,
    ) -> Vec<&AttendeeSuggestion> {
        let typed = typed.trim().to_lowercase();
        let Some(suggestions) = self.extras.event_fields.suggestions.get(account_id) else {
            return Vec::new();
        };

        suggestions
            .attendees
            .iter()
            .filter(|guest| {
                typed.is_empty()
                    || guest.email.to_lowercase().starts_with(&typed)
                    || guest.display_name.as_deref().is_some_and(|name| {
                        let name = name.to_lowercase();
                        name.starts_with(&typed)
                            || name.split_whitespace().any(|word| word.starts_with(&typed))
                    })
            })
            .take(limit)
            .collect()
    }

    /// Places from the account's past events that contain `typed` (ignoring case), most used
    /// first, then most recent. An empty `typed` gives the most used ones.
    pub fn location_suggestions(
        &self,
        account_id: &str,
        typed: &str,
        limit: usize,
    ) -> Vec<&LocationSuggestion> {
        let typed = typed.trim().to_lowercase();
        let Some(suggestions) = self.extras.event_fields.suggestions.get(account_id) else {
            return Vec::new();
        };

        suggestions
            .locations
            .iter()
            .filter(|place| typed.is_empty() || place.location.to_lowercase().contains(&typed))
            .take(limit)
            .collect()
    }
}

impl SeriesRepeat {
    pub(super) fn from_record(record: &brief_sync::SeriesRecord) -> Self {
        let zone: Tz = record.timezone.parse().unwrap_or(Tz::UTC);

        Self {
            recurrence: Recurrence::parse(
                &record.recurrence,
                Anchor {
                    date: record.start_date,
                    zone,
                },
            ),
            start_date: record.start_date,
            timezone: record.timezone.clone(),
        }
    }
}

/// What the past events of every account suggest. Reads the details of every cached event, which
/// is why it runs only when the event sheet asks for it (`Handle::load_suggestions`).
fn read_suggestions(
    store: &Store,
    account_ids: impl Iterator<Item = String>,
) -> Result<HashMap<String, Arc<AccountSuggestions>>, Error> {
    account_ids
        .map(|account_id| {
            let suggestions = AccountSuggestions {
                attendees: store.past_attendees(&account_id, SUGGESTED_ATTENDEES)?,
                locations: store.past_locations(&account_id, SUGGESTED_LOCATIONS)?,
            };

            Ok((account_id, Arc::new(suggestions)))
        })
        .collect()
}

/// A series-rule read for the sync thread.
pub(super) struct SeriesJob {
    /// The occurrence's view key, which the answer is filed under.
    event_key: String,
    account_id: String,
    calendar_id: String,
    event_id: String,
}

impl Handle {
    /// Queues a create or an update that also carries [`EventExtras`]: guests, a repeat rule, a
    /// Google Meet, availability, visibility, reminders, who is told, and the scope (this event or
    /// all events in the series). It is one journaled write: the same optimistic placement,
    /// stale check, unknown-outcome rule and `operation_id` retry as [`Handle::write`]. Checks
    /// that need no network (guest limits, reminder caps, a scope that does not fit, a series
    /// edit that changes its time) are answered as `WriteError::Invalid` with nothing sent.
    ///
    /// After a write of a whole series, or one that makes an event repeat, the service reads the
    /// calendar again straight away: the occurrences appear with the next snapshot.
    pub fn write_event(&self, request: WriteRequest, extras: EventExtras) {
        self.queue_write(QueuedWrite::Edit {
            request,
            extras: Box::new(extras),
        });
    }

    /// Queues a move of an event to another calendar of the same account (`events.move`), as a
    /// write of its own. The answer is `Update::Write`; `Written::event_id` is the id the event
    /// has in the destination. Refused as `WriteError::Invalid` with nothing sent: another
    /// account's calendar, the same calendar, an occurrence of a repeating event.
    pub fn move_event(&self, request: MoveRequest) {
        self.queue_write(QueuedWrite::Move(request));
    }

    /// Reads the repeat rule of the series an occurrence belongs to from Google, so that
    /// [`Snapshot::series_repeat`] can answer; the answer is the next snapshot (or
    /// [`Snapshot::series_error`]). `event_id` is the occurrence's view key. Nothing is written.
    /// Reads the guests and places of the cached past events, so that
    /// [`Snapshot::attendee_suggestions`] and [`Snapshot::location_suggestions`] can answer; the
    /// answer is the next snapshot. Asked when the event sheet opens: the read scans every cached
    /// event, so the service never does it on its own. Needs no Google access.
    pub fn load_suggestions(&self) {
        if !self.inner.suggestions_wanted.swap(true, Ordering::SeqCst) {
            let _ = self.sync.send(scheduler::Message::Run);
        }
    }

    pub fn load_series(&self, event_id: &str) {
        let Some((account_id, calendar_id, id)) = split_event_key(event_id) else {
            return;
        };
        let job = SeriesJob {
            event_key: event_id.to_owned(),
            account_id: account_id.to_owned(),
            calendar_id: calendar_id.to_owned(),
            event_id: id.to_owned(),
        };
        if self.inner.config().is_none() {
            return self.inner.reject_series_job(job);
        }
        {
            let mut queued = self.inner.series_jobs.lock().unwrap();
            if queued
                .iter()
                .any(|queued| queued.event_key == job.event_key)
            {
                return;
            }
            queued.push_back(job);
        }
        let _ = self.sync.send(scheduler::Message::Run);
    }
}

impl Inner {
    /// The suggestions read asked for by `Handle::load_suggestions`, then the cache goes out.
    pub(super) fn run_suggestions_job(&self, store: &Store, vault: &Vault) {
        self.suggestions_wanted.store(false, Ordering::SeqCst);
        let read = store.accounts().and_then(|accounts| {
            read_suggestions(
                store,
                accounts.into_iter().map(|account| account.account_id),
            )
        });
        match read {
            Ok(suggestions) => *self.suggestions.lock().unwrap() = suggestions,
            // The earlier copy stays: suggestions are a convenience, not a fact.
            Err(error) => tracing::warn!(action = "suggestions_read_failed", %error),
        }
        self.publish(store, vault);
    }

    /// The suggestions read so far go into the snapshot (shared, not copied).
    pub(super) fn attach_suggestions(&self, snapshot: &mut Snapshot) {
        snapshot.extras.event_fields.suggestions = self.suggestions.lock().unwrap().clone();
    }

    pub(super) fn run_series_job(
        &self,
        job: SeriesJob,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
    ) {
        let outcome = syncer.read_series(
            store,
            &job.account_id,
            &job.calendar_id,
            &job.event_id,
            refresh_token(vault),
        );
        match outcome {
            Ok(()) => {
                self.series_errors.lock().unwrap().remove(&job.event_key);
            }
            Err(error) => {
                tracing::warn!(action = "series_read_failed", %error);
                self.series_errors
                    .lock()
                    .unwrap()
                    .insert(job.event_key, error.to_string());
            }
        }
        self.publish(store, vault);
    }

    /// Answers a series read that cannot run (no OAuth client, so no credential).
    pub(super) fn reject_series_job(&self, job: SeriesJob) {
        self.series_errors
            .lock()
            .unwrap()
            .insert(job.event_key, Error::Vault.to_string());
    }

    /// The failures of the last series reads go into the snapshot.
    pub(super) fn attach_series_errors(&self, snapshot: &mut Snapshot) {
        snapshot.extras.event_fields.series_errors = self.series_errors.lock().unwrap().clone();
    }

    /// One queued write, then the cache goes out so the confirmed event is already in the
    /// snapshot that precedes the result.
    pub(super) fn run_write(
        &self,
        queued: QueuedWrite,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
    ) {
        let (outcome, resync) = match &queued {
            QueuedWrite::Edit { request, extras } => {
                match syncer.write_edit(store, request, extras, refresh_token(vault)) {
                    Ok(done) => (Ok(done.written), done.resync),
                    Err(error) => (Err(error), false),
                }
            }
            QueuedWrite::Move(request) => (
                syncer.move_event(store, request, refresh_token(vault)),
                false,
            ),
        };
        for calendar_id in queued.calendar_ids() {
            self.mark_upcoming_dirty(store, queued.account_id(), calendar_id, &outcome);
        }
        self.publish(store, vault);
        self.send(Update::Write(WriteResult {
            operation_id: queued.operation_id().to_owned(),
            outcome,
        }));
        if resync {
            // A series was written: only a full read of the calendar shows its occurrences.
            self.sync_round(syncer, store, vault, Utc::now());
        }
    }
}

impl QueuedWrite {
    pub(super) fn operation_id(&self) -> &str {
        match self {
            Self::Edit { request, .. } => &request.operation_id,
            Self::Move(request) => &request.operation_id,
        }
    }

    fn account_id(&self) -> &str {
        match self {
            Self::Edit { request, .. } => &request.account_id,
            Self::Move(request) => &request.account_id,
        }
    }

    /// The calendars the write changes: a move changes two.
    fn calendar_ids(&self) -> Vec<&str> {
        match self {
            Self::Edit { request, .. } => vec![request.calendar_id.as_str()],
            Self::Move(request) => vec![
                request.calendar_id.as_str(),
                request.destination_calendar_id.as_str(),
            ],
        }
    }
}
