//! Guests, repeat rules, Meet, availability, visibility, time zones, series edits and moves, against
//! the stateful fake Google. What the fake does with a Meet request is this repository's assumption
//! about Google, not an observation.

use super::*;
use crate::sync::tests::refresh_token;
use brief_calendar::recurrence::Repeat;
use brief_model::{
    Attendee, Availability, EditScope, EventReminders, MAX_STORED_ATTENDEES, MeetChange,
    ReminderMethod, ReminderOverride, ResponseStatus, SendUpdates, Visibility,
};
use chrono::NaiveDate;
use serde_json::{Value, json};

fn remote_key() -> String {
    format!("a/work/{}", DRAFT_ID.replace('-', ""))
}

fn body(harness: &support::Harness) -> Value {
    serde_json::from_str(&harness.fake.last_write().body).unwrap()
}

fn sent(harness: &support::Harness) -> usize {
    harness.fake.count("POST") + harness.fake.count("PATCH") + harness.fake.count("DELETE")
}

fn day(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, day).unwrap()
}

/// A series master and two of its occurrences, as Google keeps and expands them.
fn seed_series(harness: &support::Harness) {
    harness.seed(
        "a",
        "work",
        "series",
        json!({"id": "series", "etag": "\"m1\"", "summary": "Standup", "updated": "2026-09-01T00:00:00Z",
            "start": {"dateTime": "2026-10-08T09:00:00+07:00", "timeZone": "Asia/Jakarta"},
            "end": {"dateTime": "2026-10-08T09:30:00+07:00", "timeZone": "Asia/Jakarta"},
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TH", "EXDATE;TZID=Asia/Jakarta:20261029T090000"],
            "organizer": {"email": "a@example.com", "self": true}}),
    );
    for (date, stamp) in [("20261015", 10), ("20261022", 11)] {
        let id = format!("series_{date}T020000Z");
        let day = &date[6..];
        harness.seed(
            "a",
            "work",
            &id,
            json!({"id": id, "etag": format!("\"i{stamp}\""), "summary": "Standup", "recurringEventId": "series",
                "updated": "2026-09-01T00:00:00Z",
                "start": {"dateTime": format!("2026-10-{day}T09:00:00+07:00")},
                "end": {"dateTime": format!("2026-10-{day}T09:30:00+07:00")}}),
        );
    }
}

fn instance_id() -> String {
    "google:d29yaw:series_20261015T020000Z".into()
}

/// What opening the event sheet on an occurrence does: reads the series master, so a whole-series
/// write knows which version of the series the user saw.
fn load_series(harness: &mut support::Harness) {
    harness
        .syncer
        .read_series(
            &mut harness.store,
            "a",
            "work",
            &instance_id(),
            refresh_token,
        )
        .unwrap();
}

fn popup(minutes_before_start: u32) -> ReminderOverride {
    ReminderOverride {
        method: ReminderMethod::Popup,
        minutes_before_start,
    }
}

