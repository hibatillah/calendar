//! Calendar reads and writes against the fake Calendar API.

use super::*;

fn event_json(id: &str) -> Value {
    json!({"id": id, "etag": "\"e\"", "summary": id, "start": {"dateTime": "2026-10-15T09:00:00+07:00"}, "end": {"dateTime": "2026-10-15T10:00:00+07:00"}})
}

#[test]
fn calendar_list_follows_pages_and_rejects_a_repeated_cursor() {
    let fake = serve(|request| match request.query("pageToken").as_deref() {
        None => (
            200,
            json!({"nextPageToken": "two", "items": [{"id": "a", "accessRole": "owner"}]}),
        ),
        Some("two") => (
            200,
            json!({"items": [{"id": "b", "accessRole": "reader", "backgroundColor": "#ffffff"}]}),
        ),
        _ => (404, json!({})),
    });
    let entries = google(&fake).list_calendars("token").unwrap();
    let calendars: Vec<_> = entries.iter().map(|entry| &entry.calendar).collect();
    assert_eq!(
        calendars
            .iter()
            .map(|calendar| calendar.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(calendars[0].writable() && !calendars[1].writable());
    assert!(
        fake.last()
            .query("fields")
            .unwrap()
            .contains("defaultReminders")
    );
    assert_eq!(fake.last().header("authorization"), Some("Bearer token"));

    let looping = serve(|_| (200, json!({"nextPageToken": "same", "items": []})));
    assert_eq!(
        google(&looping).list_calendars("token").err(),
        Some(Error::InvalidResponse)
    );
}

#[test]
fn full_sync_paginates_and_incremental_sync_sends_only_the_token() {
    let fake = serve(|request| {
        match (
            request.query("pageToken").as_deref(),
            request.query("syncToken").as_deref(),
        ) {
            (None, None) => (
                200,
                json!({"nextPageToken": "p2", "items": [event_json("one")]}),
            ),
            (Some("p2"), None) => (
                200,
                json!({"nextSyncToken": "sync-1", "items": [event_json("two")]}),
            ),
            (None, Some("sync-1")) => (
                200,
                json!({"nextSyncToken": "sync-2", "items": [{"id": "one", "status": "cancelled"}]}),
            ),
            (_, Some(_)) => (
                410,
                json!({"error": {"errors": [{"reason": "fullSyncRequired"}]}}),
            ),
            _ => (404, json!({})),
        }
    });
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");

    let time_min = Utc.with_ymd_and_hms(2026, 9, 1, 0, 0, 0).unwrap();
    let time_max = Utc.with_ymd_and_hms(2027, 3, 1, 0, 0, 0).unwrap();
    let full = google
        .sync_events(
            "token",
            &calendar,
            EventQuery::Full {
                time_min: Some(time_min),
                time_max: Some(time_max),
            },
        )
        .ok()
        .unwrap();
    assert_eq!(full.changes.len(), 2);
    assert_eq!(full.next_sync_token, "sync-1");
    let first = fake.requests.lock().unwrap().remove(0);
    assert_eq!(first.query("singleEvents").as_deref(), Some("true"));
    let fields = first.query("fields").unwrap();
    assert!(
        fields.contains("comment,additionalGuests"),
        "a guest's note and extra people are read, so a patch can echo them"
    );
    assert_eq!(
        first.query("timeMin").as_deref(),
        Some("2026-09-01T00:00:00Z")
    );
    assert_eq!(
        first.query("timeMax").as_deref(),
        Some("2027-03-01T00:00:00Z")
    );
    assert!(first.query("syncToken").is_none());

    let incremental = google
        .sync_events(
            "token",
            &calendar,
            EventQuery::Incremental {
                sync_token: "sync-1",
            },
        )
        .ok()
        .unwrap();
    assert!(matches!(
        incremental.changes[..],
        [EventChange::Deleted { .. }]
    ));
    assert_eq!(incremental.next_sync_token, "sync-2");
    let sent = fake.last();
    assert!(sent.query("timeMin").is_none() && sent.query("timeMax").is_none());

    assert_eq!(
        google
            .sync_events(
                "token",
                &calendar,
                EventQuery::Incremental {
                    sync_token: "expired"
                }
            )
            .err(),
        Some(Error::Gone)
    );
}

#[test]
fn failed_fetches_are_errors_never_empty_results() {
    let calendar = test_calendar("cal", "owner");
    let first_page_ok_then_error = serve(|request| match request.query("pageToken") {
        None => (
            200,
            json!({"nextPageToken": "p2", "items": [event_json("one")]}),
        ),
        Some(_) => (500, json!({})),
    });
    let google_one = google(&first_page_ok_then_error);
    assert_eq!(
        google_one
            .sync_events(
                "t",
                &calendar,
                EventQuery::Full {
                    time_min: None,
                    time_max: None
                }
            )
            .err(),
        Some(Error::ServerUnavailable)
    );

    let no_token = serve(|_| (200, json!({"items": []})));
    assert_eq!(
        google(&no_token)
            .sync_events(
                "t",
                &calendar,
                EventQuery::Full {
                    time_min: None,
                    time_max: None
                }
            )
            .err(),
        Some(Error::InvalidResponse)
    );

    let unauthorized = serve(|_| (401, json!({})));
    assert_eq!(
        google(&unauthorized).list_calendars("t").err(),
        Some(Error::Unauthorized)
    );

    let dead = serve(|_| (200, json!({})));
    let offline = google(&dead);
    drop(dead);
    assert_eq!(
        offline
            .sync_events(
                "t",
                &calendar,
                EventQuery::Full {
                    time_min: None,
                    time_max: None
                }
            )
            .err(),
        Some(Error::Unreachable)
    );

    let empty = serve(|_| (200, json!({"nextSyncToken": "s", "items": []})));
    assert!(
        google(&empty)
            .sync_events(
                "t",
                &calendar,
                EventQuery::Full {
                    time_min: None,
                    time_max: None
                }
            )
            .ok()
            .unwrap()
            .changes
            .is_empty()
    );
}

// ---- writes ----

fn draft() -> CalendarEvent {
    CalendarEvent {
        event_id: "7f4b0e1c-2d3a-4b5c-8d6e-9f0a1b2c3d4e".into(),
        calendar_id: "cal".into(),
        title: "Draft".into(),
        start: Utc.with_ymd_and_hms(2026, 10, 15, 2, 0, 0).unwrap(),
        end: Utc.with_ymd_and_hms(2026, 10, 15, 3, 0, 0).unwrap(),
        timezone: "Asia/Jakarta".into(),
        all_day: false,
        description: String::new(),
        location: String::new(),
        color: 0,
        revision: -1,
        read_only: false,
    }
}

/// A one-event server with Google's behaviour: duplicate ids conflict, stale `If-Match` fails with 412.
fn event_store() -> Fake {
    let stored: Mutex<Option<Value>> = Mutex::new(None);
    let version = Mutex::new(0);
    serve(move |request| {
        let mut stored = stored.lock().unwrap();
        let mut version = version.lock().unwrap();
        let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
        match request.method.as_str() {
            "POST" if stored.is_some() => (409, json!({})),
            "POST" => {
                *version += 1;
                let mut event = body;
                event["etag"] = format!("v{version}").into();
                *stored = Some(event.clone());
                (200, event)
            }
            "GET" => stored
                .clone()
                .map_or((404, json!({})), |event| (200, event)),
            "PATCH"
                if request.header("if-match")
                    != stored.as_ref().and_then(|event| event["etag"].as_str()) =>
            {
                (412, json!({}))
            }
            "PATCH" => {
                *version += 1;
                let event = stored.as_mut().unwrap();
                for (key, value) in body.as_object().unwrap() {
                    event[key] = value.clone();
                }
                event["etag"] = format!("v{version}").into();
                (200, event.clone())
            }
            "DELETE" if stored.is_none() => (410, json!({})),
            _ => {
                *stored = None;
                (204, Value::Null)
            }
        }
    })
}

#[test]
fn create_is_retry_safe_and_patch_uses_if_match() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");

    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    assert_eq!(created.etag, "v1");
    assert_eq!(created.operation_id.as_deref(), Some("operation-1"));
    assert_eq!(fake.last().query("sendUpdates").as_deref(), Some("all"));
    assert_eq!(
        draft().event_id.replace('-', ""),
        created.event.event_id.rsplit(':').next().unwrap()
    );

    // Unknown outcome, same operation: 409 is reconciled to the event the first attempt created.
    let retried = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    assert_eq!(retried, created);
    assert_eq!(
        google
            .create_event(
                "t",
                &calendar,
                &draft(),
                &EventParts::default(),
                "operation-2"
            )
            .err(),
        Some(Error::Conflict)
    );

    let mut edit = created.event.clone();
    edit.title = "Renamed".into();
    let updated = google
        .update_event(
            "t",
            &calendar,
            &edit,
            &EventParts::default(),
            "v1",
            "operation-3",
        )
        .unwrap();
    assert_eq!(
        (updated.event.title.as_str(), updated.etag.as_str()),
        ("Renamed", "v2")
    );
    assert!(updated.event.revision >= 0);

    // The patch went out with the ETag the caller read.
    let again = google
        .update_event(
            "t",
            &calendar,
            &edit,
            &EventParts::default(),
            "v2",
            "operation-4",
        )
        .unwrap();
    assert_eq!(again.etag, "v3");
    assert_eq!(fake.last().header("if-match"), Some("v2"));
}

#[test]
fn calendar_list_reads_the_default_reminders_of_each_calendar() {
    let fake = serve(|_| {
        (
            200,
            json!({"items": [
                {"id": "a", "accessRole": "owner",
                 "defaultReminders": [{"method": "popup", "minutes": 10}, {"method": "email", "minutes": 60}]},
                {"id": "b", "accessRole": "owner"},
            ]}),
        )
    });
    let entries = google(&fake).list_calendars("token").unwrap();

    let first = entries[0].default_reminders.as_deref().unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].minutes_before_start, 10);
    assert_eq!(
        entries[1].default_reminders, None,
        "not returned stays unknown"
    );
}

