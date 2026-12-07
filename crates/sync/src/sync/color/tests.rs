//! Calendar colour writes against a fake Google and an in-memory cache. Google is never contacted.

use super::*;
use crate::sync::tests::{
    calendar, change,
    fake::{Fake, serve},
    now, refresh_token, store, syncer,
};
use serde_json::{Value, json};

const ENTRY: &str = "/calendar/v3/users/me/calendarList/work";

/// What the fake does with the colour PATCH.
#[derive(Clone, Copy)]
enum Answer {
    Apply,
    InsufficientScope,
    Down,
}

fn fake(answer: Answer) -> Fake {
    serve(move |request| match (request.path.as_str(), answer) {
        ("/token", _) => (
            200,
            json!({"access_token": format!("access-{}", request.param("refresh_token").unwrap()), "expires_in": 3600}),
        ),
        (ENTRY, Answer::Apply) => {
            let body: Value = serde_json::from_str(&request.body).unwrap();
            (
                200,
                json!({"id": "work", "accessRole": "owner", "backgroundColor": body["backgroundColor"]}),
            )
        }
        (ENTRY, Answer::InsufficientScope) => (
            403,
            json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
        ),
        _ => (503, json!({})),
    })
}

/// Two accounts that both have a calendar called `work`, each with one event.
fn seeded_store() -> Store {
    let mut store = store(&["a", "b"]);
    for account_id in ["a", "b"] {
        store
            .replace_calendars(account_id, &[calendar("work")])
            .unwrap();
        store
            .store_incremental_sync(account_id, "work", &[change("one", "One")], "token")
            .unwrap();
    }

    store
}

fn request(account_id: &str, operation_id: &str, rgb: u32) -> CalendarColorRequest {
    CalendarColorRequest {
        account_id: account_id.into(),
        calendar_id: "work".into(),
        operation_id: operation_id.into(),
        rgb,
    }
}

fn background(store: &Store, account_id: &str) -> String {
    store
        .calendars(account_id)
        .unwrap()
        .remove(0)
        .background_color
}

fn event_color(store: &Store, account_id: &str) -> u32 {
    store
        .events_between(now() - Duration::days(365), now() + Duration::days(365))
        .unwrap()
        .into_iter()
        .find(|cached| cached.account_id == account_id)
        .unwrap()
        .google
        .event
        .color
}

use chrono::Duration;

#[test]
fn a_confirmed_colour_reaches_the_cache_of_that_account_only() {
    let fake = fake(Answer::Apply);
    let (mut syncer, mut store) = (syncer(&fake), seeded_store());

    let confirmed = syncer
        .set_calendar_color(&mut store, &request("a", "op-1", 0x003366), refresh_token)
        .unwrap();

    assert_eq!(confirmed, 0x003366);
    assert_eq!(background(&store, "a"), "#003366");
    assert_eq!(event_color(&store, "a"), 0x003366);
    // The same calendar id under another account is another calendar.
    assert_eq!(background(&store, "b"), "#123456");
    assert_eq!(event_color(&store, "b"), 0x123456);
    let queries = fake.queries(ENTRY);
    assert_eq!(queries.len(), 1);
    assert!(queries[0].contains("colorRgbFormat=true"));
}

#[test]
fn a_colour_google_adjusts_is_the_one_the_cache_keeps() {
    let fake = serve(|request| match request.path.as_str() {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        _ => (200, json!({"id": "work", "backgroundColor": "#16a765"})),
    });
    let (mut syncer, mut store) = (syncer(&fake), seeded_store());

    let confirmed = syncer
        .set_calendar_color(&mut store, &request("a", "op-1", 0x17a866), refresh_token)
        .unwrap();

    assert_eq!(confirmed, 0x16a765);
    assert_eq!(background(&store, "a"), "#16a765");
}

#[test]
fn a_rejected_write_changes_nothing_and_says_why() {
    let fake = fake(Answer::InsufficientScope);
    let (mut syncer, mut store) = (syncer(&fake), seeded_store());

    let result =
        syncer.set_calendar_color(&mut store, &request("a", "op-1", 0x003366), refresh_token);

    assert!(matches!(
        result,
        Err(WriteError::Failed(Error::Google(
            brief_google::Error::InsufficientPermissions
        )))
    ));
    assert_eq!(background(&store, "a"), "#123456");
    assert_eq!(event_color(&store, "a"), 0x123456);
}

#[test]
fn an_unknown_outcome_changes_nothing_and_repeating_it_is_safe() {
    let down = fake(Answer::Down);
    let (mut syncer_down, mut store) = (syncer(&down), seeded_store());

    let result =
        syncer_down.set_calendar_color(&mut store, &request("a", "op-1", 0x003366), refresh_token);
    assert!(matches!(result, Err(WriteError::Unknown)));
    assert_eq!(
        background(&store, "a"),
        "#123456",
        "only what Google confirmed is cached"
    );

    // The same request again, once Google answers, ends in the wanted colour.
    let up = fake(Answer::Apply);
    let mut syncer_up = syncer(&up);
    syncer_up
        .set_calendar_color(&mut store, &request("a", "op-1", 0x003366), refresh_token)
        .unwrap();
    assert_eq!(background(&store, "a"), "#003366");
}

#[test]
fn nothing_is_sent_for_a_calendar_or_credential_that_is_missing() {
    let fake = fake(Answer::Apply);
    let (mut syncer, mut store) = (syncer(&fake), seeded_store());

    let mut elsewhere = request("a", "op-1", 0x003366);
    elsewhere.calendar_id = "other".into();
    assert!(matches!(
        syncer.set_calendar_color(&mut store, &elsewhere, refresh_token),
        Err(WriteError::Failed(Error::Google(
            brief_google::Error::NotFound
        )))
    ));
    assert!(matches!(
        syncer.set_calendar_color(&mut store, &request("a", "op-2", 0x003366), |_| None),
        Err(WriteError::Failed(Error::Vault))
    ));
    assert_eq!(fake.count("PATCH"), 0);
}