#[test]
fn guests_go_as_the_complete_list_keeping_answers_and_the_send_choice_is_passed() {
    let mut harness = harness(&["a"], "owner");
    let ann = Attendee::invitee("ann@example.com", Some("Ann"));
    let quiet = EventExtras {
        attendees: Some(vec![ann.clone()]),
        send_updates: Some(SendUpdates::None),
        ..EventExtras::default()
    };

    let created = harness
        .write_edit("a", "op-1", Change::Create(draft("Planning")), &quiet)
        .unwrap();
    let request = harness.fake.last_write();
    assert_eq!(request.param("sendUpdates"), Some("none"));
    assert_eq!(
        body(&harness)["attendees"],
        json!([{"email": "ann@example.com", "displayName": "Ann"}])
    );
    {
        // Ann answers; Google also says who organizes.
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["attendees"][0]["responseStatus"] = "accepted".into();
        event["organizer"] = json!({"email": "a@example.com", "self": true});
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    harness.sync();
    let cached = harness.cached("a", &created.written.event_id).google;
    assert_eq!(
        cached.details.attendees[0].response,
        ResponseStatus::Accepted
    );
    assert!(cached.details.organizer_is_self);

    let tell_everyone = EventExtras {
        attendees: Some(vec![
            ann.clone(),
            Attendee::invitee("bob@example.com", None),
        ]),
        send_updates: Some(SendUpdates::All),
        ..EventExtras::default()
    };
    harness
        .edit(
            "a",
            &created.written.event_id,
            "op-2",
            &tell_everyone,
            |_| {},
        )
        .unwrap();
    assert_eq!(harness.fake.last_write().param("sendUpdates"), Some("all"));
    assert_eq!(
        body(&harness)["attendees"],
        json!([
            {"email": "ann@example.com", "displayName": "Ann", "responseStatus": "accepted"},
            {"email": "bob@example.com"},
        ])
    );

    // The list is complete: dropping everyone sends an empty list, not nothing.
    let nobody = EventExtras {
        attendees: Some(Vec::new()),
        send_updates: Some(SendUpdates::None),
        ..EventExtras::default()
    };
    harness
        .edit("a", &created.written.event_id, "op-3", &nobody, |_| {})
        .unwrap();
    assert_eq!(body(&harness)["attendees"], json!([]));
    // A save that names no guests leaves them alone.
    harness
        .edit(
            "a",
            &created.written.event_id,
            "op-4",
            &EventExtras::default(),
            |event| event.title = "Renamed".into(),
        )
        .unwrap();
    assert!(body(&harness).get("attendees").is_none());
}

#[test]
fn a_default_write_tells_guests_only_when_they_would_see_a_change() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");

    harness.update("a", &event_id, "op-2", "Renamed").unwrap();
    assert_eq!(harness.fake.last_write().param("sendUpdates"), Some("all"));

    let reminders_only = EventExtras {
        reminders: Some(EventReminders::Custom(vec![popup(10)])),
        ..EventExtras::default()
    };
    harness
        .edit("a", &event_id, "op-3", &reminders_only, |_| {})
        .unwrap();
    assert_eq!(harness.fake.last_write().param("sendUpdates"), Some("none"));

    let meet = EventExtras {
        meet: Some(MeetChange::Add),
        ..EventExtras::default()
    };
    harness.edit("a", &event_id, "op-4", &meet, |_| {}).unwrap();
    assert_eq!(harness.fake.last_write().param("sendUpdates"), Some("all"));
}