fn reminder(minutes_before_start: u32) -> ReminderOverride {
    ReminderOverride {
        method: ReminderMethod::Popup,
        minutes_before_start,
    }
}

#[test]
fn reminders_ride_on_create_and_patch_and_a_patch_without_them_keeps_them() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let own = EventReminders::Custom(vec![reminder(30), reminder(5)]);

    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts {
                reminders: Some(&own),
                ..EventParts::default()
            },
            "operation-1",
        )
        .unwrap();
    let sent: Value = serde_json::from_str(&fake.last().body).unwrap();
    assert_eq!(sent["reminders"]["useDefault"], false);
    assert_eq!(sent["reminders"]["overrides"].as_array().unwrap().len(), 2);
    assert_eq!(created.reminders.as_ref(), Some(&own));

    // A retry of the same operation returns what the first attempt created, reminders included.
    let retried = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts {
                reminders: Some(&own),
                ..EventParts::default()
            },
            "operation-1",
        )
        .unwrap();
    assert_eq!(retried.reminders.as_ref(), Some(&own));

    let mut edit = created.event.clone();
    edit.title = "Renamed".into();
    let renamed = google
        .update_event(
            "t",
            &calendar,
            &edit,
            &EventParts::default(),
            "v1",
            "operation-2",
        )
        .unwrap();
    let sent: Value = serde_json::from_str(&fake.last().body).unwrap();
    assert!(!sent.as_object().unwrap().contains_key("reminders"));
    assert_eq!(renamed.reminders.as_ref(), Some(&own));

    let followed = google
        .update_event(
            "t",
            &calendar,
            &edit,
            &EventParts {
                reminders: Some(&EventReminders::UseCalendarDefaults),
                ..EventParts::default()
            },
            "v2",
            "operation-3",
        )
        .unwrap();
    assert_eq!(
        followed.reminders,
        Some(EventReminders::UseCalendarDefaults)
    );
}

