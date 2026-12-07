//! An event's own colour: set, clear and every way the write can go wrong.

use super::*;
use support::Harness;

fn color(
    harness: &mut Harness,
    event_id: &str,
    operation_id: &str,
    color_id: Option<&str>,
) -> Result<Written, WriteError> {
    let expected_revision = harness.cached("a", event_id).google.event.revision;
    let request = EventColorRequest {
        account_id: "a".into(),
        calendar_id: "work".into(),
        operation_id: operation_id.into(),
        event_id: event_id.into(),
        color_id: color_id.map(str::to_owned),
        expected_revision,
    };

    harness.syncer.set_event_color(
        &mut harness.store,
        &request,
        crate::sync::tests::refresh_token,
    )
}

fn remote_key() -> String {
    format!("a/work/{}", DRAFT_ID.replace('-', ""))
}

#[test]
fn a_colour_is_set_and_cleared_without_touching_the_rest_of_the_event() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");

    let written = color(&mut harness, &event_id, "op-2", Some("11")).unwrap();

    assert_eq!(written.event_id, event_id);
    let cached = harness.cached("a", &event_id);
    assert_eq!(cached.google.color_id.as_deref(), Some("11"));
    assert_eq!(cached.google.event.title, "Planning");
    assert_eq!(harness.state("op-2"), OperationState::Applied);
    assert_eq!(
        harness.remote.lock().unwrap().events[&remote_key()]["colorId"],
        "11"
    );

    color(&mut harness, &event_id, "op-3", None).unwrap();
    assert_eq!(harness.cached("a", &event_id).google.color_id, None);
    assert!(harness.remote.lock().unwrap().events[&remote_key()]["colorId"].is_null());
}

#[test]
fn repeating_a_colour_operation_never_sends_a_second_request() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    color(&mut harness, &event_id, "op-2", Some("5")).unwrap();

    // The cache moved on after the first answer; the journal answers the repeat, not a stale check.
    assert!(color(&mut harness, &event_id, "op-2", Some("5")).is_ok());

    assert_eq!(harness.fake.count("PATCH"), 1);
}

#[test]
fn a_stale_colour_write_is_refused_and_overwrites_nothing() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    let expected_revision = harness.cached("a", &event_id).google.event.revision;
    {
        // Another client changes the event; this cache has not heard of it.
        let mut remote = harness.remote.lock().unwrap();
        let mut event = remote.events[&remote_key()].clone();
        event["summary"] = "Changed elsewhere".into();
        remote.stamp(&mut event);
        remote.events.insert(remote_key(), event);
    }
    let request = EventColorRequest {
        account_id: "a".into(),
        calendar_id: "work".into(),
        operation_id: "op-2".into(),
        event_id: event_id.clone(),
        color_id: Some("4".into()),
        expected_revision,
    };

    let result = harness.syncer.set_event_color(
        &mut harness.store,
        &request,
        crate::sync::tests::refresh_token,
    );

    assert!(matches!(result, Err(WriteError::Stale)));
    assert_eq!(harness.state("op-2"), OperationState::Failed);
    let cached = harness.cached("a", &event_id);
    assert_eq!(cached.google.event.title, "Changed elsewhere");
    assert_eq!(
        cached.google.color_id, None,
        "the newer event is what the cache shows"
    );
    assert!(
        harness.remote.lock().unwrap().events[&remote_key()]
            .get("colorId")
            .is_none()
    );
}

#[test]
fn a_colour_write_whose_answer_is_lost_is_pending_then_settled_from_google() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    harness.set_writes(Writes::LoseResponse);

    let result = color(&mut harness, &event_id, "op-2", Some("9"));

    assert!(matches!(result, Err(WriteError::Unknown)));
    assert_eq!(harness.pending(), ["op-2"]);
    assert_eq!(
        harness.cached("a", &event_id).google.color_id,
        None,
        "the cache holds only what Google confirmed"
    );

    // The next sync reads the event back: the marker says the write got through.
    harness.set_writes(Writes::Apply);
    assert!(harness.sync().iter().all(Result::is_ok));
    assert_eq!(harness.state("op-2"), OperationState::Applied);
    assert!(harness.pending().is_empty());
    assert_eq!(
        harness.cached("a", &event_id).google.color_id.as_deref(),
        Some("9")
    );
    assert_eq!(harness.fake.count("PATCH"), 1, "never replayed");
}

#[test]
fn a_rejected_colour_write_fails_and_the_cache_is_unchanged() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    harness.set_writes(Writes::Reject);

    let result = color(&mut harness, &event_id, "op-2", Some("2"));

    assert!(matches!(result, Err(WriteError::Failed(_))));
    assert_eq!(harness.state("op-2"), OperationState::Failed);
    assert_eq!(harness.cached("a", &event_id).google.color_id, None);
}

#[test]
fn colours_google_does_not_offer_and_read_only_calendars_send_nothing() {
    let mut harness = harness(&["a"], "owner");
    let event_id = harness.create("a", "op-1");
    let patches = harness.fake.count("PATCH");

    for bad in ["0", "12", "", "red"] {
        let result = color(&mut harness, &event_id, "op-bad", Some(bad));
        assert!(matches!(result, Err(WriteError::Invalid(_))), "{bad}");
    }
    assert!(harness.store.operation("op-bad").unwrap().is_none());
    assert_eq!(harness.fake.count("PATCH"), patches);

    let mut reader = support::harness(&["a"], "reader");
    reader
        .store
        .store_incremental_sync("a", "work", &[change("one", "One")], "token")
        .unwrap();
    let id = reader
        .store
        .events_between(now_minus_year(), now_plus_year())
        .unwrap()[0]
        .google
        .event
        .event_id
        .clone();
    assert!(matches!(
        color(&mut reader, &id, "op-ro", Some("2")),
        Err(WriteError::ReadOnly)
    ));
    assert_eq!(reader.fake.count("PATCH"), 0);
}

fn now_minus_year() -> chrono::DateTime<chrono::Utc> {
    crate::sync::tests::now() - chrono::Duration::days(365)
}

fn now_plus_year() -> chrono::DateTime<chrono::Utc> {
    crate::sync::tests::now() + chrono::Duration::days(365)
}
