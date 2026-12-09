//! Event writes: create, update (which includes move and resize) and delete.
//!
//! Every write is journaled under a caller-chosen `operation_id` before it is sent, so repeating
//! the id never sends a second request: an applied or failed operation answers from the journal, and
//! a pending or uncertain one is settled by reading the event back, never by replaying the write.
//! The journal stores no payload, so an unknown outcome is settled by looking at Google's state:
//! the `calendarOperation` marker that `calendar-google` writes into every event says whether this
//! operation got through.
//!
//! Scope: single events, and one occurrence of a recurring series (an instance id is patched or
//! deleted on its own). The whole series is edited through [`EditScope::AllInSeries`] of
//! [`Syncer::write_edit`]: the series master is read, then patched without its times. Deleting a
//! whole series and removing a repeat are rejected.
//!
//! Reminders, guests, a repeat rule, a Google Meet, availability and visibility ride on a create or
//! an update ([`EventExtras`], `Syncer::write_edit`): the same journal, the same request and the
//! same settling, so they are never a second write that could fail alone. A move to another
//! calendar of the same account ([`MoveRequest`]) is a write of its own.
//!
//! A series master is never cached as an event: the cache holds the expanded occurrences. After a
//! write that returns one, its rule is kept in the `series` table and the calendar's sync token is
//! dropped, so the next sync reads the occurrences ([`EditOutcome::resync`]).
//!
//! An event's own colour is an update like any other (`Syncer::set_event_color`): same journal,
//! same `If-Match`, same settling. A calendar's colour is not an event write and is in `color.rs`.

use super::Syncer;
use crate::{CachedEvent, Error, Operation, OperationKind, OperationState, Store};
use brief_calendar::CalendarEvent;
use brief_google::{
    Calendar, EventChange, EventParts, GoogleEvent, SeriesPatch, created_event_id, event_id_for,
};
use brief_model::{EditScope, EventReminders, SendUpdates, merged_attendees, series_attendees};
use chrono_tz::Tz;
use edit::{Finishing, NO_EXTRAS, recurrence_for, series_record, validate_extras};
use std::fmt;

mod edit;

pub use edit::EventExtras;

pub struct WriteRequest {
    pub account_id: String,
    pub calendar_id: String,
    /// Chosen once per user action and reused for every retry of it. A new attempt after a
    /// failure is a new action: a new `operation_id` (and a new draft id for a create).
    pub operation_id: String,
    pub change: Change,
}

pub enum Change {
    /// `event.event_id` must be a fresh UUID: it fixes the provider id the event gets.
    Create(CalendarEvent),
    /// `event` is the wanted state (new title, or new start and end for a move or resize);
    /// `event.event_id` is the cached id. `expected_revision` is the `revision` the user was
    /// looking at: if the cache moved on since, the write is stale and nothing is sent.
    Update {
        event: CalendarEvent,
        expected_revision: i64,
    },
    Delete {
        event_id: String,
        expected_revision: i64,
    },
}

/// Sets an event's own colour, or clears it. Journaled and settled exactly like an update.
pub struct EventColorRequest {
    pub account_id: String,
    pub calendar_id: String,
    /// Chosen once per user action and reused for every retry of it.
    pub operation_id: String,
    /// The cached id of the event (an occurrence id for a recurring event).
    pub event_id: String,
    /// One of Google's eleven event colour ids (`brief_model::EVENT_COLORS`), or `None` to follow
    /// the calendar's colour again.
    pub color_id: Option<String>,
    /// The `revision` the user was looking at; a cache that moved on makes this stale.
    pub expected_revision: i64,
}

/// Moves an event to another calendar of the same account (`events.move`), as a write of its own:
/// journaled, settled by looking at both calendars, never replayed. Nothing else changes with it.
/// An occurrence of a repeating event cannot move, nor can an event of another account's calendar.
pub struct MoveRequest {
    pub account_id: String,
    /// The calendar the event is in now.
    pub calendar_id: String,
    pub destination_calendar_id: String,
    /// Chosen once per user action and reused for every retry of it.
    pub operation_id: String,
    /// The cached id of the event.
    pub event_id: String,
    /// The `revision` the user was looking at; a cache that moved on makes this stale.
    pub expected_revision: i64,
    /// Who is told about the new organizer.
    pub send_updates: SendUpdates,
}

/// A confirmed write. For a create, `event_id` is the id the event has in the cache; for a move,
/// the id it has in the destination calendar.
#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    pub event_id: String,
}

