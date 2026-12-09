//! Calendar REST calls: calendar list, `syncToken` event reads, and conditional event writes.

use crate::{
    Error, Google, check,
    mapping::{
        Calendar, CalendarEntry, EventChange, EventParts, GoogleEvent, RawCalendarEntry, RawEvent,
        calendar_color_body, draft_provider_id, event_body, event_color_body, local_day_start,
        map_event, provider_id,
    },
    parse,
};
use brief_calendar::CalendarEvent;
use chrono::{DateTime, SecondsFormat, Utc};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, de::DeserializeOwned};

/// Partial responses keep pages small: only the parts the app uses are downloaded.
const CALENDAR_FIELDS: &str =
    "nextPageToken,items(id,summary,primary,accessRole,backgroundColor,timeZone,defaultReminders)";
/// The same entry fields for the answer to a single-entry patch.
const CALENDAR_ENTRY_FIELDS: &str = "id,summary,primary,accessRole,backgroundColor,timeZone";
const EVENT_FIELDS: &str = "nextPageToken,nextSyncToken,items(id,etag,status,summary,description,location,start,end,updated,eventType,recurringEventId,colorId,reminders,extendedProperties/private,attendees(email,displayName,responseStatus,organizer,self,optional,resource,comment,additionalGuests),attendeesOmitted,transparency,visibility,hangoutLink,conferenceData(conferenceSolution(key(type),name),entryPoints(entryPointType,uri,label),createRequest(status(statusCode))),organizer(email,self),recurrence)";
const PAGE_SIZE: &str = "250";
/// Page size and page limit of [`Google::events_in_window`]: a window never costs more requests.
const WINDOW_PAGE_SIZE: usize = 250;
const MAX_WINDOW_PAGES: usize = 8;

pub enum EventQuery<'a> {
    /// First sync, or a resync after `Error::Gone`. The bounds apply to this request only: Google
    /// forbids `timeMin`/`timeMax` together with `syncToken`. Unbounded recurring series are
    /// expanded without limit when `time_max` is `None`, so callers should set both.
    Full {
        time_min: Option<DateTime<Utc>>,
        time_max: Option<DateTime<Utc>>,
    },
    /// Changes since the previous sync. Google forbids `timeMin`/`timeMax` here, so none is sent.
    Incremental { sync_token: &'a str },
}

/// The events of one calendar over a bounded range, read on demand without a sync token.
pub struct EventWindow {
    /// Single events and expanded instances, ordered by start; at most the requested cap.
    pub events: Vec<GoogleEvent>,
    /// Google had more events than the cap (or more pages than this call reads). `events` is then
    /// the earliest part of the range, never a sample from the middle.
    pub truncated: bool,
    /// The local start of the day of `now`: events that end after it are included.
    pub window_start: DateTime<Utc>,
    /// Events that start before it are included.
    pub window_end: DateTime<Utc>,
}

pub struct EventSync {
    /// In the order Google returned them; apply them in order.
    pub changes: Vec<EventChange>,
    /// Store per calendar and send with `EventQuery::Incremental` next time.
    pub next_sync_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
    next_page_token: Option<String>,
    next_sync_token: Option<String>,
}

pub(crate) fn segment(value: &str) -> String {
    utf8_percent_encode(value, NON_ALPHANUMERIC).to_string()
}

pub(crate) fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

impl Google {
    /// The account's calendars with the default reminders it has for each.
    pub fn list_calendars(&self, access_token: &str) -> Result<Vec<CalendarEntry>, Error> {
        let mut calendars = Vec::new();
        self.each_item(
            access_token,
            &format!("{}/users/me/calendarList", self.endpoints.api),
            &[("maxResults", PAGE_SIZE), ("fields", CALENDAR_FIELDS)],
            |entry: RawCalendarEntry| {
                calendars.push(CalendarEntry::from(entry));
                Ok(())
            },
        )?;

        Ok(calendars)
    }