#[test]
fn bad_guest_lists_are_refused_before_anything_is_sent_or_journaled() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    let before = sent(&harness);
    let attempt = |harness: &mut support::Harness, operation: &str, list: Vec<Attendee>| {
        harness.edit(
            "a",
            &event_id,
            operation,
            &EventExtras {
                attendees: Some(list),
                ..EventExtras::default()
            },
            |_| {},
        )
    };

    let invalid = attempt(
        &mut harness,
        "bad-email",
        vec![Attendee::invitee("nobody", None)],
    );
    assert!(matches!(invalid, Err(WriteError::Invalid(_))));
    let crowd = (0..=MAX_STORED_ATTENDEES)
        .map(|number| Attendee::invitee(&format!("guest{number}@example.com"), None))
        .collect();
    assert!(matches!(
        attempt(&mut harness, "crowd", crowd),
        Err(WriteError::Invalid(message)) if message.contains("50")
    ));

    // Someone else's meeting: only the organizer changes the list.
    {
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["organizer"] = json!({"email": "boss@example.com"});
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    harness.sync();
    let invited = attempt(
        &mut harness,
        "not-organizer",
        vec![Attendee::invitee("new@example.com", None)],
    );
    assert!(matches!(
        invited,
        Err(WriteError::Invalid(message)) if message.contains("organizer")
    ));
    // Keeping the list as it is needs no organizer.
    assert!(attempt(&mut harness, "unchanged", Vec::new()).is_ok());

    // A list Google left incomplete cannot be edited at all.
    {
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["attendeesOmitted"] = true.into();
        event["organizer"] = json!({"email": "a@example.com", "self": true});
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    harness.sync();
    assert!(matches!(
        attempt(&mut harness, "omitted", vec![Attendee::invitee("new@example.com", None)]),
        Err(WriteError::Invalid(message)) if message.contains("more guests")
    ));

    assert_eq!(
        sent(&harness),
        before + 1,
        "only the unchanged list was sent"
    );
    for refused in ["bad-email", "crowd", "not-organizer", "omitted"] {
        assert!(
            harness.store.operation(refused).unwrap().is_none(),
            "{refused}"
        );
    }
}

#[test]
fn a_meet_is_requested_with_the_operation_id_read_back_and_removed() {
    let mut harness = harness(&["a"], "owner");
    let add = EventExtras {
        meet: Some(MeetChange::Add),
        ..EventExtras::default()
    };

    let created = harness
        .write_edit("a", "op-1", Change::Create(draft("Planning")), &add)
        .unwrap();
    let request = harness.fake.last_write();
    assert_eq!(request.param("conferenceDataVersion"), Some("1"));
    assert_eq!(
        body(&harness)["conferenceData"]["createRequest"],
        json!({"requestId": "op-1", "conferenceSolutionKey": {"type": "hangoutsMeet"}})
    );
    let details = harness
        .cached("a", &created.written.event_id)
        .google
        .details;
    assert_eq!(
        details.meet_link.as_deref(),
        Some("https://meet.google.com/aaa-bbbb-ccc")
    );

    let again = harness.edit("a", &created.written.event_id, "op-2", &add, |_| {});
    assert!(matches!(again, Err(WriteError::Invalid(message)) if message.contains("video call")));

    let remove = EventExtras {
        meet: Some(MeetChange::Remove),
        ..EventExtras::default()
    };
    harness
        .edit("a", &created.written.event_id, "op-3", &remove, |_| {})
        .unwrap();
    assert_eq!(
        harness.fake.last_write().param("conferenceDataVersion"),
        Some("1")
    );
    assert_eq!(body(&harness)["conferenceData"], Value::Null);
    let details = harness
        .cached("a", &created.written.event_id)
        .google
        .details;
    assert_eq!(details.meet_link, None);

    let nothing_to_remove = harness.edit("a", &created.written.event_id, "op-4", &remove, |_| {});
    assert!(matches!(nothing_to_remove, Err(WriteError::Invalid(_))));
}

#[test]
fn availability_and_visibility_are_written_and_read_back() {
    let mut harness = harness(&["a"], "owner");
    let extras = EventExtras {
        availability: Some(Availability::Free),
        visibility: Some(Visibility::Private),
        ..EventExtras::default()
    };

    let created = harness
        .write_edit("a", "op-1", Change::Create(draft("Planning")), &extras)
        .unwrap();

    assert_eq!(body(&harness)["transparency"], "transparent");
    assert_eq!(body(&harness)["visibility"], "private");
    let details = harness
        .cached("a", &created.written.event_id)
        .google
        .details;
    assert_eq!(details.availability, Availability::Free);
    assert_eq!(details.visibility, Visibility::Private);

    // An edit that names neither leaves them as they are.
    harness
        .update("a", &created.written.event_id, "op-2", "Renamed")
        .unwrap();
    assert!(body(&harness).get("transparency").is_none());
    assert_eq!(
        harness
            .cached("a", &created.written.event_id)
            .google
            .details
            .availability,
        Availability::Free
    );
}

#[test]
fn reminder_caps_are_refused_with_a_message_and_nothing_is_sent() {
    let mut harness = harness(&["a"], "owner");
    let attempt = |harness: &mut support::Harness, operation: &str, reminders: EventReminders| {
        harness.write_edit(
            "a",
            operation,
            Change::Create(draft("Planning")),
            &EventExtras {
                reminders: Some(reminders),
                ..EventExtras::default()
            },
        )
    };

    let six = EventReminders::Custom((1..=6).map(popup).collect());
    assert!(matches!(
        attempt(&mut harness, "six", six),
        Err(WriteError::Invalid(message)) if message.contains('5')
    ));
    let too_early = EventReminders::Custom(vec![popup(40_321)]);
    assert!(matches!(
        attempt(&mut harness, "early", too_early),
        Err(WriteError::Invalid(message)) if message.contains("four weeks")
    ));

    assert_eq!(sent(&harness), 0);
    assert!(harness.store.operation("six").unwrap().is_none());
    let allowed = EventReminders::Custom((1..=5).map(popup).chain([]).collect());
    assert!(attempt(&mut harness, "five", allowed).is_ok());
    let limit = EventReminders::Custom(vec![popup(40_320)]);
    let mut second = draft("Second");
    second.event_id = "11111111-2222-4333-8444-555555555555".into();
    assert!(
        harness
            .write_edit(
                "a",
                "limit",
                Change::Create(second),
                &EventExtras {
                    reminders: Some(limit),
                    ..EventExtras::default()
                },
            )
            .is_ok()
    );
}

#[test]
fn an_events_own_time_zone_is_written_and_kept_and_an_unknown_one_is_refused() {
    let mut harness = harness(&["a"], "owner");
    let mut event = draft("Call");
    event.timezone = "America/New_York".into();

    let created = harness
        .write_edit("a", "op-1", Change::Create(event), &EventExtras::default())
        .unwrap();

    assert_eq!(body(&harness)["start"]["timeZone"], "America/New_York");
    assert_eq!(body(&harness)["end"]["timeZone"], "America/New_York");
    assert_eq!(
        harness
            .cached("a", &created.written.event_id)
            .google
            .event
            .timezone,
        "America/New_York"
    );

    let mut nowhere = draft("Call");
    nowhere.event_id = "11111111-2222-4333-8444-555555555555".into();
    nowhere.timezone = "Mars/Olympus".into();
    let before = sent(&harness);
    let refused = harness.write_edit(
        "a",
        "op-2",
        Change::Create(nowhere),
        &EventExtras::default(),
    );
    assert!(matches!(refused, Err(WriteError::Invalid(message)) if message.contains("time zone")));
    assert_eq!(sent(&harness), before);
}

#[test]
fn a_repeating_create_is_not_cached_as_an_event_and_asks_for_a_resync() {
    let mut harness = harness(&["a"], "owner");
    harness.sync();
    assert!(harness.store.sync_state("a", "work").unwrap().is_some());
    let extras = EventExtras {
        repeat: Some(Repeat::weekly_on(day(15))),
        ..EventExtras::default()
    };

    let outcome = harness
        .write_edit("a", "op-1", Change::Create(draft("Standup")), &extras)
        .unwrap();

    assert_eq!(
        body(&harness)["recurrence"],
        json!(["RRULE:FREQ=WEEKLY;BYDAY=TH"])
    );
    assert!(outcome.resync);
    assert_eq!(harness.state("op-1"), OperationState::Applied);
    assert!(
        harness
            .store
            .event("a", "work", &outcome.written.event_id)
            .unwrap()
            .is_none(),
        "a series master is not an event of the cache"
    );
    assert!(harness.store.sync_state("a", "work").unwrap().is_none());
    let series = harness.store.series().unwrap();
    let record = &series[&("a".into(), "work".into(), DRAFT_ID.replace('-', ""))];
    assert_eq!(record.recurrence, ["RRULE:FREQ=WEEKLY;BYDAY=TH"]);
    assert_eq!(record.start_date, day(15));
    assert_eq!(record.timezone, "Asia/Jakarta");

    // The same operation id never creates a second series.
    harness
        .write_edit("a", "op-1", Change::Create(draft("Standup")), &extras)
        .unwrap();
    assert_eq!(harness.fake.count("POST"), 1);
}

#[test]
fn an_invalid_repeat_is_refused_before_anything_is_sent() {
    let mut harness = harness(&["a"], "owner");
    let mut rule = Repeat::daily();
    rule.interval = 0;

    let refused = harness.write_edit(
        "a",
        "op-1",
        Change::Create(draft("Standup")),
        &EventExtras {
            repeat: Some(rule),
            ..EventExtras::default()
        },
    );

    assert!(matches!(refused, Err(WriteError::Invalid(_))));
    assert_eq!(sent(&harness), 0);
}

#[test]
fn the_whole_series_is_patched_on_its_master_without_times_and_keeps_its_exceptions() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();
    load_series(&mut harness);
    let extras = EventExtras {
        repeat: Some(Repeat::every_two_weeks_on(day(8))),
        send_updates: Some(SendUpdates::None),
        scope: EditScope::AllInSeries,
        ..EventExtras::default()
    };

    let outcome = harness
        .edit("a", &instance_id(), "op-1", &extras, |event| {
            event.title = "Daily sync".into()
        })
        .unwrap();

    let request = harness.fake.last_write();
    assert_eq!(request.method, "PATCH");
    assert!(request.path.ends_with("/events/series"), "{}", request.path);
    assert_eq!(
        request.if_match, "\"m1\"",
        "the master's etag, read just before"
    );
    assert_eq!(request.param("sendUpdates"), Some("none"));
    let sent_body = body(&harness);
    assert_eq!(sent_body["summary"], "Daily sync");
    assert!(sent_body.get("start").is_none() && sent_body.get("end").is_none());
    assert!(
        sent_body.get("description").is_none() && sent_body.get("location").is_none(),
        "the text the user did not change is not sent"
    );
    assert_eq!(
        sent_body["recurrence"],
        json!([
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TH",
            "EXDATE;TZID=Asia/Jakarta:20261029T090000"
        ])
    );
    assert!(outcome.resync);
    assert!(harness.store.sync_state("a", "work").unwrap().is_none());
    let series = harness.store.series().unwrap();
    assert_eq!(
        series[&("a".into(), "work".into(), "series".into())].recurrence[0],
        "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TH"
    );
}

