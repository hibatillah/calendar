//! The parts of an event write that need no network: the extra fields a save can carry, their
//! checks against the cached event, the repeat rule as `recurrence` lines, and how a series master
//! is kept (as a rule record, never as a cached event).

use super::{WriteError, provider_id_of};
use crate::{Error, Operation, OperationState, SeriesRecord, Store, store::SeriesUpdate};
use brief_calendar::{
    CalendarEvent,
    recurrence::{Anchor, Recurrence, Repeat, recurrence_lines},
};
use brief_google::{EventChange, GoogleEvent};
use brief_model::{
    Attendee, Availability, EditScope, EventReminders, MAX_STORED_ATTENDEES, MeetChange,
    SendUpdates, Visibility, diff_attendees, is_plausible_email,
};
use chrono_tz::Tz;

/// What a create or an update sends beyond the event's title, time, place and description. Every
/// part is optional: `None` leaves it as it is on Google (a create: as the calendar defaults).
#[derive(Clone, Debug, Default)]
pub struct EventExtras {
    /// `Some(UseCalendarDefaults)` follows the calendar again, `Some(Custom(list))` is the
    /// event's own list (empty: none).
    pub reminders: Option<EventReminders>,
    /// The complete wanted guest list. Guests already on the event keep their answers; new ones
    /// are invited and missing ones removed. An event whose guest list Brief could not read in
    /// full (`EventDetails::attendees_omitted`) refuses it.
    pub attendees: Option<Vec<Attendee>>,
    /// A new repeat rule. On an occurrence of a series it needs [`EditScope::AllInSeries`]; on a
    /// single event it makes the event repeat. Removing a repeat is not supported.
    pub repeat: Option<Repeat>,
    pub meet: Option<MeetChange>,
    pub availability: Option<Availability>,
    pub visibility: Option<Visibility>,
    /// Who Google tells about this save. `None` keeps the plain write behaviour: everyone when
    /// something guests see changed, nobody otherwise.
    pub send_updates: Option<SendUpdates>,
    pub scope: EditScope,
}

pub(super) static NO_EXTRAS: EventExtras = EventExtras {
    reminders: None,
    attendees: None,
    repeat: None,
    meet: None,
    availability: None,
    visibility: None,
    send_updates: None,
    scope: EditScope::ThisEvent,
};

impl EventExtras {
    /// Something the guests see besides the plain fields: the guest list, a video call, a repeat.
    pub(super) fn changes_what_guests_see(&self, cached: Option<&GoogleEvent>) -> bool {
        let current = cached.map_or(&[][..], |cached| cached.details.attendees.as_slice());

        self.repeat.is_some()
            || self.meet.is_some()
            || self
                .attendees
                .as_ref()
                .is_some_and(|wanted| !diff_attendees(current, wanted).is_empty())
    }
}

fn invalid(message: &str) -> WriteError {
    WriteError::Invalid(message.into())
}

/// The checks of every extra against the event as the cache has it (`None` for a create).
pub(super) fn validate_extras(
    extras: &EventExtras,
    event: &CalendarEvent,
    cached: Option<&GoogleEvent>,
) -> Result<(), WriteError> {
    extras
        .reminders
        .as_ref()
        .map_or(Ok(()), EventReminders::validate)
        .map_err(WriteError::Invalid)?;
    if let Some(repeat) = &extras.repeat {
        repeat.validate().map_err(WriteError::Invalid)?;
    }
    if let Some(wanted) = &extras.attendees {
        validate_attendees(wanted, cached)?;
    }
    let details = cached.map(|cached| &cached.details);
    match extras.meet {
        Some(MeetChange::Add)
            if details.is_some_and(|details| {
                details.meet_link.is_some()
                    || details.meet_pending
                    || details.other_conference.is_some()
            }) =>
        {
            return Err(invalid("This event already has a video call."));
        }
        Some(MeetChange::Remove) if details.is_none_or(|details| details.meet_link.is_none()) => {
            return Err(invalid("This event has no Google Meet to remove."));
        }
        _ => {}
    }
    if extras.scope == EditScope::AllInSeries {
        let in_series = cached.is_some_and(|cached| cached.recurring_event_id.is_some());
        if !in_series {
            return Err(invalid("This event is not part of a repeating series."));
        }
        let unchanged = cached.is_some_and(|cached| {
            let held = &cached.event;
            held.start == event.start
                && held.end == event.end
                && held.all_day == event.all_day
                && held.timezone == event.timezone
        });
        if !unchanged {
            return Err(invalid(
                "The time of a whole series cannot be changed here. Change the occurrences one by one, or only the other details.",
            ));
        }
    } else if extras.repeat.is_some()
        && cached.is_some_and(|cached| cached.recurring_event_id.is_some())
    {
        return Err(invalid(
            "This event is one occurrence of a series. Change the repeat for all events in the series.",
        ));
    }

    Ok(())
}