#[test]
fn stale_etag_fails_but_a_repeated_operation_is_recognised() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    let mut edit = created.event.clone();
    edit.title = "Renamed".into();
    let updated = google
        .update_event(
            "t",
            &calendar,
            &edit,
            &EventParts::default(),
            "v1",
            "operation-2",
        )
        .unwrap();

    // Replaying the applied write with the old ETag returns the stored result instead of failing.
    assert_eq!(
        google
            .update_event(
                "t",
                &calendar,
                &edit,
                &EventParts::default(),
                "v1",
                "operation-2",
            )
            .unwrap(),
        updated
    );
    // A different operation holding the old ETag is a genuine stale write.
    assert_eq!(
        google
            .update_event(
                "t",
                &calendar,
                &edit,
                &EventParts::default(),
                "v1",
                "operation-9",
            )
            .err(),
        Some(Error::PreconditionFailed)
    );
}

#[test]
fn delete_is_conditional_idempotent_and_respects_calendar_roles() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();

    google
        .delete_event("t", &calendar, &created.event.event_id, Some("v1"))
        .unwrap();
    assert_eq!(fake.last().header("if-match"), Some("v1"));
    google
        .delete_event("t", &calendar, &created.event.event_id, None)
        .unwrap();

    let before = fake.requests.lock().unwrap().len();
    let reader = test_calendar("cal", "reader");
    assert_eq!(
        google
            .create_event("t", &reader, &draft(), &EventParts::default(), "op")
            .err(),
        Some(Error::ReadOnly)
    );
    assert_eq!(
        google
            .delete_event("t", &reader, &created.event.event_id, None)
            .err(),
        Some(Error::ReadOnly)
    );
    assert_eq!(
        google
            .update_event("t", &calendar, &draft(), &EventParts::default(), "v1", "op")
            .err(),
        Some(Error::InvalidEvent)
    );
    assert_eq!(fake.requests.lock().unwrap().len(), before);
}