    /// Reads every page or fails as a whole: a failed fetch is never returned as an empty result.
    pub fn sync_events(
        &self,
        access_token: &str,
        calendar: &Calendar,
        query: EventQuery,
    ) -> Result<EventSync, Error> {
        let bound = |value: DateTime<Utc>| value.to_rfc3339_opts(SecondsFormat::Secs, true);
        let (time_min, time_max);
        let mut params = vec![
            ("singleEvents", "true"),
            ("maxResults", PAGE_SIZE),
            ("fields", EVENT_FIELDS),
        ];
        match query {
            EventQuery::Full {
                time_min: lower,
                time_max: upper,
            } => {
                if let Some(lower) = lower {
                    time_min = bound(lower);
                    params.push(("timeMin", &time_min));
                }
                if let Some(upper) = upper {
                    time_max = bound(upper);
                    params.push(("timeMax", &time_max));
                }
            }
            EventQuery::Incremental { sync_token } => params.push(("syncToken", sync_token)),
        }

        let mut changes = Vec::new();
        let next_sync_token = self.each_item(
            access_token,
            &self.events_url(calendar, None),
            &params,
            |raw: RawEvent| {
                changes.push(map_event(raw, calendar, self.display_zone)?);
                Ok(())
            },
        )?;
        tracing::info!(
            action = "google_events_synced",
            change_count = changes.len()
        );

        Ok(EventSync {
            changes,
            next_sync_token: next_sync_token.ok_or(Error::InvalidResponse)?,
        })
    }

    /// Reads one calendar from the start of today (in the display zone) to `now + horizon`, with
    /// recurring events expanded, ordered by start, stopping at `cap` events. It has no sync token
    /// and no side effect: it reads every page it needs or fails as a whole, so a failed fetch is
    /// never returned as a shorter list. Recurring series are bounded by `horizon`.
    pub fn events_in_window(
        &self,
        access_token: &str,
        calendar: &Calendar,
        now: DateTime<Utc>,
        horizon: chrono::Duration,
        cap: usize,
    ) -> Result<EventWindow, Error> {
        let cap = cap.max(1);
        let window_start = local_day_start(now, self.display_zone);
        let window_end = now + horizon;
        let bound = |value: DateTime<Utc>| value.to_rfc3339_opts(SecondsFormat::Secs, true);
        let (time_min, time_max) = (bound(window_start), bound(window_end));
        let url = self.events_url(calendar, None);

        let mut events: Vec<GoogleEvent> = Vec::new();
        let mut page_token: Option<String> = None;
        let mut complete = false;
        for _ in 0..MAX_WINDOW_PAGES {
            let page_size = (cap - events.len()).clamp(1, WINDOW_PAGE_SIZE).to_string();
            let mut query = vec![
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
                ("maxResults", page_size.as_str()),
                ("fields", EVENT_FIELDS),
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
            ];
            if let Some(token) = &page_token {
                query.push(("pageToken", token));
            }
            let page: Page<RawEvent> = parse(
                self.agent
                    .get(&url)
                    .header("Authorization", bearer(access_token))
                    .query_pairs(query)
                    .call(),
            )?;
            for raw in page.items {
                if let EventChange::Upsert(event) = map_event(raw, calendar, self.display_zone)? {
                    events.push(*event);
                }
            }

            match page.next_page_token {
                None => {
                    complete = true;
                    break;
                }
                Some(_) if events.len() >= cap => break,
                Some(next) if page_token.as_ref() == Some(&next) => {
                    return Err(Error::InvalidResponse);
                }
                Some(next) => page_token = Some(next),
            }
        }
        // Reaching the cap, or the page limit, with pages left means Google has more.
        let truncated = !complete;
        tracing::info!(
            action = "google_window_read",
            event_count = events.len(),
            truncated
        );

        Ok(EventWindow {
            events,
            truncated,
            window_start,
            window_end,
        })
    }

    /// Creates with a stable id derived from the draft's UUID. A retry of the same `operation_id`
    /// after an unknown outcome returns the event that the first attempt created. `parts` carry
    /// what goes along (reminders, guests, a repeat rule, a Meet, availability, visibility and
    /// who is told); the reminders `None` leave to the calendar's defaults.
    ///
    /// A repeating event comes back as its series master (see `EventDetails::is_series_master`),
    /// not as an occurrence.
    pub fn create_event(
        &self,
        access_token: &str,
        calendar: &Calendar,
        event: &CalendarEvent,
        parts: &EventParts,
        operation_id: &str,
    ) -> Result<GoogleEvent, Error> {
        require_writable(calendar)?;
        let provider_id = draft_provider_id(&event.event_id)?;
        let body = event_body(
            event,
            self.display_zone,
            operation_id,
            Some(&provider_id),
            parts,
        );
        let mut request = self
            .agent
            .post(&self.events_url(calendar, None))
            .header("Authorization", bearer(access_token))
            .query("sendUpdates", parts.send_updates_name());
        if let Some(version) = parts.conference_data_version() {
            request = request.query("conferenceDataVersion", version);
        }
        let result = request.send_json(&body);

        match parse::<RawEvent>(result) {
            Err(Error::Conflict) => self.reconcile(
                access_token,
                calendar,
                &provider_id,
                operation_id,
                Error::Conflict,
            ),
            other => self.mapped(other?, calendar),
        }
    }

