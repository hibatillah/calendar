//! Calendar settings and colour writes through the service. The fake Google, the in-memory cache
//! and the test-owned Credential Manager service stand in for the real ones: these tests show how
//! the service behaves, not what Google does with a colour.

use super::*;
use crate::service::snapshot::AccountExtras;
use brief_calendar::CalendarEvent;
use brief_google::{Calendar, EventChange, GoogleEvent};
use brief_sync::{CalendarColorRequest, EventColorRequest, SyncState};
use chrono::Timelike;

const LIST_AND_EVENTS_EDITABLE: &str = "https://www.googleapis.com/auth/calendar.calendarlist https://www.googleapis.com/auth/calendar.events";
const ENTRY: &str = "/calendar/v3/users/me/calendarList/work";
const EVENT: &str = "/calendar/v3/calendars/work/events/one";

fn calendar(id: &str, role: &str, primary: bool) -> Calendar {
    Calendar {
        id: id.into(),
        summary: id.into(),
        primary,
        access_role: role.into(),
        background_color: "#112233".into(),
        time_zone: "Asia/Jakarta".into(),
    }
}

fn seed_calendars(store: &mut Store, account_id: &str, calendars: &[Calendar]) {
    store.replace_calendars(account_id, calendars).unwrap();
    for calendar in calendars {
        let state = SyncState {
            sync_token: "token".into(),
            window_start: Utc::now() - Duration::days(30),
            window_end: Utc::now() + Duration::days(180),
        };
        store
            .store_full_sync(account_id, &calendar.id, &[], &state)
            .unwrap();
    }
}

/// Inside the cache window that `publish` computes from the real clock.
fn tomorrow() -> DateTime<Utc> {
    (Utc::now() + Duration::days(1)).with_nanosecond(0).unwrap()
}

fn event_change(calendar_id: &str, provider_id: &str, color_id: Option<&str>) -> EventChange {
    let start = tomorrow();
    let encoded = base64_calendar_id(calendar_id);

    EventChange::Upsert(Box::new(GoogleEvent {
        event: CalendarEvent {
            event_id: format!("google:{encoded}:{provider_id}"),
            calendar_id: calendar_id.into(),
            title: provider_id.into(),
            start,
            end: start + Duration::hours(1),
            timezone: "Asia/Jakarta".into(),
            all_day: false,
            description: String::new(),
            location: String::new(),
            color: 0x112233,
            revision: 1,
            read_only: false,
        },
        etag: "\"1\"".into(),
        recurring_event_id: None,
        operation_id: None,
        color_id: color_id.map(str::to_owned),
        reminders: None,
        details: Default::default(),
    }))
}

/// Only the calendar ids these tests use, in the form the cache stores (URL-safe base64).
fn base64_calendar_id(calendar_id: &str) -> &'static str {
    match calendar_id {
        "work" => "d29yaw",
        "main" => "bWFpbg",
        "side" => "c2lkZQ",
        other => panic!("add {other} to the test helper"),
    }
}

fn seed_event(
    store: &mut Store,
    account_id: &str,
    calendar_id: &str,
    provider_id: &str,
    color_id: Option<&str>,
) {
    store
        .store_incremental_sync(
            account_id,
            calendar_id,
            &[event_change(calendar_id, provider_id, color_id)],
            "token",
        )
        .unwrap();
}

fn snapshot_of(store: &Store, vault: &TestVault, preferences: &CalendarPreferences) -> Snapshot {
    build_snapshot(
        store,
        &vault.0,
        &HashMap::new(),
        preferences,
        true,
        Utc::now(),
    )
    .unwrap()
}

fn work_handle() -> (Arc<Inner>, Receiver<Update>) {
    let (updates, receiver) = async_channel::unbounded();

    (
        Inner::new(None, None, "brief.test.unused".into(), updates),
        receiver,
    )
}

fn color_request(account_id: &str, operation_id: &str, rgb: u32) -> CalendarColorRequest {
    CalendarColorRequest {
        account_id: account_id.into(),
        calendar_id: "work".into(),
        operation_id: operation_id.into(),
        rgb,
    }
}

fn event_color_request(operation_id: &str, color_id: Option<&str>) -> EventColorRequest {
    EventColorRequest {
        account_id: "a".into(),
        calendar_id: "work".into(),
        operation_id: operation_id.into(),
        event_id: "google:d29yaw:one".into(),
        color_id: color_id.map(str::to_owned),
        expected_revision: 1,
    }
}