fn validate_attendees(wanted: &[Attendee], cached: Option<&GoogleEvent>) -> Result<(), WriteError> {
    if wanted.len() > MAX_STORED_ATTENDEES {
        return Err(WriteError::Invalid(format!(
            "Brief edits up to {MAX_STORED_ATTENDEES} guests per event."
        )));
    }
    if wanted
        .iter()
        .any(|attendee| !is_plausible_email(&attendee.email))
    {
        return Err(invalid("A guest's email address is not valid."));
    }
    let Some(cached) = cached else {
        return Ok(());
    };
    let details = &cached.details;
    if details.attendees_omitted {
        return Err(invalid(
            "This event has more guests than Brief can edit. Change them in Google Calendar.",
        ));
    }
    if !diff_attendees(&details.attendees, wanted).is_empty()
        && !details.organizer_is_self
        && details.organizer_email.is_some()
    {
        return Err(invalid("Only the organizer can add or remove guests."));
    }

    Ok(())
}

/// The zone a rule of `event` runs in: its own for a timed event, the display zone for an all-day one.
pub(super) fn rule_zone(event: &CalendarEvent, display_zone: Tz) -> Tz {
    if event.all_day {
        return display_zone;
    }

    event.timezone.parse().unwrap_or(display_zone)
}

/// What to keep of a series master.
pub(super) fn series_record(master: &GoogleEvent, display_zone: Tz) -> SeriesRecord {
    let zone = rule_zone(&master.event, display_zone);

    SeriesRecord {
        recurrence: master.details.recurrence.clone(),
        start_date: master.event.start.with_timezone(&zone).date_naive(),
        timezone: zone.name().to_owned(),
        etag: master.etag.clone(),
    }
}

/// The `recurrence` lines that apply `repeat`: on a series master its `EXDATE`/`RDATE` lines are
/// kept, on any other event the rule stands alone.
pub(super) fn recurrence_for(
    repeat: &Repeat,
    master: Option<&GoogleEvent>,
    event: &CalendarEvent,
    display_zone: Tz,
) -> Vec<String> {
    match master {
        Some(master) => {
            let record = series_record(master, display_zone);
            let zone = rule_zone(&master.event, display_zone);
            let anchor = Anchor {
                date: record.start_date,
                zone,
            };

            Recurrence::parse(&master.details.recurrence, anchor).lines_with(
                repeat,
                master.event.all_day,
                zone,
            )
        }
        None => recurrence_lines(repeat, event.all_day, rule_zone(event, display_zone)),
    }
}

/// What finishing an operation writes besides its state: the events as the cache stores them and
/// the series rules the answers carried. A series master is never an event of the cache (the
/// occurrences are): its rule is kept as a record, and its calendar's sync token is dropped so the
/// next sync reads the expanded occurrences. All of it goes into one transaction with the state
/// ([`Finishing::finish`]), so a storage error leaves the operation open and nothing half done.
#[derive(Default)]
pub(super) struct Finishing<'a> {
    changes: Vec<(&'a str, EventChange)>,
    series: Vec<(&'a str, String, SeriesRecord)>,
}

impl<'a> Finishing<'a> {
    /// A change to the cache of `calendar_id`.
    pub(super) fn change(&mut self, calendar_id: &'a str, change: EventChange) {
        self.changes.push((calendar_id, change));
    }

    /// An event as Google reported it, in the form the cache stores: a master becomes a rule.
    /// Returns whether it was a series master.
    pub(super) fn event(
        &mut self,
        calendar_id: &'a str,
        google: GoogleEvent,
        display_zone: Tz,
    ) -> bool {
        if !google.details.is_series_master() {
            self.change(calendar_id, EventChange::Upsert(Box::new(google)));

            return false;
        }
        self.series.push((
            calendar_id,
            provider_id_of(&google.event.event_id).to_owned(),
            series_record(&google, display_zone),
        ));

        true
    }

    /// A read result: Google no longer having the event deletes it.
    pub(super) fn read(
        &mut self,
        calendar_id: &'a str,
        current: Option<GoogleEvent>,
        event_id: &str,
        display_zone: Tz,
    ) {
        match current {
            None => self.change(
                calendar_id,
                EventChange::Deleted {
                    event_id: event_id.to_owned(),
                },
            ),
            Some(event) => {
                self.event(calendar_id, event, display_zone);
            }
        }
    }

    /// A series rule that is not an answer to a write: the master read before a stale write.
    pub(super) fn series_of(
        &mut self,
        calendar_id: &'a str,
        master: &GoogleEvent,
        display_zone: Tz,
    ) {
        self.series.push((
            calendar_id,
            provider_id_of(&master.event.event_id).to_owned(),
            series_record(master, display_zone),
        ));
    }

    pub(super) fn finish(
        &self,
        store: &mut Store,
        operation: &Operation,
        state: OperationState,
    ) -> Result<(), Error> {
        let series: Vec<SeriesUpdate> = self
            .series
            .iter()
            .map(|(calendar_id, series_id, record)| SeriesUpdate {
                calendar_id,
                series_id,
                record,
            })
            .collect();

        store.finish_operation_across(operation, state, &self.changes, &series)
    }
}