/// A confirmed [`Syncer::write_edit`].
#[derive(Debug, PartialEq, Eq)]
pub struct EditOutcome {
    pub written: Written,
    /// The write changed a whole series (or made an event repeat): the cache cannot show the
    /// occurrences until its calendar is read again, which the next sync does. Run one now.
    pub resync: bool,
}

#[derive(Debug)]
pub enum WriteError {
    /// The calendar role or the event type forbids it. Nothing was sent or journaled.
    ReadOnly,
    /// A series master was named directly: the cache holds only its occurrences, so a series is
    /// edited from one of them with `EditScope::AllInSeries`.
    SeriesEdit,
    /// The event changed in Google since the user read it. The cache holds the newer version.
    Stale,
    /// The event failed validation. Nothing was sent or journaled.
    Invalid(String),
    /// Google did not apply it (rejected, or never received it). Retry from the form.
    NotApplied,
    /// The request may or may not have reached Google. The operation stays pending and the next
    /// sync (or a repeat of the same `operation_id`) settles it. Do not offer a plain retry.
    Unknown,
    Failed(Error),
}

impl fmt::Display for WriteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadOnly => formatter.write_str("This calendar or event is read-only."),
            Self::SeriesEdit => formatter.write_str(
                "This is a repeating series, not one event. Open one of its occurrences and choose \"All events in the series\" to change the whole series.",
            ),
            Self::Stale => formatter.write_str(
                "The event changed in Google. The latest version is shown; review it and save again.",
            ),
            Self::Invalid(message) => formatter.write_str(message),
            Self::NotApplied => formatter.write_str("Google did not apply the change."),
            Self::Unknown => formatter.write_str(
                "Could not confirm that Google saved the change. It stays pending and is checked on the next sync.",
            ),
            Self::Failed(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<Error> for WriteError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

/// What either kind of request asks for, borrowed, so one code path journals and sends both.
struct Job<'a> {
    account_id: &'a str,
    calendar_id: &'a str,
    operation_id: &'a str,
    /// What a create or an update sends besides its fields.
    extras: &'a EventExtras,
    action: Action<'a>,
}

enum Action<'a> {
    Create(&'a CalendarEvent),
    Update {
        event: &'a CalendarEvent,
        expected_revision: i64,
    },
    Delete {
        event_id: &'a str,
        expected_revision: i64,
    },
    Color {
        event_id: &'a str,
        color_id: Option<&'a str>,
        expected_revision: i64,
    },
    Move {
        event_id: &'a str,
        destination_calendar_id: &'a str,
        expected_revision: i64,
        send_updates: SendUpdates,
    },
}

impl Action<'_> {
    fn kind(&self) -> OperationKind {
        match self {
            Self::Create(_) => OperationKind::Create,
            Self::Delete { .. } => OperationKind::Delete,
            Self::Update { .. } | Self::Color { .. } | Self::Move { .. } => OperationKind::Update,
        }
    }
}

impl Job<'_> {
    /// Whether a journaled operation with this job's id is this change: the same account,
    /// calendar and kind of write, and for a move the same destination. An id that was used for
    /// another change must not answer with that change's outcome.
    fn matches(&self, stored: &Operation, stored_destination: Option<&str>) -> bool {
        let destination = match &self.action {
            Action::Move {
                destination_calendar_id,
                ..
            } => Some(*destination_calendar_id),
            _ => None,
        };

        stored.account_id == self.account_id
            && stored.calendar_id == self.calendar_id
            && stored.kind == self.action.kind()
            && stored_destination == destination
    }
}

impl<'a> From<&'a WriteRequest> for Job<'a> {
    fn from(request: &'a WriteRequest) -> Self {
        Self {
            account_id: &request.account_id,
            calendar_id: &request.calendar_id,
            operation_id: &request.operation_id,
            extras: &NO_EXTRAS,
            action: match &request.change {
                Change::Create(event) => Action::Create(event),
                Change::Update {
                    event,
                    expected_revision,
                } => Action::Update {
                    event,
                    expected_revision: *expected_revision,
                },
                Change::Delete {
                    event_id,
                    expected_revision,
                } => Action::Delete {
                    event_id,
                    expected_revision: *expected_revision,
                },
            },
        }
    }
}

impl<'a> From<&'a EventColorRequest> for Job<'a> {
    fn from(request: &'a EventColorRequest) -> Self {
        Self {
            account_id: &request.account_id,
            calendar_id: &request.calendar_id,
            operation_id: &request.operation_id,
            extras: &NO_EXTRAS,
            action: Action::Color {
                event_id: &request.event_id,
                color_id: request.color_id.as_deref(),
                expected_revision: request.expected_revision,
            },
        }
    }
}