#[test]
fn a_series_edit_is_refused_when_it_would_change_the_times_or_the_scope_does_not_fit() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    let single = harness.create("a", "single");
    harness.sync();
    let whole = |extras: EventExtras| EventExtras {
        scope: EditScope::AllInSeries,
        ..extras
    };
    let before = sent(&harness);

    let later = harness.edit(
        "a",
        &instance_id(),
        "later",
        &whole(EventExtras::default()),
        |event| {
            event.start += chrono::Duration::hours(1);
            event.end += chrono::Duration::hours(1);
        },
    );
    assert!(matches!(later, Err(WriteError::Invalid(message)) if message.contains("time")));

    let not_a_series = harness.edit(
        "a",
        &single,
        "single-series",
        &whole(EventExtras::default()),
        |_| {},
    );
    assert!(
        matches!(not_a_series, Err(WriteError::Invalid(message)) if message.contains("series"))
    );

    let one_occurrence = EventExtras {
        repeat: Some(Repeat::daily()),
        ..EventExtras::default()
    };
    let wrong_scope = harness.edit("a", &instance_id(), "wrong", &one_occurrence, |_| {});
    assert!(
        matches!(wrong_scope, Err(WriteError::Invalid(message)) if message.contains("all events in the series"))
    );

    assert_eq!(sent(&harness), before);
    for refused in ["later", "single-series", "wrong"] {
        assert!(
            harness.store.operation(refused).unwrap().is_none(),
            "{refused}"
        );
    }
}