    /// Patches with `If-Match: etag`. A stale ETag is `Error::PreconditionFailed`, unless the event
    /// already carries this `operation_id`, which means the same write was applied earlier.
    /// Parts that are `None` leave the event's reminders, guests, recurrence and so on as they are.
    /// `parts.send_updates` is `sendUpdates`: `none` when nothing the guests see changes (a
    /// reminders-only edit) or the user chose not to tell them.
    ///
    /// `event.event_id` may be the id of a series master (built with `event_id_for`) together with
    /// `parts.series_patch`: that changes the whole series, with only the fields it names.
    pub fn update_event(
        &self,
        access_token: &str,
        calendar: &Calendar,
        event: &CalendarEvent,
        parts: &EventParts,
        etag: &str,
        operation_id: &str,
    ) -> Result<GoogleEvent, Error> {
        require_writable(calendar)?;
        let provider_id = provider_id(calendar, &event.event_id)?;
        let body = event_body(event, self.display_zone, operation_id, None, parts);

        self.patch_event(
            access_token,
            calendar,
            provider_id,
            etag,
            operation_id,
            parts,
            &body,
        )
    }

    /// Moves an event to another calendar of the same account (`events.move`: it changes the
    /// organizer; only `default` events can move, which `CalendarEvent::read_only` already
    /// covers). The answer is the event as it is in `destination`, with a new cache id. Moving
    /// needs no ETag, so the caller checks staleness itself. `send_updates` says who is told about
    /// the new organizer.
    pub fn move_event(
        &self,
        access_token: &str,
        source: &Calendar,
        event_id: &str,
        destination: &Calendar,
        send_updates: brief_model::SendUpdates,
    ) -> Result<GoogleEvent, Error> {
        require_writable(source)?;
        require_writable(destination)?;
        let provider_id = provider_id(source, event_id)?;
        let result = self
            .agent
            .post(&format!(
                "{}/move",
                self.events_url(source, Some(provider_id))
            ))
            .header("Authorization", bearer(access_token))
            .query("destination", &destination.id)
            .query("sendUpdates", send_updates.google_name())
            .send_empty();

        self.mapped(parse::<RawEvent>(result)?, destination)
    }

    /// Sets the event's own colour (`color_id` is Google's `colorId`), or clears it with `None`.
    /// Same `If-Match` and operation-marker rules as [`Google::update_event`]. Guests are not
    /// notified: a colour is not a change to the meeting.
    pub fn set_event_color(
        &self,
        access_token: &str,
        calendar: &Calendar,
        event_id: &str,
        color_id: Option<&str>,
        etag: &str,
        operation_id: &str,
    ) -> Result<GoogleEvent, Error> {
        require_writable(calendar)?;
        let provider_id = provider_id(calendar, event_id)?;
        let body = event_color_body(color_id, operation_id);

        self.patch_event(
            access_token,
            calendar,
            provider_id,
            etag,
            operation_id,
            &EventParts {
                send_updates: Some(brief_model::SendUpdates::None),
                ..EventParts::default()
            },
            &body,
        )
    }

    /// Changes the colour of the account's own list entry for the calendar (`calendarList.patch`
    /// with `colorRgbFormat=true`; needs `calendar.calendarlist`, not only its read-only form).
    /// This is the user's view of the calendar, so every role may do it. The answer is the entry as
    /// Google now holds it. Setting the same colour again is harmless, so a caller that cannot tell
    /// whether it applied may repeat it.
    pub fn set_calendar_color(
        &self,
        access_token: &str,
        calendar_id: &str,
        rgb: u32,
    ) -> Result<Calendar, Error> {
        let url = format!(
            "{}/users/me/calendarList/{}",
            self.endpoints.api,
            segment(calendar_id)
        );

        parse(
            self.agent
                .patch(&url)
                .header("Authorization", bearer(access_token))
                .query("colorRgbFormat", "true")
                .query("fields", CALENDAR_ENTRY_FIELDS)
                .send_json(calendar_color_body(rgb)),
        )
    }

    #[expect(clippy::too_many_arguments, reason = "one request, every part named")]
    fn patch_event(
        &self,
        access_token: &str,
        calendar: &Calendar,
        provider_id: &str,
        etag: &str,
        operation_id: &str,
        parts: &EventParts,
        body: &serde_json::Value,
    ) -> Result<GoogleEvent, Error> {
        let mut request = self
            .agent
            .patch(&self.events_url(calendar, Some(provider_id)))
            .header("Authorization", bearer(access_token))
            .header("If-Match", etag)
            .query("sendUpdates", parts.send_updates_name());
        if let Some(version) = parts.conference_data_version() {
            request = request.query("conferenceDataVersion", version);
        }
        let result = request.send_json(body);

        match parse::<RawEvent>(result) {
            Err(Error::PreconditionFailed) => self.reconcile(
                access_token,
                calendar,
                provider_id,
                operation_id,
                Error::PreconditionFailed,
            ),
            other => self.mapped(other?, calendar),
        }
    }