impl<'a> From<&'a MoveRequest> for Job<'a> {
    fn from(request: &'a MoveRequest) -> Self {
        Self {
            account_id: &request.account_id,
            calendar_id: &request.calendar_id,
            operation_id: &request.operation_id,
            extras: &NO_EXTRAS,
            action: Action::Move {
                event_id: &request.event_id,
                destination_calendar_id: &request.destination_calendar_id,
                expected_revision: request.expected_revision,
                send_updates: request.send_updates,
            },
        }
    }
}

/// What a request resolved to before anything is sent.
struct Plan {
    calendar: Calendar,
    /// The calendar a move goes to.
    destination: Option<Calendar>,
    kind: OperationKind,
    event_id: String,
    etag: String,
    /// Guests get Google's update notice. False for an update that leaves everything they see as
    /// it is (a reminders-only edit): their reminders are their own, so it is not news to them.
    notify_guests: bool,
    /// The whole series is edited: `event_id` is its master, which is read first and must still be
    /// the version the user saw (`seen_master_etag`). The patch carries only the text fields the
    /// user changed on the occurrence, never what the occurrence has and the master lacks.
    series: Option<SeriesPatch>,
    /// The master's `etag` as the user saw it (the stored series record); empty when never read.
    seen_master_etag: String,
    /// The guests the cache holds, to keep their answers when the list is written back.
    current_attendees: Vec<brief_model::Attendee>,
}

/// What a request that went through produced.
enum Sent {
    Upsert(Box<GoogleEvent>),
    Deleted,
    Moved(Box<GoogleEvent>),
}

impl Syncer {
    /// Runs one write to its outcome. `refresh_token` reads the account's token from the vault.
    pub fn write(
        &mut self,
        store: &mut Store,
        request: &WriteRequest,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        self.run(store, &Job::from(request), &refresh_token)
            .map(|outcome| outcome.written)
    }

    /// [`Syncer::write`] for a create or an update that also sets the event's reminders:
    /// `Some(UseCalendarDefaults)` follows the calendar again, `Some(Custom(list))` is the event's
    /// own list (empty: none), `None` changes nothing. The limits Google enforces are checked
    /// first and refused as [`WriteError::Invalid`] with nothing sent or journaled. A delete
    /// ignores them.
    pub fn write_with_reminders(
        &mut self,
        store: &mut Store,
        request: &WriteRequest,
        reminders: Option<&EventReminders>,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        let extras = EventExtras {
            reminders: reminders.cloned(),
            ..EventExtras::default()
        };

        self.write_edit(store, request, &extras, refresh_token)
            .map(|outcome| outcome.written)
    }