#[test]
fn one_occurrence_keeps_its_own_id_and_never_touches_the_master() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();

    let outcome = harness
        .edit(
            "a",
            &instance_id(),
            "op-1",
            &EventExtras::default(),
            |event| event.title = "Moved standup".into(),
        )
        .unwrap();

    let request = harness.fake.last_write();
    assert!(
        request.path.ends_with("/events/series%5F20261015T020000Z"),
        "{}",
        request.path
    );
    assert!(!outcome.resync);
    assert_eq!(outcome.written.event_id, instance_id());
}

#[test]
fn a_series_rule_is_read_and_kept_without_writing() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();

    harness
        .syncer
        .read_series(
            &mut harness.store,
            "a",
            "work",
            &instance_id(),
            refresh_token,
        )
        .unwrap();

    let series = harness.store.series().unwrap();
    let record = &series[&("a".into(), "work".into(), "series".into())];
    assert_eq!(record.recurrence[0], "RRULE:FREQ=WEEKLY;BYDAY=TH");
    assert_eq!(record.start_date, day(8));
    assert_eq!(record.timezone, "Asia/Jakarta");
    assert_eq!(sent(&harness), 0);
}

#[test]
fn a_move_goes_to_a_calendar_of_the_same_account_and_the_cache_follows_once_google_confirms() {
    let mut harness = harness(&["a"], "owner");
    harness.add_calendar("other", "owner");
    let event_id = harness.create("a", "op-1");

    let moved = harness.move_event("a", "op-2", &event_id, "other").unwrap();

    let request = harness.fake.last_write();
    assert!(request.path.ends_with("/move"), "{}", request.path);
    assert_eq!(request.param("destination"), Some("other"));
    assert_eq!(request.param("sendUpdates"), Some("none"));
    let provider_id = DRAFT_ID.replace('-', "");
    assert_eq!(
        moved.event_id,
        brief_google::event_id_for("other", &provider_id)
    );
    assert!(
        harness
            .store
            .event("a", "work", &event_id)
            .unwrap()
            .is_none()
    );
    assert!(
        harness
            .store
            .event("a", "other", &moved.event_id)
            .unwrap()
            .is_some()
    );
    assert_eq!(harness.state("op-2"), OperationState::Applied);

    // The same operation id answers from the journal and moves nothing twice.
    let again = harness.move_event("a", "op-2", &event_id, "other").unwrap();
    assert_eq!(again, moved);
    assert_eq!(harness.fake.count("POST"), 2, "the create and one move");
}

#[test]
fn a_move_whose_answer_was_lost_is_settled_from_both_calendars_never_replayed() {
    let mut harness = harness(&["a"], "owner");
    harness.add_calendar("other", "owner");
    let event_id = harness.create("a", "op-1");
    harness.set_writes(Writes::LoseResponse);

    let result = harness.move_event("a", "op-2", &event_id, "other");

    assert!(matches!(result, Err(WriteError::Unknown)));
    assert_eq!(harness.pending(), ["op-2"]);
    harness.set_writes(Writes::Apply);
    let posts = harness.fake.count("POST");

    harness.sync();

    assert_eq!(harness.state("op-2"), OperationState::Applied);
    let moved_id = brief_google::event_id_for("other", &DRAFT_ID.replace('-', ""));
    assert!(
        harness
            .store
            .event("a", "other", &moved_id)
            .unwrap()
            .is_some()
    );
    assert!(
        harness
            .store
            .event("a", "work", &event_id)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        harness.fake.count("POST"),
        posts,
        "settling reads, it does not move again"
    );

    // A move that never reached Google is settled as not applied and the event stays where it was.
    let stay = harness.create_second("a", "op-3");
    harness.set_writes(Writes::Drop);
    assert!(harness.move_event("a", "op-4", &stay, "other").is_err());
    harness.set_writes(Writes::Apply);
    harness.sync();
    assert!(harness.store.event("a", "work", &stay).unwrap().is_some());
}