#[test]
fn get_event_tells_a_missing_event_from_a_failed_read_and_created_ids_are_known_in_advance() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let expected = crate::created_event_id(&calendar, &draft().event_id).unwrap();

    assert_eq!(
        google.get_event("t", &calendar, &expected).unwrap(),
        None,
        "a 404 is a missing event, not an error"
    );
    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    assert_eq!(created.event.event_id, expected);
    assert_eq!(
        google.get_event("t", &calendar, &expected).unwrap(),
        Some(created)
    );

    google
        .delete_event("t", &calendar, &expected, None)
        .unwrap();
    assert_eq!(google.get_event("t", &calendar, &expected).unwrap(), None);
    assert_eq!(
        crate::created_event_id(&calendar, "not-a-uuid"),
        Err(Error::InvalidEvent)
    );

    let down = serve(|_| (503, json!({})));
    assert_eq!(
        super::google(&down)
            .get_event("t", &calendar, &expected)
            .err(),
        Some(Error::ServerUnavailable)
    );
}

#[test]
fn an_events_colour_is_set_and_cleared_with_if_match_and_without_notifying_guests() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    assert_eq!(created.color_id, None);

    let coloured = google
        .set_event_color(
            "t",
            &calendar,
            &created.event.event_id,
            Some("11"),
            "v1",
            "operation-2",
        )
        .unwrap();
    assert_eq!(coloured.color_id.as_deref(), Some("11"));
    assert_eq!(coloured.operation_id.as_deref(), Some("operation-2"));
    let sent = fake.last();
    assert_eq!(sent.method, "PATCH");
    assert_eq!(sent.header("if-match"), Some("v1"));
    assert_eq!(sent.query("sendUpdates").as_deref(), Some("none"));
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["colorId"], "11");
    assert_eq!(
        body.as_object().unwrap().len(),
        2,
        "only the colour and the operation marker are sent, so the rest of the event is untouched"
    );

    let cleared = google
        .set_event_color(
            "t",
            &calendar,
            &created.event.event_id,
            None,
            &coloured.etag,
            "operation-3",
        )
        .unwrap();
    assert_eq!(cleared.color_id, None);
    let body: Value = serde_json::from_str(&fake.last().body).unwrap();
    assert!(body["colorId"].is_null() && body.as_object().unwrap().contains_key("colorId"));
}

