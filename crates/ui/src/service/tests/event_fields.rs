//! The event sheet's extra fields through the service: what the snapshot carries, how a series
//! write asks for a resync, how a move reaches the cache, and the series-rule read. The fake Google,
//! the in-memory cache and the test-owned Credential Manager service stand in for the real ones.

use super::reminders_and_offline::{
    EDITABLE, cached_event, drain, inner, last_snapshot, seeded_store,
};
use super::*;
use brief_google::{Calendar, EventChange};
use brief_model::{Attendee, Availability, EventDetails, Visibility};
use brief_sync::{EventExtras, MoveRequest, SeriesRecord, SyncState};
use chrono::{NaiveDate, Timelike};

fn tomorrow() -> DateTime<Utc> {
    (Utc::now() + Duration::days(1)).with_nanosecond(0).unwrap()
}

fn other_calendar() -> Calendar {
    Calendar {
        id: "other".into(),
        summary: "Other".into(),
        primary: false,
        access_role: "owner".into(),
        background_color: "#445566".into(),
        time_zone: "Asia/Jakarta".into(),
    }
}

fn state() -> SyncState {
    SyncState {
        sync_token: "token".into(),
        window_start: Utc::now() - Duration::days(30),
        window_end: Utc::now() + Duration::days(180),
    }
}

/// A cached event with details, a place and (optionally) a series it belongs to.
fn rich(
    provider_id: &str,
    day: i64,
    location: &str,
    details: EventDetails,
    series: Option<&str>,
) -> EventChange {
    let EventChange::Upsert(mut google) = cached_event(provider_id, None) else {
        unreachable!()
    };
    google.event.location = location.into();
    google.event.start += Duration::days(day);
    google.event.end += Duration::days(day);
    google.details = details;
    google.recurring_event_id = series.map(str::to_owned);

    EventChange::Upsert(google)
}

fn guests(list: &[(&str, Option<&str>)]) -> EventDetails {
    EventDetails {
        attendees: list
            .iter()
            .map(|(email, name)| Attendee::invitee(email, *name))
            .collect(),
        ..EventDetails::default()
    }
}

fn json_event(provider_id: &str, extra: Value) -> Value {
    let start = tomorrow();
    let mut event = json!({"id": provider_id, "etag": "\"2\"", "summary": provider_id,
        "updated": "2026-10-02T00:00:00Z",
        "start": {"dateTime": start.to_rfc3339(), "timeZone": "Asia/Jakarta"},
        "end": {"dateTime": (start + Duration::hours(1)).to_rfc3339(), "timeZone": "Asia/Jakarta"}});
    event
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());

    event
}