#[test]
fn moves_that_cannot_be_made_are_refused_and_say_why() {
    let mut harness = harness(&["a"], "owner");
    harness.add_calendar("other", "owner");
    harness.add_calendar("reader", "reader");
    seed_series(&harness);
    let event_id = harness.create("a", "op-1");
    harness.sync();
    let before = sent(&harness);

    let elsewhere = harness.move_event("a", "to-b", &event_id, "someone-elses");
    assert!(
        matches!(elsewhere, Err(WriteError::Invalid(message)) if message.contains("same Google account"))
    );
    let same = harness.move_event("a", "same", &event_id, "work");
    assert!(matches!(same, Err(WriteError::Invalid(_))));
    let read_only = harness.move_event("a", "reader", &event_id, "reader");
    assert!(matches!(read_only, Err(WriteError::ReadOnly)));
    let occurrence = harness.move_event("a", "series", &instance_id(), "other");
    assert!(
        matches!(occurrence, Err(WriteError::Invalid(message)) if message.contains("repeating"))
    );
    let stale = {
        let cached = harness.cached("a", &event_id).google.event;
        let request = MoveRequest {
            account_id: "a".into(),
            calendar_id: "work".into(),
            destination_calendar_id: "other".into(),
            operation_id: "stale".into(),
            event_id: event_id.clone(),
            expected_revision: cached.revision + 1,
            send_updates: SendUpdates::All,
        };

        harness
            .syncer
            .move_event(&mut harness.store, &request, refresh_token)
    };
    assert!(matches!(stale, Err(WriteError::Stale)));

    assert_eq!(sent(&harness), before);
    for refused in ["to-b", "same", "reader", "series", "stale"] {
        assert!(
            harness.store.operation(refused).unwrap().is_none(),
            "{refused}"
        );
    }
}

/// A series whose first occurrence differs from its master: its own title, text and a guest less.
fn seed_exception(harness: &support::Harness) {
    seed_series(harness);
    let guest = |email: &str| json!({"email": email, "responseStatus": "accepted"});
    let organizer = json!({"email": "a@example.com", "organizer": true, "self": true, "responseStatus": "accepted"});
    harness.seed(
        "a",
        "work",
        "series",
        json!({"id": "series", "etag": "\"m1\"", "summary": "Standup", "updated": "2026-09-01T00:00:00Z",
            "description": "Daily notes", "location": "Room 1",
            "start": {"dateTime": "2026-10-08T09:00:00+07:00", "timeZone": "Asia/Jakarta"},
            "end": {"dateTime": "2026-10-08T09:30:00+07:00", "timeZone": "Asia/Jakarta"},
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TH"],
            "organizer": {"email": "a@example.com", "self": true},
            "attendees": [organizer.clone(), guest("ann@example.com"), guest("bob@example.com")]}),
    );
    harness.seed(
        "a",
        "work",
        "series_20261015T020000Z",
        json!({"id": "series_20261015T020000Z", "etag": "\"i10\"", "summary": "Standup (moved)",
            "description": "Today only", "location": "Annex", "recurringEventId": "series",
            "updated": "2026-09-01T00:00:00Z",
            "start": {"dateTime": "2026-10-15T09:00:00+07:00"},
            "end": {"dateTime": "2026-10-15T09:30:00+07:00"},
            "organizer": {"email": "a@example.com", "self": true},
            "attendees": [organizer, guest("ann@example.com")]}),
    );
}

fn master_in_google(harness: &support::Harness) -> Value {
    harness.remote.lock().unwrap().events["a/work/series"].clone()
}