fn drain(receiver: &Receiver<Update>) -> Vec<Update> {
    let mut updates = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        updates.push(update);
    }

    updates
}

/// The next snapshot that satisfies `wanted`; saving and publishing happen on another thread.
fn wait_for_snapshot(receiver: &Receiver<Update>, wanted: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        match receiver.try_recv() {
            Ok(Update::Snapshot(snapshot)) if wanted(&snapshot) => return snapshot,
            Ok(_) => {}
            Err(_) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the expected snapshot never arrived"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}

/// The saved file once it satisfies `wanted`; the save happens on another thread.
fn wait_for_saved(
    directory: &std::path::Path,
    wanted: impl Fn(&CalendarPreferences) -> bool,
) -> CalendarPreferences {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Some(saved) = brief_platform::calendar_preferences::load_from(directory)
            && wanted(&saved)
        {
            return saved;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the settings were never saved"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn fake_for_colours(entry: u16, event: u16) -> Fake {
    serve(move |path, query_and_body| {
        // The request body follows the query string after an `&`.
        let body: Value = query_and_body
            .find('{')
            .and_then(|start| serde_json::from_str(&query_and_body[start..]).ok())
            .unwrap_or(Value::Null);
        match path {
            "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
            ENTRY if entry == 200 => (
                200,
                json!({"id": "work", "accessRole": "owner", "backgroundColor": body["backgroundColor"]}),
            ),
            ENTRY => (
                entry,
                json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
            ),
            EVENT if event == 200 => (
                200,
                json!({"id": "one", "etag": "\"2\"", "summary": "one", "updated": "2026-10-02T00:00:00Z",
                    "colorId": body["colorId"],
                    "start": {"dateTime": tomorrow().to_rfc3339()},
                    "end": {"dateTime": (tomorrow() + Duration::hours(1)).to_rfc3339()},
                    "extendedProperties": {"private": {"calendarOperation": body["extendedProperties"]["private"]["calendarOperation"]}}}),
            ),
            EVENT => (event, json!({})),
            _ => (404, json!({})),
        }
    })
}

#[test]
fn the_default_calendar_is_the_stored_choice_while_it_can_be_written_else_the_primary_one() {
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    let mut store = store_with(&["a", "b"]);
    let calendars = [
        calendar("side", "writer", false),
        calendar("main", "owner", true),
        calendar("read", "reader", false),
    ];
    seed_calendars(&mut store, "a", &calendars);
    seed_calendars(&mut store, "b", &calendars);
    let defaults_of = |preferences: &CalendarPreferences| {
        let snapshot = snapshot_of(&store, &vault, preferences);

        (
            snapshot.account_extras("a").default_calendar_key,
            snapshot.calendar_extras("a/side").is_default,
            snapshot.calendar_extras("a/main").is_default,
        )
    };

    assert_eq!(
        defaults_of(&CalendarPreferences::default()),
        (Some("a/main".into()), false, true),
        "no choice: the primary writable calendar"
    );
    let mut preferences = CalendarPreferences::default();
    preferences.set_default_calendar("a", "side").unwrap();
    assert_eq!(
        defaults_of(&preferences),
        (Some("a/side".into()), true, false)
    );
    // The choice is per account.
    let snapshot = snapshot_of(&store, &vault, &preferences);
    assert_eq!(
        snapshot.account_extras("b").default_calendar_key.as_deref(),
        Some("b/main")
    );

    // A read-only or vanished calendar cannot be the default.
    for unusable in ["read", "gone"] {
        preferences.set_default_calendar("a", unusable).unwrap();
        assert_eq!(
            defaults_of(&preferences).0.as_deref(),
            Some("a/main"),
            "{unusable}"
        );
    }
    assert_eq!(snapshot.account_extras("nobody"), AccountExtras::default());
}

#[test]
fn reminders_default_on_and_an_off_choice_belongs_to_one_calendar_of_one_account() {
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    vault.grant("b", LIST_AND_EVENTS_EDITABLE);
    let mut store = store_with(&["a", "b"]);
    for account_id in ["a", "b"] {
        seed_calendars(
            &mut store,
            account_id,
            &[
                calendar("main", "owner", true),
                calendar("side", "writer", false),
            ],
        );
    }
    let mut preferences = CalendarPreferences::default();
    assert!(
        snapshot_of(&store, &vault, &preferences)
            .calendar_extras("a/side")
            .show_reminders
    );

    preferences
        .set_reminders_enabled("a", "side", false)
        .unwrap();
    let snapshot = snapshot_of(&store, &vault, &preferences);

    assert!(!snapshot.calendar_extras("a/side").show_reminders);
    assert!(snapshot.calendar_extras("a/main").show_reminders);
    assert!(snapshot.calendar_extras("b/side").show_reminders);
    assert!(
        snapshot.calendar_extras("unknown/calendar").show_reminders,
        "a calendar the snapshot does not know keeps the default"
    );
}

#[test]
fn colours_follow_event_then_chosen_calendar_colour_then_account_colour() {
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    // Connected before the wider scope: it can read its list but not change it.
    vault.grant("b", READ_AND_WRITE);
    let mut store = store_with(&["a", "b"]);
    let calendars = [
        calendar("main", "owner", true),
        calendar("side", "writer", false),
    ];
    seed_calendars(&mut store, "a", &calendars);
    seed_calendars(&mut store, "b", &calendars);
    seed_event(&mut store, "a", "main", "plain", None);
    seed_event(&mut store, "a", "side", "chosen", None);
    seed_event(&mut store, "a", "side", "own", Some("11"));
    seed_event(&mut store, "a", "side", "unknown", Some("99"));
    let mut preferences = CalendarPreferences::default();
    preferences.set_chosen_calendar_color("a", "side", 0x336699);

    let snapshot = snapshot_of(&store, &vault, &preferences);

    let account_color = snapshot.accounts[0].color();
    let color_of = |title: &str| {
        snapshot
            .events
            .iter()
            .find(|event| event.title == title)
            .unwrap()
            .color
    };
    assert_eq!(color_of("plain"), account_color);
    assert_eq!(color_of("chosen"), 0x336699);
    assert_eq!(color_of("own"), 0xdc2127, "Google's Tomato");
    assert_eq!(
        color_of("unknown"),
        0x336699,
        "a colour id this build does not know falls back to the calendar"
    );
    let own = snapshot
        .events
        .iter()
        .find(|event| event.title == "own")
        .unwrap();
    assert_eq!(snapshot.event_color_id(&own.event_id), Some("11"));
    assert_eq!(snapshot.extras.event_color_ids.len(), 1);

    let views = &snapshot.accounts[0].calendars;
    assert_eq!(views[0].color, account_color, "main: no colour chosen");
    assert_eq!(views[1].color, 0x336699);
    assert!(snapshot.calendar_extras("a/side").color_chosen);
    assert!(!snapshot.calendar_extras("a/main").color_chosen);
    assert_eq!(
        snapshot.calendar_extras("a/main").google_color,
        Some(0x112233)
    );
    assert!(snapshot.account_extras("a").can_edit_calendar_colors);
    assert!(!snapshot.account_extras("b").can_edit_calendar_colors);
}

#[test]
fn a_confirmed_calendar_colour_is_recorded_and_published_before_the_result() {
    let fake = fake_for_colours(200, 200);
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    let mut store = store_with(&["a"]);
    seed_calendars(&mut store, "a", &[calendar("work", "owner", true)]);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = work_handle();

    inner.run_color_job(
        ColorJob::Calendar(color_request("a", "op-1", 0x003366)),
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    assert_eq!(updates.len(), 2);
    let Update::Snapshot(snapshot) = &updates[0] else {
        panic!("the snapshot with the colour comes first");
    };
    assert_eq!(snapshot.accounts[0].calendars[0].color, 0x003366);
    assert!(snapshot.calendar_extras("a/work").color_chosen);
    assert_eq!(
        snapshot.calendar_extras("a/work").google_color,
        Some(0x003366)
    );
    let Update::CalendarColor(result) = &updates[1] else {
        panic!("then the result");
    };
    assert_eq!(result.operation_id, "op-1");
    assert!(matches!(result.outcome, Ok(0x003366)));
    assert_eq!(
        inner
            .calendar_preferences
            .lock()
            .unwrap()
            .chosen_calendar_color("a", "work"),
        Some(0x003366)
    );

    let mut model = Model::default();
    for update in updates {
        model.apply(update);
    }
    assert_eq!(model.finished_calendar_colors.len(), 1);
}

#[test]
fn a_refused_calendar_colour_changes_nothing_and_comes_back_as_an_error() {
    let fake = fake_for_colours(403, 200);
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let mut store = store_with(&["a"]);
    seed_calendars(&mut store, "a", &[calendar("work", "owner", true)]);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = work_handle();

    inner.run_color_job(
        ColorJob::Calendar(color_request("a", "op-1", 0x003366)),
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let Some(Update::CalendarColor(result)) = updates.last() else {
        panic!("the result comes last");
    };
    assert!(matches!(
        result.outcome,
        Err(WriteError::Failed(Error::Google(
            brief_google::Error::InsufficientPermissions
        )))
    ));
    let Some(Update::Snapshot(snapshot)) = updates.first() else {
        panic!("a snapshot is sent so views drop their optimistic colour");
    };
    assert!(!snapshot.calendar_extras("a/work").color_chosen);
    assert_eq!(
        snapshot.calendar_extras("a/work").google_color,
        Some(0x112233)
    );
    assert_eq!(
        inner
            .calendar_preferences
            .lock()
            .unwrap()
            .chosen_calendar_color("a", "work"),
        None
    );
}

#[test]
fn an_event_colour_is_answered_like_an_event_write_and_shows_in_the_next_snapshot() {
    let fake = fake_for_colours(200, 200);
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    let mut store = store_with(&["a"]);
    seed_calendars(&mut store, "a", &[calendar("work", "owner", true)]);
    seed_event(&mut store, "a", "work", "one", None);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = work_handle();

    inner.run_color_job(
        ColorJob::Event(event_color_request("op-1", Some("11"))),
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    assert_eq!(updates.len(), 2);
    let Update::Snapshot(snapshot) = &updates[0] else {
        panic!("the confirmed colour is in the snapshot sent first");
    };
    assert_eq!(snapshot.events[0].color, 0xdc2127);
    assert_eq!(
        snapshot.event_color_id("a/work/google:d29yaw:one"),
        Some("11")
    );
    let Update::Write(result) = &updates[1] else {
        panic!("an event colour answers on the event write channel");
    };
    assert_eq!(result.operation_id, "op-1");
    assert_eq!(
        result.outcome.as_ref().unwrap().event_id,
        "google:d29yaw:one"
    );

    // Clearing it: the event follows its calendar again.
    let mut cleared = event_color_request("op-2", None);
    cleared.expected_revision = store
        .event("a", "work", "google:d29yaw:one")
        .unwrap()
        .unwrap()
        .google
        .event
        .revision;
    inner.run_color_job(ColorJob::Event(cleared), &mut syncer, &mut store, &vault.0);
    let updates = drain(&receiver);
    let Update::Snapshot(snapshot) = &updates[0] else {
        panic!("a snapshot first");
    };
    assert!(snapshot.extras.event_color_ids.is_empty());
    assert_eq!(snapshot.events[0].color, snapshot.accounts[0].color());
}

#[test]
fn a_refused_event_colour_leaves_the_event_as_it_was() {
    let fake = fake_for_colours(200, 400);
    let vault = TestVault::new();
    vault.grant("a", LIST_AND_EVENTS_EDITABLE);
    let mut store = store_with(&["a"]);
    seed_calendars(&mut store, "a", &[calendar("work", "owner", true)]);
    seed_event(&mut store, "a", "work", "one", None);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = work_handle();

    inner.run_color_job(
        ColorJob::Event(event_color_request("op-1", Some("11"))),
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let Some(Update::Write(result)) = updates.last() else {
        panic!("the write result comes last");
    };
    assert!(matches!(result.outcome, Err(WriteError::Failed(_))));
    let Some(Update::Snapshot(snapshot)) = updates.first() else {
        panic!("a snapshot first");
    };
    assert!(snapshot.extras.event_color_ids.is_empty());
}

#[test]
fn colour_writes_without_an_oauth_client_answer_at_once_and_queue_nothing() {
    let (updates, receiver) = async_channel::unbounded();
    let handle = Handle {
        inner: Inner::new(None, None, "brief.test.unused".into(), updates),
        sync: mpsc::channel().0,
    };

    handle.set_event_color(event_color_request("op-1", Some("3")));
    handle.set_calendar_color(color_request("a", "op-2", 0x003366));

    let updates = drain(&receiver);
    assert_eq!(updates.len(), 2);
    assert!(matches!(&updates[0], Update::Write(result)
        if result.operation_id == "op-1" && matches!(result.outcome, Err(WriteError::Failed(Error::Vault)))));
    assert!(matches!(&updates[1], Update::CalendarColor(result)
        if result.operation_id == "op-2" && result.calendar_id == "work"
            && matches!(result.outcome, Err(WriteError::Failed(Error::Vault)))));
    assert!(handle.inner.color_jobs.lock().unwrap().is_empty());
}

#[test]
fn extra_zones_are_validated_at_once_saved_to_disk_and_published() {
    let directory = std::env::temp_dir().join(format!("brief-zones-{}", uuid::Uuid::new_v4()));
    let (handle, receiver, _messages) = consent_handle(None, Some(directory.clone()));

    assert!(handle.add_extra_zone("Mars/Base", "").is_err());
    assert!(handle.rename_extra_zone("Asia/Tokyo", "x").is_err());
    handle.add_extra_zone("asia/tokyo", "").unwrap();
    handle.add_extra_zone("Europe/London", "Office").unwrap();
    assert!(handle.add_extra_zone("Asia/Tokyo", "").is_err());

    let snapshot = wait_for_snapshot(&receiver, |snapshot| snapshot.extras.extra_zones.len() == 2);
    assert_eq!(snapshot.extras.extra_zones[0].zone_id, "Asia/Tokyo");
    assert_eq!(snapshot.extras.extra_zones[0].label, "Tokyo");
    assert_eq!(snapshot.extras.extra_zones[1].label, "Office");

    handle.rename_extra_zone("Asia/Tokyo", "Team JP").unwrap();
    handle
        .change_extra_zone("Europe/London", "America/New_York")
        .unwrap();
    handle.remove_extra_zone("Asia/Tokyo").unwrap();
    let snapshot = wait_for_snapshot(&receiver, |snapshot| {
        snapshot.extras.extra_zones.len() == 1
            && snapshot.extras.extra_zones[0].zone_id == "America/New_York"
    });
    assert_eq!(snapshot.extras.extra_zones[0].label, "Office");
    // The same file is what a restarted app (and the tray) reads. Every edit saves on its own
    // thread and a snapshot may carry newer choices than the file holds yet, so wait for the file.
    let saved = wait_for_saved(&directory, |saved| {
        saved.extra_zones == snapshot.extras.extra_zones
    });
    assert_eq!(saved.extra_zones, snapshot.extras.extra_zones);
    let restarted = Inner::new(
        None,
        Some(directory.clone()),
        "brief.test.unused".into(),
        async_channel::unbounded().0,
    );
    assert_eq!(
        restarted.calendar_preferences.lock().unwrap().extra_zones,
        snapshot.extras.extra_zones
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn the_default_calendar_and_reminder_choices_survive_a_restart_and_go_with_the_account() {
    let directory = std::env::temp_dir().join(format!("brief-prefs-{}", uuid::Uuid::new_v4()));
    let (handle, receiver, _messages) = consent_handle(None, Some(directory.clone()));

    assert!(handle.set_default_calendar("a", "").is_err());
    handle.set_default_calendar("a", "side").unwrap();
    handle.set_calendar_reminders("a", "side", false).unwrap();
    handle.set_calendar_reminders("b", "side", false).unwrap();
    let saved = wait_for_saved(&directory, |saved| {
        saved.default_calendar_id("a") == Some("side")
            && !saved.reminders_enabled("a", "side")
            && !saved.reminders_enabled("b", "side")
    });
    assert_eq!(saved.default_calendar_id("a"), Some("side"));
    drop(receiver);

    handle.inner.forget_account_preferences("a");

    let saved = brief_platform::calendar_preferences::load_from(&directory).unwrap();
    assert_eq!(saved.default_calendar_id("a"), None);
    assert!(saved.reminders_enabled("a", "side"));
    assert!(!saved.reminders_enabled("b", "side"), "other accounts stay");

    handle.clear_default_calendar("b");
    let _ = std::fs::remove_dir_all(directory);
}
