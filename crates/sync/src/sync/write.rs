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
//! deleted on its own). Whole-series edits are rejected with [`WriteError::SeriesEdit`].
//!
//! Reminders ride on a create or an update (`Syncer::write_with_reminders`): the same journal, the
//! same request and the same settling, so they are never a second write that could fail alone.
//!
//! An event's own colour is an update like any other (`Syncer::set_event_color`): same journal,
//! same `If-Match`, same settling. A calendar's colour is not an event write and is in `color.rs`.

use super::Syncer;
use crate::{CachedEvent, Error, Operation, OperationKind, OperationState, Store};
use brief_calendar::CalendarEvent;
use brief_google::{Calendar, EventChange, GoogleEvent, created_event_id};
use brief_model::EventReminders;
use chrono_tz::Tz;
use std::fmt;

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

/// A confirmed write. For a create, `event_id` is the id the event has in the cache.
#[derive(Debug, PartialEq, Eq)]
pub struct Written {
    pub event_id: String,
}

#[derive(Debug)]
pub enum WriteError {
    /// The calendar role or the event type forbids it. Nothing was sent or journaled.
    ReadOnly,
    /// A whole recurring series; only single events and single occurrences are supported.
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
                "Editing a whole recurring series is not supported. Edit a single occurrence.",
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
    /// Sent with a create or an update; `None` leaves them as they are (or the calendar's defaults).
    reminders: Option<&'a EventReminders>,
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
}

impl<'a> From<&'a WriteRequest> for Job<'a> {
    fn from(request: &'a WriteRequest) -> Self {
        Self {
            account_id: &request.account_id,
            calendar_id: &request.calendar_id,
            operation_id: &request.operation_id,
            reminders: None,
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
            reminders: None,
            action: Action::Color {
                event_id: &request.event_id,
                color_id: request.color_id.as_deref(),
                expected_revision: request.expected_revision,
            },
        }
    }
}

/// What a request resolved to before anything is sent.
struct Plan {
    calendar: Calendar,
    kind: OperationKind,
    event_id: String,
    etag: String,
    /// Guests get Google's update notice. False for an update that leaves everything they see as
    /// it is (a reminders-only edit): their reminders are their own, so it is not news to them.
    notify_guests: bool,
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
        let job = Job {
            reminders,
            ..Job::from(request)
        };