#[test]
fn a_series_patch_never_copies_an_exceptions_own_text_or_guests_onto_the_master() {
    let mut harness = harness(&["a"], "owner");
    seed_exception(&harness);
    harness.sync();
    load_series(&mut harness);
    let whole = |extras: EventExtras| EventExtras {
        scope: EditScope::AllInSeries,
        send_updates: Some(SendUpdates::None),
        ..extras
    };

    // An unrelated change to every event: the occurrence's text and guests are not part of it.
    harness
        .edit(
            "a",
            &instance_id(),
            "op-1",
            &whole(EventExtras {
                meet: Some(MeetChange::Add),
                ..EventExtras::default()
            }),
            |_| {},
        )
        .unwrap();
    let sent_body = body(&harness);
    for key in [
        "summary",
        "description",
        "location",
        "attendees",
        "start",
        "end",
    ] {
        assert!(sent_body.get(key).is_none(), "{key} was sent: {sent_body}");
    }
    assert!(sent_body["conferenceData"].get("createRequest").is_some());
    let master = master_in_google(&harness);
    assert_eq!(master["summary"], "Standup");
    assert_eq!(master["description"], "Daily notes");
    assert_eq!(master["location"], "Room 1");
    assert_eq!(master["attendees"].as_array().unwrap().len(), 3);

    // A guest added and the title changed: those are sent, on top of the master's own guests.
    let wanted = ["a@example.com", "ann@example.com", "cy@example.com"]
        .map(|email| Attendee::invitee(email, None))
        .to_vec();
    harness
        .edit(
            "a",
            &instance_id(),
            "op-2",
            &whole(EventExtras {
                attendees: Some(wanted),
                ..EventExtras::default()
            }),
            |event| event.title = "Renamed".into(),
        )
        .unwrap();
    let sent_body = body(&harness);
    assert_eq!(sent_body["summary"], "Renamed");
    assert!(
        sent_body.get("description").is_none() && sent_body.get("location").is_none(),
        "{sent_body}"
    );
    let guests: Vec<&str> = sent_body["attendees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|guest| guest["email"].as_str().unwrap())
        .collect();
    assert_eq!(
        guests,
        [
            "a@example.com",
            "ann@example.com",
            "bob@example.com",
            "cy@example.com"
        ],
        "the master keeps Bob, whom the user did not touch"
    );
}

#[test]
fn a_whole_series_write_is_stale_when_the_master_changed_since_the_user_saw_it() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();
    load_series(&mut harness);
    {
        // Someone else edits the series in Google.
        let mut remote = harness.remote.lock().unwrap();
        let mut master = remote.events["a/work/series"].clone();
        master["summary"] = "Edited elsewhere".into();
        remote.stamp(&mut master);
        remote.events.insert("a/work/series".into(), master);
    }
    let extras = EventExtras {
        scope: EditScope::AllInSeries,
        ..EventExtras::default()
    };
    let before = sent(&harness);

    let stale = harness.edit("a", &instance_id(), "op-1", &extras, |event| {
        event.title = "Mine".into()
    });

    assert!(matches!(stale, Err(WriteError::Stale)), "{stale:?}");
    assert_eq!(sent(&harness), before, "nothing was sent");
    assert_eq!(harness.state("op-1"), OperationState::Failed);
    let series = harness.store.series().unwrap();
    let known = &series[&("a".into(), "work".into(), "series".into())];
    assert_ne!(known.etag, "\"m1\"", "the newer master is kept");
    assert!(
        harness.store.sync_state("a", "work").unwrap().is_none(),
        "the next sync reads the occurrences again"
    );

    // Having seen the newer series, saving again goes through, under the master's current etag.
    harness
        .edit("a", &instance_id(), "op-2", &extras, |event| {
            event.title = "Mine".into()
        })
        .unwrap();
    assert_eq!(harness.fake.last_write().if_match, known.etag);
}

#[test]
fn a_whole_series_write_before_the_series_was_read_is_stale_once_and_then_goes_through() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();
    let extras = EventExtras {
        scope: EditScope::AllInSeries,
        ..EventExtras::default()
    };

    let first = harness.edit("a", &instance_id(), "op-1", &extras, |event| {
        event.title = "Mine".into()
    });
    assert!(matches!(first, Err(WriteError::Stale)));
    assert_eq!(harness.fake.count("PATCH"), 0);

    harness
        .edit("a", &instance_id(), "op-2", &extras, |event| {
            event.title = "Mine".into()
        })
        .unwrap();
    assert_eq!(harness.fake.count("PATCH"), 1);
}

#[test]
fn a_storage_error_after_google_accepted_a_write_is_unknown_and_settled_later_never_resent() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    harness.store.break_write_journal();

    let result = harness.update("a", &event_id, "op-2", "Renamed");

    assert!(matches!(result, Err(WriteError::Unknown)), "{result:?}");
    assert_eq!(
        harness.remote.lock().unwrap().events[&remote_key()]["summary"],
        "Renamed",
        "Google has it"
    );
    assert_eq!(harness.state("op-2"), OperationState::Pending);
    assert_eq!(
        harness.cached("a", &event_id).google.event.title,
        "Planning"
    );
    let patches = harness.fake.count("PATCH");

    harness.store.mend_write_journal();
    harness.update("a", &event_id, "op-2", "Renamed").unwrap();

    assert_eq!(harness.fake.count("PATCH"), patches, "never sent twice");
    assert_eq!(harness.state("op-2"), OperationState::Applied);
    assert_eq!(harness.cached("a", &event_id).google.event.title, "Renamed");
}