#[test]
fn a_colour_write_with_an_old_etag_is_stale_unless_it_is_the_same_operation() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");
    let created = google
        .create_event(
            "t",
            &calendar,
            &draft(),
            &EventParts::default(),
            "operation-1",
        )
        .unwrap();
    let event_id = created.event.event_id.clone();
    let applied = google
        .set_event_color("t", &calendar, &event_id, Some("5"), "v1", "operation-2")
        .unwrap();

    // The same operation repeated with the ETag it started from: already applied, same result.
    assert_eq!(
        google
            .set_event_color("t", &calendar, &event_id, Some("5"), "v1", "operation-2")
            .unwrap(),
        applied
    );
    // Another operation holding the old ETag must not overwrite what changed meanwhile.
    assert_eq!(
        google
            .set_event_color("t", &calendar, &event_id, Some("6"), "v1", "operation-9")
            .err(),
        Some(Error::PreconditionFailed)
    );

    let before = fake.requests.lock().unwrap().len();
    let reader = test_calendar("cal", "reader");
    assert_eq!(
        google
            .set_event_color("t", &reader, &event_id, Some("5"), "v1", "operation-3")
            .err(),
        Some(Error::ReadOnly)
    );
    assert_eq!(fake.requests.lock().unwrap().len(), before);
}

#[test]
fn a_calendar_colour_is_patched_on_the_list_entry_in_rgb_format() {
    let fake = serve(|request| {
        let body: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
        (
            200,
            json!({"id": "cal@group", "summary": "Team", "accessRole": "reader",
                "backgroundColor": body["backgroundColor"]}),
        )
    });
    // A reader of the calendar may still colour their own list entry.
    let updated = google(&fake)
        .set_calendar_color("token", "cal@group", 0x003366)
        .unwrap();

    assert_eq!(updated.background_color, "#003366");
    let sent = fake.last();
    assert_eq!(sent.method, "PATCH");
    assert_eq!(
        sent.path(),
        "/calendar/v3/users/me/calendarList/cal%40group"
    );
    assert_eq!(sent.query("colorRgbFormat").as_deref(), Some("true"));
    assert_eq!(sent.header("authorization"), Some("Bearer token"));
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["backgroundColor"], "#003366");
    assert_eq!(body["foregroundColor"], "#ffffff");
}

#[test]
fn a_calendar_colour_failure_is_an_error_with_a_reason_the_user_can_act_on() {
    let missing_scope = serve(|_| {
        (
            403,
            json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
        )
    });
    assert_eq!(
        google(&missing_scope)
            .set_calendar_color("t", "cal", 0x003366)
            .err(),
        Some(Error::InsufficientPermissions)
    );

    let down = serve(|_| (503, json!({})));
    assert_eq!(
        google(&down).set_calendar_color("t", "cal", 0x003366).err(),
        Some(Error::ServerUnavailable)
    );

    let unreadable = serve(|_| (200, json!({"unexpected": true})));
    assert_eq!(
        google(&unreadable)
            .set_calendar_color("t", "cal", 0x003366)
            .err(),
        Some(Error::InvalidResponse)
    );
}

#[test]
fn only_a_missing_answer_is_offline_and_tls_proxy_and_setup_faults_are_not() {
    let fails = |error: ureq::Error| crate::check(Err(error)).err();

    for no_answer in [
        ureq::Error::Timeout(ureq::Timeout::Global),
        ureq::Error::ConnectionFailed,
        ureq::Error::HostNotFound,
        ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into()),
    ] {
        assert_eq!(fails(no_answer), Some(Error::Unreachable));
    }
    for not_the_network in [
        ureq::Error::Tls("certificate"),
        ureq::Error::InvalidProxyUrl,
        ureq::Error::BadUri("no scheme".into()),
        ureq::Error::TooManyRedirects,
    ] {
        assert_eq!(fails(not_the_network), Some(Error::RequestFailed));
    }
}

fn instance_json(id: &str, recurring_id: &str, date: &str, next_date: &str) -> Value {
    json!({"id": id, "etag": "\"e\"", "summary": "Birthday", "recurringEventId": recurring_id,
        "start": {"date": date}, "end": {"date": next_date}})
}