    /// Deletes conditionally when `etag` is known. An already deleted event counts as done.
    pub fn delete_event(
        &self,
        access_token: &str,
        calendar: &Calendar,
        event_id: &str,
        etag: Option<&str>,
    ) -> Result<(), Error> {
        require_writable(calendar)?;
        let provider_id = provider_id(calendar, event_id)?;
        let mut request = self
            .agent
            .delete(&self.events_url(calendar, Some(provider_id)))
            .header("Authorization", bearer(access_token))
            .query("sendUpdates", "all");
        if let Some(etag) = etag {
            request = request.header("If-Match", etag);
        }

        match check(request.call()) {
            Ok(_) | Err(Error::Gone) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Reads one event by the id the cache uses. `None` when Google no longer has it (404, 410 or a
    /// cancelled tombstone), which is a different answer from a failed read.
    pub fn get_event(
        &self,
        access_token: &str,
        calendar: &Calendar,
        event_id: &str,
    ) -> Result<Option<GoogleEvent>, Error> {
        self.fetch(access_token, calendar, provider_id(calendar, event_id)?)
    }

    fn fetch(
        &self,
        access_token: &str,
        calendar: &Calendar,
        provider_id: &str,
    ) -> Result<Option<GoogleEvent>, Error> {
        let raw = parse::<RawEvent>(
            self.agent
                .get(&self.events_url(calendar, Some(provider_id)))
                .header("Authorization", bearer(access_token))
                .call(),
        );

        match raw {
            Err(Error::NotFound | Error::Gone) => Ok(None),
            other => match map_event(other?, calendar, self.display_zone)? {
                EventChange::Upsert(event) => Ok(Some(*event)),
                EventChange::Deleted { .. } => Ok(None),
            },
        }
    }

    fn events_url(&self, calendar: &Calendar, provider_id: Option<&str>) -> String {
        let base = format!(
            "{}/calendars/{}/events",
            self.endpoints.api,
            segment(&calendar.id)
        );

        provider_id.map_or(base.clone(), |id| format!("{base}/{}", segment(id)))
    }

    fn mapped(&self, raw: RawEvent, calendar: &Calendar) -> Result<GoogleEvent, Error> {
        match map_event(raw, calendar, self.display_zone)? {
            EventChange::Upsert(event) => Ok(*event),
            EventChange::Deleted { .. } => Err(Error::InvalidResponse),
        }
    }

    /// After a 409/412: if the stored event carries our `operation_id`, the write already happened.
    fn reconcile(
        &self,
        access_token: &str,
        calendar: &Calendar,
        provider_id: &str,
        operation_id: &str,
        failure: Error,
    ) -> Result<GoogleEvent, Error> {
        let Some(current) = self.fetch(access_token, calendar, provider_id)? else {
            return Err(failure);
        };

        if current.operation_id.as_deref() == Some(operation_id) {
            tracing::info!(action = "google_write_already_applied");
            return Ok(current);
        }

        Err(failure)
    }

    /// Walks every page, handing items to `each`; returns the sync token from the last page.
    fn each_item<T: DeserializeOwned>(
        &self,
        access_token: &str,
        url: &str,
        params: &[(&str, &str)],
        mut each: impl FnMut(T) -> Result<(), Error>,
    ) -> Result<Option<String>, Error> {
        let mut page_token: Option<String> = None;

        loop {
            let mut query = params.to_vec();
            if let Some(token) = &page_token {
                query.push(("pageToken", token));
            }
            let page: Page<T> = parse(
                self.agent
                    .get(url)
                    .header("Authorization", bearer(access_token))
                    .query_pairs(query)
                    .call(),
            )?;
            for item in page.items {
                each(item)?;
            }

            match page.next_page_token {
                Some(next) if page_token.as_ref() != Some(&next) => page_token = Some(next),
                Some(_) => return Err(Error::InvalidResponse),
                None => return Ok(page.next_sync_token),
            }
        }
    }
}

fn require_writable(calendar: &Calendar) -> Result<(), Error> {
    if calendar.writable() {
        Ok(())
    } else {
        Err(Error::ReadOnly)
    }
}