#[test]
fn a_series_rule_and_the_dropped_token_are_written_with_the_journal_or_not_at_all() {
    let mut harness = harness(&["a"], "owner");
    seed_series(&harness);
    harness.sync();
    load_series(&mut harness);
    harness.store.break_write_journal();
    let extras = EventExtras {
        repeat: Some(Repeat::every_two_weeks_on(day(8))),
        scope: EditScope::AllInSeries,
        ..EventExtras::default()
    };

    let result = harness.edit("a", &instance_id(), "op-1", &extras, |_| {});

    assert!(matches!(result, Err(WriteError::Unknown)), "{result:?}");
    let series = harness.store.series().unwrap();
    assert_eq!(
        series[&("a".into(), "work".into(), "series".into())].recurrence[0],
        "RRULE:FREQ=WEEKLY;BYDAY=TH",
        "the new rule is not kept without the journal entry"
    );
    assert!(
        harness.store.sync_state("a", "work").unwrap().is_some(),
        "the sync token stays"
    );
}

#[test]
fn guests_listed_without_the_organizer_keep_them_and_a_guests_note_is_echoed() {
    let mut harness = harness(&["a"], "owner");
    harness.seed(
        "a",
        "work",
        "review",
        json!({"id": "review", "etag": "\"r1\"", "summary": "Review", "updated": "2026-09-01T00:00:00Z",
            "start": {"dateTime": "2026-10-15T09:00:00+07:00"}, "end": {"dateTime": "2026-10-15T10:00:00+07:00"},
            "organizer": {"email": "a@example.com", "self": true},
            "attendees": [
                {"email": "a@example.com", "organizer": true, "self": true, "responseStatus": "accepted"},
                {"email": "ann@example.com", "responseStatus": "tentative", "comment": "late", "additionalGuests": 1},
            ]}),
    );
    harness.sync();
    let extras = EventExtras {
        attendees: Some(vec![Attendee::invitee("ann@example.com", None)]),
        ..EventExtras::default()
    };

    harness
        .edit("a", "google:d29yaw:review", "op-1", &extras, |_| {})
        .unwrap();

    assert_eq!(
        harness.fake.last_write().param("sendUpdates"),
        Some("none"),
        "leaving out the organizer is not a change guests are told about"
    );
    assert_eq!(
        body(&harness)["attendees"],
        json!([
            {"email": "a@example.com", "responseStatus": "accepted"},
            {"email": "ann@example.com", "responseStatus": "tentative", "comment": "late", "additionalGuests": 1},
        ])
    );
}

#[test]
fn an_operation_id_used_for_another_change_is_refused_instead_of_answering_with_its_outcome() {
    let mut harness = harness(&["a", "b"], "owner");
    let event_id = harness.create("a", "op-1");
    let second = harness.create_second("a", "op-3");
    harness.add_calendar("other", "owner");
    harness.add_calendar("third", "owner");
    harness.move_event("a", "op-2", &event_id, "other").unwrap();
    let before = sent(&harness);

    let other_kind = harness.update("a", &second, "op-1", "Renamed");
    let other_account = harness.write("b", "op-1", Change::Create(draft("Planning")));
    let other_destination = harness.move_event("a", "op-2", &event_id, "third");
    let not_a_move = harness.update("a", &second, "op-2", "Renamed");

    for refused in [other_kind, other_account] {
        assert!(
            matches!(refused, Err(WriteError::Invalid(_))),
            "{refused:?}"
        );
    }
    assert!(matches!(other_destination, Err(WriteError::Invalid(_))));
    assert!(matches!(not_a_move, Err(WriteError::Invalid(_))));
    assert_eq!(sent(&harness), before);
    // The same change with the same id still answers from the journal.
    assert!(harness.move_event("a", "op-2", &event_id, "other").is_ok());
}

#[test]
fn only_the_organizer_can_move_an_event_and_nothing_is_sent_or_journaled_otherwise() {
    let mut harness = harness(&["a"], "owner");
    harness.add_calendar("other", "owner");
    let event_id = harness.create("a", "op-1");
    {
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["organizer"] = json!({"email": "boss@example.com"});
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    harness.sync();
    let before = sent(&harness);

    let refused = harness.move_event("a", "op-2", &event_id, "other");

    assert!(
        matches!(&refused, Err(WriteError::Invalid(message)) if message.contains("organizer")),
        "{refused:?}"
    );
    assert_eq!(sent(&harness), before);
    assert!(harness.store.operation("op-2").unwrap().is_none());
}