#[test]
fn the_snapshot_carries_details_series_rules_and_suggestions_apart_per_account() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    let details = EventDetails {
        meet_link: Some("https://meet.google.com/abc-defg-hij".into()),
        availability: Availability::Free,
        visibility: Visibility::Private,
        ..guests(&[
            ("ann@example.com", Some("Ann Lee")),
            ("bob@example.com", None),
        ])
    };
    store
        .store_full_sync(
            "a",
            "work",
            &[
                rich("meeting", 1, "Cafe Kopi", details.clone(), None),
                rich(
                    "coffee",
                    2,
                    "Cafe Kopi",
                    guests(&[("ann@example.com", None)]),
                    None,
                ),
                rich("later", 3, "Office", EventDetails::default(), None),
                rich("standup_1", 4, "", EventDetails::default(), Some("standup")),
            ],
            &state(),
        )
        .unwrap();
    store
        .save_series(
            "a",
            "work",
            "standup",
            &SeriesRecord {
                recurrence: vec![
                    "RRULE:FREQ=WEEKLY;BYDAY=TU".into(),
                    "EXDATE:20261110T020000Z".into(),
                ],
                start_date: NaiveDate::from_ymd_opt(2026, 10, 6).unwrap(),
                timezone: "Asia/Jakarta".into(),
                etag: String::new(),
            },
        )
        .unwrap();
    let (inner, receiver) = inner();

    inner.publish(&store, &vault.0);

    let snapshot = last_snapshot(drain(&receiver));
    assert!(
        snapshot.attendee_suggestions("a", "", 5).is_empty()
            && snapshot.location_suggestions("a", "", 5).is_empty(),
        "a publish does not scan every cached event for suggestions"
    );
    inner.run_suggestions_job(&store, &vault.0);
    let snapshot = last_snapshot(drain(&receiver));
    inner.publish(&store, &vault.0);
    assert_eq!(
        last_snapshot(drain(&receiver))
            .attendee_suggestions("a", "", 5)
            .len(),
        snapshot.attendee_suggestions("a", "", 5).len(),
        "the read stays in the snapshots that follow"
    );
    assert_eq!(
        snapshot.event_details("a/work/google:d29yaw:meeting"),
        details
    );
    assert_eq!(
        snapshot.event_details("a/work/google:d29yaw:later"),
        EventDetails::default(),
        "an event with nothing extra answers the defaults"
    );
    let repeat = snapshot
        .series_repeat("a/work/google:d29yaw:standup_1")
        .expect("the rule of a loaded series is known");
    assert_eq!(repeat.recurrence.kept_lines, ["EXDATE:20261110T020000Z"]);
    assert!(repeat.recurrence.repeat.is_some());
    assert!(
        snapshot
            .series_repeat("a/work/google:d29yaw:later")
            .is_none()
    );
    assert!(
        snapshot
            .recurring
            .contains("a/work/google:d29yaw:standup_1")
    );

    let ann = snapshot.attendee_suggestions("a", "an", 5);
    assert_eq!(ann.len(), 1);
    assert_eq!(ann[0].times_used, 2);
    assert_eq!(
        snapshot.attendee_suggestions("a", "lee", 5).len(),
        1,
        "a word of the name matches"
    );
    assert_eq!(
        snapshot.attendee_suggestions("a", "", 1)[0].email,
        "ann@example.com"
    );
    assert!(snapshot.attendee_suggestions("a", "zz", 5).is_empty());
    assert!(
        snapshot.attendee_suggestions("b", "an", 5).is_empty(),
        "another account's address book is not this one's"
    );
    let places: Vec<_> = snapshot
        .location_suggestions("a", "", 5)
        .into_iter()
        .map(|place| place.location.as_str())
        .collect();
    assert_eq!(places, ["Cafe Kopi", "Office"]);
    assert_eq!(
        snapshot.location_suggestions("a", "FIC", 5).len(),
        1,
        "a substring, any case"
    );
}

#[test]
fn a_series_write_is_followed_by_a_read_of_the_calendar_and_a_plain_write_is_not() {
    let fake = serve(|path, query| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/calendar/v3/users/me/calendarList" => (
            200,
            json!({"items": [{"id": "work", "summary": "Work", "accessRole": "owner"}]}),
        ),
        // A read of the calendar (it has a time range) is an empty list.
        "/calendar/v3/calendars/work/events" if query.contains("timeMin") => {
            (200, json!({"nextSyncToken": "fresh", "items": []}))
        }
        // A create carrying a rule comes back as a series master, one without as a plain event.
        "/calendar/v3/calendars/work/events" if query.contains("RRULE") => (
            200,
            json_event("created", json!({"recurrence": ["RRULE:FREQ=DAILY"]})),
        ),
        "/calendar/v3/calendars/work/events" => (200, json_event("plain", json!({}))),
        _ => (404, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = inner();
    let start = tomorrow();
    let request = || WriteRequest {
        account_id: "a".into(),
        calendar_id: "work".into(),
        operation_id: "op-1".into(),
        change: brief_sync::Change::Create(CalendarEvent {
            event_id: uuid::Uuid::new_v4().to_string(),
            calendar_id: "work".into(),
            title: "Standup".into(),
            start,
            end: start + Duration::hours(1),
            timezone: "Asia/Jakarta".into(),
            all_day: false,
            description: String::new(),
            location: String::new(),
            color: 0,
            revision: -1,
            read_only: false,
        }),
    };

    inner.run_write(
        QueuedWrite::Edit {
            request: request(),
            extras: EventExtras {
                repeat: Some(brief_calendar::recurrence::Repeat::daily()),
                ..EventExtras::default()
            }
            .into(),
        },
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let written = updates
        .iter()
        .position(|update| matches!(update, Update::Write(WriteResult { outcome: Ok(_), .. })))
        .expect("the write is answered");
    let reading = updates
        .iter()
        .position(|update| matches!(update, Update::Syncing(true)))
        .expect("the calendar is read again");
    assert!(written < reading, "the answer comes first, then the read");
    assert!(
        store.sync_state("a", "work").unwrap().is_some(),
        "and the read stored a fresh token"
    );

    let plain_draft = match request().change {
        brief_sync::Change::Create(event) => event,
        _ => unreachable!(),
    };
    inner.run_write(
        QueuedWrite::Edit {
            request: WriteRequest {
                operation_id: "op-2".into(),
                change: brief_sync::Change::Create(plain_draft),
                ..request()
            },
            extras: EventExtras::default().into(),
        },
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    assert!(
        updates
            .iter()
            .any(|update| matches!(update, Update::Write(WriteResult { outcome: Ok(_), .. })))
    );
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, Update::Syncing(_))),
        "a plain event needs no read of the calendar"
    );
}