#[test]
fn a_window_read_starts_at_local_midnight_expands_recurrence_and_keeps_exclusive_ends() {
    let fake = serve(|_| {
        (
            200,
            json!({"items": [
                instance_json("bday20261210", "bday", "2026-12-10", "2026-12-11"),
                instance_json("bday20271210", "bday", "2027-12-10", "2027-12-11"),
                instance_json("bday20281210", "bday", "2028-12-10", "2028-12-11"),
                {"id": "gone", "status": "cancelled"},
            ]}),
        )
    });
    // 17:00 in Jakarta on 7 December: the window opens at that day's local midnight.
    let now = Utc.with_ymd_and_hms(2026, 12, 7, 10, 0, 0).unwrap();
    let window = google(&fake)
        .events_in_window(
            "token",
            &test_calendar("cal", "owner"),
            now,
            chrono::Duration::days(1826),
            500,
        )
        .unwrap();

    let sent = fake.last();
    assert_eq!(sent.query("singleEvents").as_deref(), Some("true"));
    assert_eq!(sent.query("orderBy").as_deref(), Some("startTime"));
    assert_eq!(
        sent.query("timeMin").as_deref(),
        Some("2026-12-06T17:00:00Z")
    );
    assert_eq!(
        sent.query("timeMax").as_deref(),
        Some(
            (now + chrono::Duration::days(1826))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
                .as_str()
        )
    );
    assert!(sent.query("syncToken").is_none());
    assert_eq!(
        window.window_start,
        Utc.with_ymd_and_hms(2026, 12, 6, 17, 0, 0).unwrap()
    );
    assert!(!window.truncated);

    assert_eq!(
        window.events.len(),
        3,
        "the cancelled entry is not an event"
    );
    for (event, year) in window.events.iter().zip(2026..) {
        assert_eq!(event.recurring_event_id.as_deref(), Some("bday"));
        assert!(event.event.all_day);
        // Local midnight in Jakarta is 17:00 UTC the day before; the end stays the next date.
        assert_eq!(
            event.event.start,
            Utc.with_ymd_and_hms(year, 12, 9, 17, 0, 0).unwrap()
        );
        assert_eq!(
            event.event.end - event.event.start,
            chrono::Duration::days(1)
        );
    }
}

#[test]
fn a_window_read_stops_at_the_cap_and_says_it_was_cut_short() {
    // Every page is full and says another follows, however many are asked for.
    let fake = serve(|request| {
        let page_size: usize = request.query("maxResults").unwrap().parse().unwrap();
        let first = request
            .query("pageToken")
            .map_or(0, |token| token.parse::<usize>().unwrap());
        let items: Vec<Value> = (first..first + page_size)
            .map(|index| event_json(&format!("e{index}")))
            .collect();

        (
            200,
            json!({"nextPageToken": (first + page_size).to_string(), "items": items}),
        )
    });
    let window = google(&fake)
        .events_in_window(
            "token",
            &test_calendar("cal", "owner"),
            Utc.with_ymd_and_hms(2026, 12, 7, 10, 0, 0).unwrap(),
            chrono::Duration::days(1826),
            300,
        )
        .unwrap();

    assert_eq!(window.events.len(), 300);
    assert!(window.truncated, "Google had more than the cap");
    let sizes: Vec<_> = fake
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| request.query("maxResults").unwrap())
        .collect();
    assert_eq!(
        sizes,
        ["250", "50"],
        "the last page asks only for what is left"
    );

    // Exactly the cap and no further page is complete, not cut short.
    let exact = serve(|_| (200, json!({"items": [event_json("a"), event_json("b")]})));
    let window = google(&exact)
        .events_in_window(
            "token",
            &test_calendar("cal", "owner"),
            Utc.with_ymd_and_hms(2026, 12, 7, 10, 0, 0).unwrap(),
            chrono::Duration::days(1826),
            2,
        )
        .unwrap();
    assert_eq!((window.events.len(), window.truncated), (2, false));
}