    /// [`Syncer::write`] for a create or an update that also carries the [`EventExtras`]. Every
    /// limit that can be checked without Google is checked first and refused as
    /// [`WriteError::Invalid`], with nothing sent or journaled. A delete ignores the extras.
    pub fn write_edit(
        &mut self,
        store: &mut Store,
        request: &WriteRequest,
        extras: &EventExtras,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<EditOutcome, WriteError> {
        let job = Job {
            extras,
            ..Job::from(request)
        };

        self.run(store, &job, &refresh_token)
    }

    /// Moves an event to another calendar of its account. The outcome is a [`WriteError`] like any
    /// event write; the event is removed from the source calendar and added to the destination
    /// only once Google confirmed the move (or the next sync found it there).
    pub fn move_event(
        &mut self,
        store: &mut Store,
        request: &MoveRequest,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        self.run(store, &Job::from(request), &refresh_token)
            .map(|outcome| outcome.written)
    }

    /// Reads the series master of the occurrence `event_id` and keeps its rule (the `series`
    /// table), so the snapshot can say how the event repeats. Nothing is written to Google.
    pub fn read_series(
        &mut self,
        store: &mut Store,
        account_id: &str,
        calendar_id: &str,
        event_id: &str,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<(), Error> {
        let zone = store.zone()?.unwrap_or(Tz::UTC);
        self.google.set_display_zone(zone);
        let Some(series_id) = store
            .event(account_id, calendar_id, event_id)?
            .and_then(|cached| cached.google.recurring_event_id)
        else {
            return Ok(());
        };
        let calendar = store
            .calendars(account_id)?
            .into_iter()
            .find(|calendar| calendar.id == calendar_id)
            .ok_or(Error::Google(brief_google::Error::NotFound))?;
        let access_token = self.access_token(account_id, &refresh_token)?;
        let master = self
            .google
            .get_event(
                &access_token,
                &calendar,
                &event_id_for(calendar_id, &series_id),
            )?
            .filter(|master| master.details.is_series_master())
            .ok_or(Error::Google(brief_google::Error::NotFound))?;
        store.save_series(
            account_id,
            calendar_id,
            &series_id,
            &series_record(&master, zone),
        )?;

        Ok(())
    }

    /// Sets or clears an event's own colour. The outcome is a [`WriteError`] like any event write:
    /// `Unknown` stays pending in the journal until the next sync reads the event back.
    pub fn set_event_color(
        &mut self,
        store: &mut Store,
        request: &EventColorRequest,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        self.run(store, &Job::from(request), &refresh_token)
            .map(|outcome| outcome.written)
    }

    fn run(
        &mut self,
        store: &mut Store,
        job: &Job,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<EditOutcome, WriteError> {
        let result = self.write_inner(store, job, refresh_token);
        tracing::info!(
            action = "event_write",
            operation_id = %job.operation_id,
            account_id = %job.account_id,
            outcome = result.as_ref().map_or_else(|error| error.to_string(), |_| "applied".into())
        );

        result
    }

    fn write_inner(
        &mut self,
        store: &mut Store,
        job: &Job,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<EditOutcome, WriteError> {
        // Writes use the zone the cached rows were built in, not a newer system zone that no sync has applied yet.
        let display_zone = store.zone()?.unwrap_or(Tz::UTC);
        self.google.set_display_zone(display_zone);
        // A repeated operation id answers from the journal; it never reaches the checks below,
        // which would call an already applied update stale.
        if let Some(existing) = store.operation(job.operation_id)? {
            if !job.matches(
                &existing,
                store.move_destination(job.operation_id)?.as_deref(),
            ) {
                return Err(WriteError::Invalid(
                    "That operation id already belongs to another change. Start the change again."
                        .into(),
                ));
            }

            return self
                .resume(store, &existing, refresh_token)
                .map(|written| EditOutcome {
                    written,
                    resync: false,
                });
        }

        let plan = plan(store, job)?;
        let record = Operation {
            operation_id: job.operation_id.to_owned(),
            account_id: job.account_id.to_owned(),
            calendar_id: job.calendar_id.to_owned(),
            event_id: plan.event_id.clone(),
            kind: plan.kind,
            state: OperationState::Pending,
        };
        // A move's destination is journaled with the row, so no crash can leave a move that
        // nothing can settle.
        let operation = match &job.action {
            Action::Move {
                destination_calendar_id,
                ..
            } => store.begin_move_operation(&record, destination_calendar_id)?,
            _ => store.begin_operation(&record)?,
        };

        // Nothing has been sent yet, so failing here is a certain failure.
        let access_token = match self.access_token(job.account_id, refresh_token) {
            Ok(token) => token,
            Err(error) => {
                store.finish_operation(&operation, OperationState::Failed, None)?;
                return Err(error.into());
            }
        };
        let master = if plan.series.is_some() {
            match self.read_master(&access_token, &plan) {
                Ok(master) => Some(master),
                Err(error) => {
                    store.finish_operation(&operation, OperationState::Failed, None)?;
                    return Err(error);
                }
            }
        } else {
            None
        };
        if let Some(master) = master.as_ref().filter(|master| {
            master.etag != plan.seen_master_etag || plan.seen_master_etag.is_empty()
        }) {
            // The series changed in Google since the user looked at it (or was never read): keep
            // the rule as it is now, refresh the occurrences on the next sync, and send nothing.
            let mut finishing = Finishing::default();
            finishing.series_of(job.calendar_id, master, display_zone);
            finishing.finish(store, &operation, OperationState::Failed)?;

            return Err(WriteError::Stale);
        }
        let etag = master
            .as_ref()
            .map_or(plan.etag.as_str(), |master| master.etag.as_str());
        let sent = self.send(
            job,
            &plan,
            master.as_ref(),
            &Sending {
                access_token: &access_token,
                operation_id: &operation.operation_id,
                etag,
                display_zone,
            },
        );

        match sent {
            Ok(sent) => {
                // Google has the change. From here on no failure may be reported as one: a
                // storage error leaves the journal open (the next sync settles it by reading the
                // event back) and the caller is told the outcome is unknown, so nothing retries it.
                finish_applied(store, job, &plan, &operation, sent, display_zone).map_err(|error| {
                    tracing::warn!(action = "write_finish_failed", operation_id = %job.operation_id, %error);

                    WriteError::Unknown
                })
            }
            Err(brief_google::Error::PreconditionFailed) => {
                // Load the newer version so the user sees what they would have overwritten.
                let current = self
                    .google
                    .get_event(&access_token, &plan.calendar, &operation.event_id)
                    .ok();
                let mut finishing = Finishing::default();
                if let Some(current) = current {
                    finishing.read(job.calendar_id, current, &operation.event_id, display_zone);
                }
                finishing.finish(store, &operation, OperationState::Failed)?;

                Err(WriteError::Stale)
            }
            Err(
                brief_google::Error::Unreachable
                | brief_google::Error::ServerUnavailable
                | brief_google::Error::InvalidResponse,
            ) => {
                // The journal row is still open (pending) if this cannot be recorded, which says
                // the same thing: the outcome is not known.
                if let Err(error) =
                    store.finish_operation(&operation, OperationState::Uncertain, None)
                {
                    tracing::warn!(action = "write_uncertain_unrecorded", operation_id = %job.operation_id, %error);
                }

                Err(WriteError::Unknown)
            }
            Err(error) => {
                let error = Error::Google(error);
                self.forget_token_after(job.account_id, &error);
                store.finish_operation(&operation, OperationState::Failed, None)?;

                Err(error.into())
            }
        }
    }

    /// The series master of the event a whole-series edit changes, with its current `etag`. Nothing
    /// has been written yet, so a failure here is a certain one.
    fn read_master(&self, access_token: &str, plan: &Plan) -> Result<GoogleEvent, WriteError> {
        self.google
            .get_event(access_token, &plan.calendar, &plan.event_id)
            .map_err(Error::Google)?
            .filter(|master| master.details.is_series_master())
            .ok_or_else(|| Error::Google(brief_google::Error::NotFound).into())
    }

    /// Sends the one request a job is.
    fn send(
        &self,
        job: &Job,
        plan: &Plan,
        master: Option<&GoogleEvent>,
        sending: &Sending,
    ) -> Result<Sent, brief_google::Error> {
        let Sending {
            access_token,
            operation_id,
            etag,
            display_zone,
        } = *sending;
        let extras = job.extras;
        let send_updates = extras.send_updates.unwrap_or(if plan.notify_guests {
            SendUpdates::All
        } else {
            SendUpdates::None
        });
        let guests = extras.attendees.as_ref().and_then(|wanted| match master {
            // A whole-series edit changes the master's guests by what the user changed on the
            // occurrence, and sends none when nothing changed there.
            Some(master) => {
                series_attendees(&plan.current_attendees, &master.details.attendees, wanted)
            }
            None => Some(merged_attendees(&plan.current_attendees, wanted)),
        });
        let lines = |event: &CalendarEvent| {
            extras
                .repeat
                .as_ref()
                .map(|repeat| recurrence_for(repeat, master, event, display_zone))
        };
        match &job.action {
            Action::Create(event) => {
                let lines = lines(event);

                self.google
                    .create_event(
                        access_token,
                        &plan.calendar,
                        event,
                        &event_parts(
                            extras,
                            guests.as_deref(),
                            lines.as_ref(),
                            send_updates,
                            None,
                        ),
                        operation_id,
                    )
                    .map(|created| Sent::Upsert(Box::new(created)))
            }
            Action::Update { event, .. } => {
                // A whole-series edit goes to the master, under the master's id.
                let target = CalendarEvent {
                    event_id: plan.event_id.clone(),
                    ..(*event).clone()
                };
                let lines = lines(master.map_or(&target, |master| &master.event));

                self.google
                    .update_event(
                        access_token,
                        &plan.calendar,
                        &target,
                        &event_parts(
                            extras,
                            guests.as_deref(),
                            lines.as_ref(),
                            send_updates,
                            plan.series,
                        ),
                        etag,
                        operation_id,
                    )
                    .map(|updated| Sent::Upsert(Box::new(updated)))
            }
            Action::Color { color_id, .. } => self
                .google
                .set_event_color(
                    access_token,
                    &plan.calendar,
                    &plan.event_id,
                    *color_id,
                    etag,
                    operation_id,
                )
                .map(|updated| Sent::Upsert(Box::new(updated))),
            Action::Delete { .. } => self
                .google
                .delete_event(access_token, &plan.calendar, &plan.event_id, Some(etag))
                .map(|()| Sent::Deleted),
            Action::Move { send_updates, .. } => {
                let destination = plan
                    .destination
                    .as_ref()
                    .ok_or(brief_google::Error::NotFound)?;

                self.google
                    .move_event(
                        access_token,
                        &plan.calendar,
                        &plan.event_id,
                        destination,
                        *send_updates,
                    )
                    .map(|moved| Sent::Moved(Box::new(moved)))
            }
        }
    }

    /// A repeated `operation_id`: answer from the journal, and settle what is still open.
    fn resume(
        &mut self,
        store: &mut Store,
        operation: &Operation,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        let state = match operation.state {
            // Whatever stops the settling (Google or the store), the outcome stays unknown.
            OperationState::Pending | OperationState::Uncertain => self
                .settle(store, operation, refresh_token)
                .map_err(|_| WriteError::Unknown)?,
            settled => settled,
        };

        match state {
            OperationState::Applied => Ok(Written {
                event_id: match store.move_destination(&operation.operation_id)? {
                    Some(destination) => moved_event_id(&operation.event_id, &destination),
                    None => operation.event_id.clone(),
                },
            }),
            _ => Err(WriteError::NotApplied),
        }
    }

    /// Settles every open write of `account_id` before its sync, so the sync starts from a journal
    /// without leftovers. A write that cannot be settled now stays open for the next sync.
    pub(super) fn settle_unfinished(
        &mut self,
        store: &mut Store,
        account_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<(), Error> {
        for operation in store
            .pending_operations()?
            .iter()
            .filter(|operation| operation.account_id == account_id)
        {
            let outcome = self.settle(store, operation, refresh_token);
            tracing::info!(
                action = "write_settled",
                operation_id = %operation.operation_id,
                outcome = outcome.as_ref().map_or_else(|error| error.to_string(), |state| format!("{state:?}"))
            );
        }

        Ok(())
    }

    /// Reads the event back and records whether the operation got through. Never sends the write
    /// again. `Err` means Google could not be asked; the operation is left as it was.
    fn settle(
        &mut self,
        store: &mut Store,
        operation: &Operation,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<OperationState, Error> {
        let calendars = store.calendars(&operation.account_id)?;
        let calendar = calendars
            .iter()
            .find(|calendar| calendar.id == operation.calendar_id);
        let Some(calendar) = calendar else {
            // The calendar is gone, and so is whatever the write targeted.
            store.finish_operation(operation, OperationState::Failed, None)?;
            return Ok(OperationState::Failed);
        };
        let display_zone = store.zone()?.unwrap_or(Tz::UTC);
        self.google.set_display_zone(display_zone);

        let access_token = self.access_token(&operation.account_id, refresh_token)?;
        let current = self
            .google
            .get_event(&access_token, calendar, &operation.event_id)?;
        if let Some(destination_id) = store.move_destination(&operation.operation_id)? {
            let destination = calendars
                .iter()
                .find(|calendar| calendar.id == destination_id);
            let moved = match destination {
                Some(destination) => self.google.get_event(
                    &access_token,
                    destination,
                    &moved_event_id(&operation.event_id, &destination_id),
                )?,
                None => None,
            };

            return settle_move(
                store,
                operation,
                &destination_id,
                current,
                moved,
                display_zone,
            );
        }
        let applied = match (operation.kind, &current) {
            (OperationKind::Delete, found) => found.is_none(),
            (_, Some(event)) => event.operation_id.as_deref() == Some(&operation.operation_id),
            (_, None) => false,
        };
        let mut finishing = Finishing::default();
        finishing.read(
            &operation.calendar_id,
            current,
            &operation.event_id,
            display_zone,
        );
        let state = if applied {
            OperationState::Applied
        } else {
            OperationState::Failed
        };
        finishing.finish(store, operation, state)?;

        Ok(state)
    }
}

fn event_parts<'a>(
    extras: &'a EventExtras,
    guests: Option<&'a [brief_model::Attendee]>,
    lines: Option<&'a Vec<String>>,
    send_updates: SendUpdates,
    series_patch: Option<SeriesPatch>,
) -> EventParts<'a> {
    EventParts {
        reminders: extras.reminders.as_ref(),
        attendees: guests,
        recurrence: lines.map(Vec::as_slice),
        meet: extras.meet,
        availability: extras.availability,
        visibility: extras.visibility,
        send_updates: Some(send_updates),
        series_patch,
    }
}

/// What request-time facts [`Syncer::send`] needs besides the job and the plan.
#[derive(Clone, Copy)]
struct Sending<'a> {
    access_token: &'a str,
    operation_id: &'a str,
    etag: &'a str,
    display_zone: Tz,
}

/// The id a cached event gets in `destination_calendar_id` when it moves there: the provider id
/// stays, the calendar part of the cache id changes.
fn moved_event_id(event_id: &str, destination_calendar_id: &str) -> String {
    event_id_for(destination_calendar_id, provider_id_of(event_id))
}

/// The provider id of a cache event id (`google:<calendar>:<provider id>`).
fn provider_id_of(event_id: &str) -> &str {
    event_id.rsplit_once(':').map_or(event_id, |parts| parts.1)
}

/// What the answer of a request that went through changes in the cache, and the journal entry
/// closing as applied, in one transaction. Any error is the caller's to report as an unknown
/// outcome: Google has the change, this cache does not know it yet.
fn finish_applied(
    store: &mut Store,
    job: &Job,
    plan: &Plan,
    operation: &Operation,
    sent: Sent,
    display_zone: Tz,
) -> Result<EditOutcome, Error> {
    let mut event_id = operation.event_id.clone();
    let mut resync = false;
    let mut finishing = Finishing::default();
    match sent {
        Sent::Deleted => finishing.change(
            job.calendar_id,
            EventChange::Deleted {
                event_id: plan.event_id.clone(),
            },
        ),
        Sent::Upsert(google) => {
            resync = finishing.event(job.calendar_id, *google, display_zone);
        }
        Sent::Moved(moved) => {
            event_id = moved.event.event_id.clone();
            finishing.change(
                job.calendar_id,
                EventChange::Deleted {
                    event_id: plan.event_id.clone(),
                },
            );
            finishing.change(
                plan.destination
                    .as_ref()
                    .map_or(job.calendar_id, |destination| destination.id.as_str()),
                EventChange::Upsert(moved),
            );
        }
    }
    finishing.finish(store, operation, OperationState::Applied)?;

    Ok(EditOutcome {
        written: Written { event_id },
        resync,
    })
}

/// Records how a move ended from what both calendars hold. Found only in the destination: it
/// went through. Still in the source: it did not. In neither: it is gone, so the source copy goes.
fn settle_move(
    store: &mut Store,
    operation: &Operation,
    destination_calendar_id: &str,
    at_source: Option<GoogleEvent>,
    at_destination: Option<GoogleEvent>,
    display_zone: Tz,
) -> Result<OperationState, Error> {
    let source = operation.calendar_id.as_str();
    let mut finishing = Finishing::default();
    let removed_from_source = || EventChange::Deleted {
        event_id: operation.event_id.clone(),
    };
    let state = match (at_source, at_destination) {
        (None, Some(moved)) => {
            finishing.change(source, removed_from_source());
            finishing.change(
                destination_calendar_id,
                EventChange::Upsert(Box::new(moved)),
            );

            OperationState::Applied
        }
        (Some(still_there), _) => {
            finishing.event(source, still_there, display_zone);

            OperationState::Failed
        }
        (None, None) => {
            finishing.change(source, removed_from_source());

            OperationState::Failed
        }
    };
    finishing.finish(store, operation, state)?;

    Ok(state)
}

/// Checks that need no network: role, event type, scope, staleness against the cache.
fn plan(store: &Store, job: &Job) -> Result<Plan, WriteError> {
    let calendars = store.calendars(job.account_id)?;
    let calendar = calendars
        .iter()
        .find(|calendar| calendar.id == job.calendar_id)
        .cloned()
        .ok_or(Error::Google(brief_google::Error::NotFound))?;
    if !calendar.writable() {
        return Err(WriteError::ReadOnly);
    }
    let extras = job.extras;
    let mut destination = None;
    let mut series = None;
    let mut seen_master_etag = String::new();
    let mut current_attendees = Vec::new();

    let (kind, event_id, etag, notify_guests) = match &job.action {
        Action::Create(event) => {
            event.validate().map_err(WriteError::Invalid)?;
            validate_extras(extras, event, None)?;
            let event_id = created_event_id(&calendar, &event.event_id).map_err(Error::Google)?;

            (OperationKind::Create, event_id, String::new(), true)
        }
        Action::Update {
            event,
            expected_revision,
        } => {
            event.validate().map_err(WriteError::Invalid)?;
            let cached = current_event(store, job, &event.event_id, *expected_revision)?;
            validate_extras(extras, event, Some(&cached.google))?;
            let notify_guests = changes_what_guests_see(&cached.google.event, event)
                || extras.changes_what_guests_see(Some(&cached.google));
            current_attendees = cached.google.details.attendees.clone();
            // A whole-series edit is made on the master; the occurrence only says which series.
            let target = match (extras.scope, &cached.google.recurring_event_id) {
                (EditScope::AllInSeries, Some(series_id)) => {
                    let held = &cached.google.event;
                    series = Some(SeriesPatch {
                        title: held.title != event.title,
                        description: held.description != event.description,
                        location: held.location != event.location,
                    });
                    seen_master_etag = store
                        .series_etag(job.account_id, job.calendar_id, series_id)?
                        .unwrap_or_default();
                    event_id_for(job.calendar_id, series_id)
                }
                _ => event.event_id.clone(),
            };

            (
                OperationKind::Update,
                target,
                cached.google.etag,
                notify_guests,
            )
        }
        Action::Color {
            event_id,
            color_id,
            expected_revision,
        } => {
            if color_id.is_some_and(|color_id| brief_model::event_color(color_id).is_none()) {
                return Err(WriteError::Invalid(
                    "Choose one of the event colours Google offers.".into(),
                ));
            }
            let etag = current_event(store, job, event_id, *expected_revision)?
                .google
                .etag;

            // A colour is not a change to the meeting; `set_event_color` never notifies.
            (OperationKind::Update, (*event_id).to_owned(), etag, false)
        }
        Action::Delete {
            event_id,
            expected_revision,
        } => {
            let etag = current_event(store, job, event_id, *expected_revision)?
                .google
                .etag;

            (OperationKind::Delete, (*event_id).to_owned(), etag, true)
        }
        Action::Move {
            event_id,
            destination_calendar_id,
            expected_revision,
            ..
        } => {
            let found = calendars
                .iter()
                .find(|calendar| calendar.id == *destination_calendar_id)
                .ok_or_else(|| {
                    WriteError::Invalid(
                        "An event can only move to a calendar of the same Google account.".into(),
                    )
                })?;
            if *destination_calendar_id == job.calendar_id {
                return Err(WriteError::Invalid(
                    "The event is already in that calendar.".into(),
                ));
            }
            if !found.writable() {
                return Err(WriteError::ReadOnly);
            }
            let cached = current_event(store, job, event_id, *expected_revision)?;
            if cached.google.recurring_event_id.is_some() {
                return Err(WriteError::Invalid(
                    "An occurrence of a repeating event cannot move to another calendar.".into(),
                ));
            }
            // Moving changes the organizer, which only the organizer can do (assumed from Google's
            // description of `events.move`, not checked against a real account).
            if !cached.google.details.organizer_is_self
                && cached.google.details.organizer_email.is_some()
            {
                return Err(WriteError::Invalid(
                    "Only the organizer can move an event to another calendar.".into(),
                ));
            }
            destination = Some(found.clone());

            (
                OperationKind::Update,
                (*event_id).to_owned(),
                cached.google.etag,
                true,
            )
        }
    };

    Ok(Plan {
        calendar,
        destination,
        kind,
        event_id,
        etag,
        notify_guests,
        series,
        seen_master_etag,
        current_attendees,
    })
}

/// Whether `wanted` differs from the cached event in anything guests see: what, when, where or
/// the time zone it is shown in. Reminders and colour are the user's own and are not compared.
fn changes_what_guests_see(cached: &CalendarEvent, wanted: &CalendarEvent) -> bool {
    cached.title != wanted.title
        || cached.start != wanted.start
        || cached.end != wanted.end
        || cached.all_day != wanted.all_day
        || cached.timezone != wanted.timezone
        || cached.location != wanted.location
        || cached.description != wanted.description
}

/// The cached event the user may change, or the reason they may not.
fn current_event(
    store: &Store,
    job: &Job,
    event_id: &str,
    expected_revision: i64,
) -> Result<CachedEvent, WriteError> {
    let Some(cached) = store.event(job.account_id, job.calendar_id, event_id)? else {
        // Expanded reads never contain a series itself, only its instances.
        let is_series =
            store.has_instances_of(job.account_id, job.calendar_id, provider_id_of(event_id))?;

        return Err(if is_series {
            WriteError::SeriesEdit
        } else {
            Error::Google(brief_google::Error::NotFound).into()
        });
    };
    if cached.google.event.read_only {
        return Err(WriteError::ReadOnly);
    }
    if cached.google.event.revision != expected_revision {
        return Err(WriteError::Stale);
    }

    Ok(cached)
}

#[cfg(test)]
mod tests;