#[test]
fn a_move_reaches_the_cache_under_the_destination_calendar() {
    let fake = serve(|path, query| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/calendar/v3/calendars/work/events/abc/move" => {
            assert!(query.contains("destination=other"), "{query}");
            (200, json_event("abc", json!({})))
        }
        _ => (404, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    store
        .replace_calendars(
            "a",
            &[
                super::reminders_and_offline::work_calendar(),
                other_calendar(),
            ],
        )
        .unwrap();
    store
        .store_full_sync("a", "work", &[cached_event("abc", None)], &state())
        .unwrap();
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = inner();

    inner.run_write(
        QueuedWrite::Move(MoveRequest {
            account_id: "a".into(),
            calendar_id: "work".into(),
            destination_calendar_id: "other".into(),
            operation_id: "move-1".into(),
            event_id: "google:d29yaw:abc".into(),
            expected_revision: 1,
            send_updates: brief_model::SendUpdates::None,
        }),
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let Some(Update::Write(result)) = updates.last() else {
        panic!("a result is always sent");
    };
    assert_eq!(result.operation_id, "move-1");
    assert_eq!(
        result.outcome.as_ref().unwrap().event_id,
        "google:b3RoZXI:abc",
        "the id the event has in the destination"
    );
    let snapshot = last_snapshot(updates);
    let keys: Vec<_> = snapshot
        .events
        .iter()
        .map(|event| event.calendar_id.as_str())
        .collect();
    assert_eq!(
        keys,
        ["a/other"],
        "gone from the source, present in the destination"
    );
}

#[test]
fn a_series_rule_is_read_on_request_and_a_failed_read_is_kept_as_its_error() {
    let fake = serve(|path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/calendar/v3/calendars/work/events/standup" => (
            200,
            json_event(
                "standup",
                json!({"recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]}),
            ),
        ),
        _ => (404, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    store
        .store_full_sync(
            "a",
            "work",
            &[
                rich("standup_1", 1, "", EventDetails::default(), Some("standup")),
                rich("lost_1", 2, "", EventDetails::default(), Some("lost")),
            ],
            &state(),
        )
        .unwrap();
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(
        Config::new("client.apps.googleusercontent.com", "secret"),
        None,
        "brief.test.unused".into(),
        updates,
    );
    let (sync, _messages) = mpsc::channel();
    let handle = Handle {
        inner: inner.clone(),
        sync,
    };

    handle.load_series("a/work/google:d29yaw:standup_1");
    handle.load_series("a/work/google:d29yaw:standup_1");
    handle.load_series("a/work/google:d29yaw:lost_1");
    assert_eq!(
        inner.series_jobs.lock().unwrap().len(),
        2,
        "a repeated request is queued once"
    );
    while let Some(job) = inner.series_jobs.lock().unwrap().pop_front() {
        inner.run_series_job(job, &mut syncer, &mut store, &vault.0);
    }

    let snapshot = last_snapshot(drain(&receiver));
    let known = snapshot
        .series_repeat("a/work/google:d29yaw:standup_1")
        .expect("the master was read");
    assert_eq!(
        known.start_date,
        tomorrow()
            .with_timezone(&chrono_tz::Asia::Jakarta)
            .date_naive()
    );
    assert!(
        snapshot
            .series_error("a/work/google:d29yaw:standup_1")
            .is_none()
    );
    assert!(
        snapshot
            .series_repeat("a/work/google:d29yaw:lost_1")
            .is_none()
    );
    assert!(
        snapshot
            .series_error("a/work/google:d29yaw:lost_1")
            .is_some()
    );
}