#[test]
fn a_window_read_that_fails_on_any_page_is_an_error_and_never_a_short_list() {
    let second_page_fails = serve(|request| match request.query("pageToken").as_deref() {
        None => (
            200,
            json!({"nextPageToken": "two", "items": [event_json("a")]}),
        ),
        Some(_) => (503, json!({})),
    });
    let now = Utc.with_ymd_and_hms(2026, 12, 7, 10, 0, 0).unwrap();
    let read = |fake: &Fake| {
        google(fake)
            .events_in_window(
                "token",
                &test_calendar("cal", "owner"),
                now,
                chrono::Duration::days(1826),
                500,
            )
            .err()
    };

    assert_eq!(read(&second_page_fails), Some(Error::ServerUnavailable));
    let looping = serve(|_| (200, json!({"nextPageToken": "same", "items": []})));
    assert_eq!(read(&looping), Some(Error::InvalidResponse));
    let empty = serve(|_| (200, json!({"items": []})));
    let window = google(&empty)
        .events_in_window(
            "token",
            &test_calendar("cal", "owner"),
            now,
            chrono::Duration::days(1826),
            500,
        )
        .unwrap();
    assert!(
        window.events.is_empty() && !window.truncated,
        "a real empty answer is a success"
    );
}

#[test]
fn who_is_told_is_sent_and_a_meet_request_asks_for_conference_data_version_one() {
    let fake = event_store();
    let google = google(&fake);
    let calendar = test_calendar("cal", "owner");

    let quiet = EventParts {
        send_updates: Some(SendUpdates::None),
        ..EventParts::default()
    };
    let created = google
        .create_event("t", &calendar, &draft(), &quiet, "operation-1")
        .unwrap();
    let request = fake.last();
    assert_eq!(request.query("sendUpdates").as_deref(), Some("none"));
    assert_eq!(request.query("conferenceDataVersion"), None);

    let guests = [Attendee::invitee("ann@example.com", None)];
    let with_meet = EventParts {
        attendees: Some(&guests),
        meet: Some(MeetChange::Add),
        send_updates: Some(SendUpdates::All),
        ..EventParts::default()
    };
    let mut edit = created.event.clone();
    edit.title = "Renamed".into();
    google
        .update_event("t", &calendar, &edit, &with_meet, "v1", "operation-2")
        .unwrap();
    let request = fake.last();
    let sent: Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(request.query("sendUpdates").as_deref(), Some("all"));
    assert_eq!(request.query("conferenceDataVersion").as_deref(), Some("1"));
    assert_eq!(
        sent["conferenceData"]["createRequest"]["requestId"],
        "operation-2"
    );
    assert_eq!(
        sent["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"],
        "hangoutsMeet"
    );
    assert_eq!(sent["attendees"][0]["email"], "ann@example.com");

    // Without a Meet the request leaves the conference alone and asks for no version.
    google
        .update_event("t", &calendar, &edit, &quiet, "v2", "operation-3")
        .unwrap();
    assert_eq!(fake.last().query("conferenceDataVersion"), None);
}

#[test]
fn a_move_goes_to_the_events_move_path_with_the_destination_and_comes_back_in_it() {
    let fake = serve(|_| {
        (
            200,
            json!({"id": "abc", "etag": "\"m\"", "summary": "Moved",
                "start": {"dateTime": "2026-10-15T09:00:00+07:00"},
                "end": {"dateTime": "2026-10-15T10:00:00+07:00"}}),
        )
    });
    let google = google(&fake);
    let source = test_calendar("cal", "owner");
    let destination = test_calendar("dest", "writer");
    let source_id = crate::event_id_for("cal", "abc");

    let moved = google
        .move_event("t", &source, &source_id, &destination, SendUpdates::None)
        .unwrap();

    let request = fake.last();
    assert_eq!(request.method, "POST");
    assert!(request.path().ends_with("/calendars/cal/events/abc/move"));
    assert_eq!(request.query("destination").as_deref(), Some("dest"));
    assert_eq!(request.query("sendUpdates").as_deref(), Some("none"));
    assert_eq!(moved.event.calendar_id, "dest");
    assert_eq!(moved.event.event_id, crate::event_id_for("dest", "abc"));

    // A read-only side is refused before anything is sent.
    let before = fake.requests.lock().unwrap().len();
    let reader = test_calendar("ro", "reader");
    assert_eq!(
        google
            .move_event("t", &source, &source_id, &reader, SendUpdates::All)
            .err(),
        Some(Error::ReadOnly)
    );
    assert_eq!(
        google
            .move_event("t", &reader, &source_id, &destination, SendUpdates::All)
            .err(),
        Some(Error::ReadOnly)
    );
    assert_eq!(fake.requests.lock().unwrap().len(), before);
}
