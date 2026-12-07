//! Event reminders through the create and update path: same journal, same ETag, same settling.

use super::*;
use brief_model::{EventReminders, ReminderMethod, ReminderOverride};

fn popup(minutes_before_start: u32) -> ReminderOverride {
    ReminderOverride {
        method: ReminderMethod::Popup,
        minutes_before_start,
    }
}

fn own() -> EventReminders {
    EventReminders::Custom(vec![popup(30), popup(5)])
}

fn remote_key() -> String {
    format!("a/work/{}", DRAFT_ID.replace('-', ""))
}

/// The cached event with `title`, as an update request that changes only the reminders.
fn update_reminders(
    harness: &mut support::Harness,
    event_id: &str,
    operation_id: &str,
    reminders: Option<&EventReminders>,
) -> Result<Written, WriteError> {
    let cached = harness.cached("a", event_id);

    harness.write_with_reminders(
        "a",
        operation_id,
        Change::Update {
            event: cached.google.event.clone(),
            expected_revision: cached.google.event.revision,
        },
        reminders,
    )
}

#[test]
fn a_created_event_carries_its_reminders_in_the_same_request() {
    let mut harness = harness(&["a"], "owner");

    let written = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap();

    assert_eq!(
        harness.fake.count("POST"),
        1,
        "one request, not create then patch"
    );
    assert_eq!(
        harness.cached("a", &written.event_id).google.reminders,
        Some(own())
    );
    let remote = harness.remote.lock().unwrap();
    assert_eq!(
        remote.events[&remote_key()]["reminders"]["useDefault"],
        false
    );
    assert_eq!(
        remote.events[&remote_key()]["reminders"]["overrides"][0]["minutes"],
        30
    );
}

#[test]
fn an_update_changes_reminders_only_when_given_and_following_defaults_is_a_value() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap()
        .event_id;

    harness.update("a", &event_id, "op-2", "Renamed").unwrap();
    assert_eq!(
        harness.cached("a", &event_id).google.reminders,
        Some(own()),
        "a rename without reminders leaves them as they are"
    );

    update_reminders(
        &mut harness,
        &event_id,
        "op-3",
        Some(&EventReminders::UseCalendarDefaults),
    )
    .unwrap();
    assert_eq!(
        harness.cached("a", &event_id).google.reminders,
        Some(EventReminders::UseCalendarDefaults)
    );

    update_reminders(
        &mut harness,
        &event_id,
        "op-4",
        Some(&EventReminders::Custom(Vec::new())),
    )
    .unwrap();
    assert_eq!(
        harness.cached("a", &event_id).google.reminders,
        Some(EventReminders::Custom(Vec::new())),
        "an empty own list is no reminders, not the defaults"
    );
}

#[test]
fn repeating_an_operation_id_with_reminders_never_sends_a_second_request() {
    let mut harness = harness(&["a"], "owner");
    let first = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap();

    let again = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap();

    assert_eq!(again, first);
    assert_eq!(harness.fake.count("POST"), 1);
}

#[test]
fn reminders_beyond_google_limits_are_refused_before_anything_is_journaled_or_sent() {
    let mut harness = harness(&["a"], "owner");
    let too_many = EventReminders::Custom((0..6).map(popup).collect());
    let too_early = EventReminders::Custom(vec![popup(40_321)]);

    for reminders in [&too_many, &too_early] {
        let result = harness.write_with_reminders(
            "a",
            "op-1",
            Change::Create(draft("Planning")),
            Some(reminders),
        );
        assert!(matches!(result, Err(WriteError::Invalid(_))));
    }

    assert_eq!(harness.fake.count("POST"), 0);
    assert!(harness.store.operation("op-1").unwrap().is_none());
}

#[test]
fn a_stale_reminder_edit_is_rejected_and_the_remote_reminders_stay() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap()
        .event_id;
    let seen = harness.cached("a", &event_id).google.event.clone();
    {
        // Another client changes the event after this cache read it.
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["summary"] = "Changed elsewhere".into();
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    // Pretend the cache has not heard of it: the stored etag is the old one, the revision matches.
    let result = harness.write_with_reminders(
        "a",
        "op-2",
        Change::Update {
            event: seen.clone(),
            expected_revision: seen.revision,
        },
        Some(&EventReminders::UseCalendarDefaults),
    );

    assert!(matches!(result, Err(WriteError::Stale)));
    assert_eq!(harness.state("op-2"), OperationState::Failed);
    assert_eq!(
        harness.remote.lock().unwrap().events[&remote_key()]["reminders"]["useDefault"],
        false,
        "no silent overwrite"
    );
}

#[test]
fn an_uncertain_write_with_reminders_is_settled_from_what_google_holds() {
    let mut harness = harness(&["a"], "owner");
    harness.set_writes(Writes::LoseResponse);

    let result =
        harness.write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()));
    assert!(matches!(result, Err(WriteError::Unknown)));

    harness.set_writes(Writes::Apply);
    assert!(harness.sync()[0].is_ok());

    assert_eq!(harness.state("op-1"), OperationState::Applied);
    assert_eq!(
        harness.fake.count("POST"),
        1,
        "settled by reading, never replayed"
    );
    let event_id = format!("google:d29yaw:{}", DRAFT_ID.replace('-', ""));
    assert_eq!(
        harness.cached("a", &event_id).google.reminders,
        Some(own()),
        "the reminders that Google stored reach the cache"
    );
}

#[test]
fn a_calendar_that_is_read_only_refuses_a_reminder_write() {
    let mut harness = harness(&["a"], "reader");

    let result =
        harness.write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()));

    assert!(matches!(result, Err(WriteError::ReadOnly)));
    assert_eq!(harness.fake.count("POST"), 0);
}

fn patch_query(harness: &support::Harness) -> String {
    let path = format!(
        "/calendar/v3/calendars/work/events/{}",
        DRAFT_ID.replace('-', "")
    );

    harness.fake.queries(&path).pop().unwrap()
}

#[test]
fn guests_get_an_update_notice_only_when_something_they_see_changed() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness
        .write_with_reminders("a", "op-1", Change::Create(draft("Planning")), Some(&own()))
        .unwrap()
        .event_id;

    update_reminders(
        &mut harness,
        &event_id,
        "op-2",
        Some(&EventReminders::UseCalendarDefaults),
    )
    .unwrap();
    assert!(
        patch_query(&harness).contains("sendUpdates=none"),
        "a reminders-only edit is not news to the guests"
    );

    harness.update("a", &event_id, "op-3", "Renamed").unwrap();
    assert!(
        patch_query(&harness).contains("sendUpdates=all"),
        "a new title is"
    );

    let cached = harness.cached("a", &event_id);
    let mut moved = cached.google.event.clone();
    moved.start += chrono::Duration::hours(1);
    moved.end += chrono::Duration::hours(1);
    harness
        .write_with_reminders(
            "a",
            "op-4",
            Change::Update {
                event: moved,
                expected_revision: cached.google.event.revision,
            },
            Some(&own()),
        )
        .unwrap();
    assert!(
        patch_query(&harness).contains("sendUpdates=all"),
        "a move with new reminders still notifies"
    );
}