        self.run(store, &job, &refresh_token)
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
    }

    fn run(
        &mut self,
        store: &mut Store,
        job: &Job,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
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
    ) -> Result<Written, WriteError> {
        // Writes use the zone the cached rows were built in, not a newer system zone that no sync has applied yet.
        self.google
            .set_display_zone(store.zone()?.unwrap_or(Tz::UTC));
        // A repeated operation id answers from the journal; it never reaches the checks below,
        // which would call an already applied update stale.
        if let Some(existing) = store.operation(job.operation_id)? {
            return self.resume(store, &existing, refresh_token);
        }

        let plan = plan(store, job)?;
        let operation = store.begin_operation(&Operation {
            operation_id: job.operation_id.to_owned(),
            account_id: job.account_id.to_owned(),
            calendar_id: job.calendar_id.to_owned(),
            event_id: plan.event_id.clone(),
            kind: plan.kind,
            state: OperationState::Pending,
        })?;

        // Nothing has been sent yet, so failing here is a certain failure.
        let access_token = match self.access_token(job.account_id, refresh_token) {
            Ok(token) => token,
            Err(error) => {
                store.finish_operation(&operation, OperationState::Failed, None)?;
                return Err(error.into());
            }
        };
        let sent = match &job.action {
            Action::Create(event) => self
                .google
                .create_event(
                    &access_token,
                    &plan.calendar,
                    event,
                    job.reminders,
                    &operation.operation_id,
                )
                .map(|created| EventChange::Upsert(Box::new(created))),
            Action::Update { event, .. } => self
                .google
                .update_event(
                    &access_token,
                    &plan.calendar,
                    event,
                    job.reminders,
                    &plan.etag,
                    &operation.operation_id,
                    plan.notify_guests,
                )
                .map(|updated| EventChange::Upsert(Box::new(updated))),
            Action::Color { color_id, .. } => self
                .google
                .set_event_color(
                    &access_token,
                    &plan.calendar,
                    &plan.event_id,
                    *color_id,
                    &plan.etag,
                    &operation.operation_id,
                )
                .map(|updated| EventChange::Upsert(Box::new(updated))),
            Action::Delete { .. } => self
                .google
                .delete_event(
                    &access_token,
                    &plan.calendar,
                    &plan.event_id,
                    Some(&plan.etag),
                )
                .map(|()| EventChange::Deleted {
                    event_id: plan.event_id.clone(),
                }),
        };

        match sent {
            Ok(change) => {
                store.finish_operation(&operation, OperationState::Applied, Some(&change))?;

                Ok(Written {
                    event_id: operation.event_id,
                })
            }
            Err(brief_google::Error::PreconditionFailed) => {
                // Load the newer version so the user sees what they would have overwritten.
                let current = self
                    .google
                    .get_event(&access_token, &plan.calendar, &operation.event_id)
                    .ok()
                    .map(|current| cache_change(current, &operation.event_id));
                store.finish_operation(&operation, OperationState::Failed, current.as_ref())?;

                Err(WriteError::Stale)
            }
            Err(
                brief_google::Error::Unreachable
                | brief_google::Error::ServerUnavailable
                | brief_google::Error::InvalidResponse,
            ) => {
                store.finish_operation(&operation, OperationState::Uncertain, None)?;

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

    /// A repeated `operation_id`: answer from the journal, and settle what is still open.
    fn resume(
        &mut self,
        store: &mut Store,
        operation: &Operation,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<Written, WriteError> {
        let state = match operation.state {
            OperationState::Pending | OperationState::Uncertain => self
                .settle(store, operation, refresh_token)
                .map_err(|error| match error {
                    Error::Storage(_) => WriteError::Failed(error),
                    _ => WriteError::Unknown,
                })?,
            settled => settled,
        };

        match state {
            OperationState::Applied => Ok(Written {
                event_id: operation.event_id.clone(),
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
        let calendar = store
            .calendars(&operation.account_id)?
            .into_iter()
            .find(|calendar| calendar.id == operation.calendar_id);
        let Some(calendar) = calendar else {
            // The calendar is gone, and so is whatever the write targeted.
            store.finish_operation(operation, OperationState::Failed, None)?;
            return Ok(OperationState::Failed);
        };

        let access_token = self.access_token(&operation.account_id, refresh_token)?;
        let current = self
            .google
            .get_event(&access_token, &calendar, &operation.event_id)?;
        let applied = match (operation.kind, &current) {
            (OperationKind::Delete, found) => found.is_none(),
            (_, Some(event)) => event.operation_id.as_deref() == Some(&operation.operation_id),
            (_, None) => false,
        };
        let cache = cache_change(current, &operation.event_id);
        let state = if applied {
            OperationState::Applied
        } else {
            OperationState::Failed
        };
        store.finish_operation(operation, state, Some(&cache))?;

        Ok(state)
    }
}

/// A read result in the form the cache stores: Google no longer having the event deletes it.
fn cache_change(current: Option<GoogleEvent>, event_id: &str) -> EventChange {
    current.map_or_else(
        || EventChange::Deleted {
            event_id: event_id.to_owned(),
        },
        |event| EventChange::Upsert(Box::new(event)),
    )
}

/// Checks that need no network: role, event type, scope, staleness against the cache.
fn plan(store: &Store, job: &Job) -> Result<Plan, WriteError> {
    let calendar = store
        .calendars(job.account_id)?
        .into_iter()
        .find(|calendar| calendar.id == job.calendar_id)
        .ok_or(Error::Google(brief_google::Error::NotFound))?;
    if !calendar.writable() {
        return Err(WriteError::ReadOnly);
    }

    let (kind, event_id, etag, notify_guests) = match &job.action {
        Action::Create(event) => {
            event.validate().map_err(WriteError::Invalid)?;
            validate_reminders(job)?;
            let event_id = created_event_id(&calendar, &event.event_id).map_err(Error::Google)?;

            (OperationKind::Create, event_id, String::new(), true)
        }
        Action::Update {
            event,
            expected_revision,
        } => {
            event.validate().map_err(WriteError::Invalid)?;
            validate_reminders(job)?;
            let cached = current_event(store, job, &event.event_id, *expected_revision)?;
            let notify_guests = changes_what_guests_see(&cached.google.event, event);

            (
                OperationKind::Update,
                event.event_id.clone(),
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
    };

    Ok(Plan {
        calendar,
        kind,
        event_id,
        etag,
        notify_guests,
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

fn validate_reminders(job: &Job) -> Result<(), WriteError> {
    job.reminders
        .map_or(Ok(()), EventReminders::validate)
        .map_err(WriteError::Invalid)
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
        let provider_id = event_id.rsplit_once(':').map_or(event_id, |parts| parts.1);
        let is_series = store.has_instances_of(job.account_id, job.calendar_id, provider_id)?;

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
