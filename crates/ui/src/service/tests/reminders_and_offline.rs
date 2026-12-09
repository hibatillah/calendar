//! Event reminders and the offline state through the service. The fake Google, the in-memory cache
//! and the test-owned Credential Manager service stand in for the real ones: these tests show how
//! the service behaves, not what Google does with reminders or an unreachable network.

use super::*;
use brief_calendar::CalendarEvent;
use brief_google::{Calendar, CalendarEntry, EventChange, GoogleEvent};
use brief_model::{ReminderMethod, ReminderOverride};
use brief_sync::SyncState;
use chrono::Timelike;

pub(super) const EDITABLE: &str = "https://www.googleapis.com/auth/calendar.calendarlist https://www.googleapis.com/auth/calendar.events";

fn popup(minutes_before_start: u32) -> ReminderOverride {
    ReminderOverride {
        method: ReminderMethod::Popup,
        minutes_before_start,
    }
}

/// Inside the cache window that `publish` computes from the real clock.
fn tomorrow() -> DateTime<Utc> {
    (Utc::now() + Duration::days(1)).with_nanosecond(0).unwrap()
}

pub(super) fn work_calendar() -> Calendar {
    Calendar {
        id: "work".into(),
        summary: "Work".into(),
        primary: true,
        access_role: "owner".into(),
        background_color: "#112233".into(),
        time_zone: "Asia/Jakarta".into(),
    }
}

pub(super) fn seeded_store(default_reminders: Vec<ReminderOverride>) -> Store {
    let mut store = store_with(&["a"]);
    store.replace_calendars("a", &[work_calendar()]).unwrap();
    store
        .set_default_reminders(
            "a",
            &[CalendarEntry {
                calendar: work_calendar(),
                default_reminders: Some(default_reminders),
            }],
        )
        .unwrap();
    let state = SyncState {
        sync_token: "token".into(),
        window_start: Utc::now() - Duration::days(30),
        window_end: Utc::now() + Duration::days(180),
    };
    store.store_full_sync("a", "work", &[], &state).unwrap();

    store
}

pub(super) fn cached_event(provider_id: &str, reminders: Option<EventReminders>) -> EventChange {
    let start = tomorrow();

    EventChange::Upsert(Box::new(GoogleEvent {
        event: CalendarEvent {
            event_id: format!("google:d29yaw:{provider_id}"),
            calendar_id: "work".into(),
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
        color_id: None,
        reminders,
        details: Default::default(),
    }))
}

pub(super) fn inner() -> (Arc<Inner>, Receiver<Update>) {
    let (updates, receiver) = async_channel::unbounded();

    (
        Inner::new(None, None, "brief.test.unused".into(), updates),
        receiver,
    )
}

pub(super) fn drain(receiver: &Receiver<Update>) -> Vec<Update> {
    let mut updates = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        updates.push(update);
    }

    updates
}

/// The last snapshot among the updates.
pub(super) fn last_snapshot(updates: Vec<Update>) -> Snapshot {
    updates
        .into_iter()
        .rev()
        .find_map(|update| match update {
            Update::Snapshot(snapshot) => Some(snapshot),
            _ => None,
        })
        .expect("a snapshot was published")
}

pub(super) fn snapshot_of(store: &Store, vault: &TestVault) -> Snapshot {
    build_snapshot(
        store,
        &vault.0,
        &HashMap::new(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        Utc::now(),
    )
    .unwrap()
}

#[test]
fn the_snapshot_tells_own_reminders_from_following_the_calendars_defaults() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(vec![popup(15)]);
    let own = EventReminders::Custom(vec![popup(60), popup(5)]);
    store
        .store_incremental_sync(
            "a",
            "work",
            &[
                cached_event("own", Some(own.clone())),
                cached_event("following", Some(EventReminders::UseCalendarDefaults)),
                cached_event("unreported", None),
                cached_event("silent", Some(EventReminders::Custom(Vec::new()))),
            ],
            "token",
        )
        .unwrap();

    let snapshot = snapshot_of(&store, &vault);

    let key = |provider_id: &str| format!("a/work/google:d29yaw:{provider_id}");
    assert_eq!(snapshot.event_reminders(&key("own")), own);
    assert_eq!(
        snapshot.event_reminders(&key("following")),
        EventReminders::UseCalendarDefaults
    );
    assert_eq!(
        snapshot.event_reminders(&key("unreported")),
        EventReminders::UseCalendarDefaults
    );
    assert_eq!(
        snapshot.event_reminders(&key("silent")),
        EventReminders::Custom(Vec::new())
    );
    assert_eq!(
        snapshot.extras.event_reminders.len(),
        2,
        "only own lists are stored"
    );
    assert_eq!(
        snapshot.calendar_default_reminders("a/work"),
        Some(&[popup(15)][..])
    );
}

#[test]
fn a_calendar_whose_defaults_are_not_known_is_not_reported_as_having_none() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = store_with(&["a"]);
    store.replace_calendars("a", &[work_calendar()]).unwrap();

    let snapshot = snapshot_of(&store, &vault);

    assert_eq!(snapshot.calendar_default_reminders("a/work"), None);
}

#[test]
fn a_queued_create_with_reminders_sends_them_once_and_the_snapshot_shows_them() {
    let bodies = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let seen = bodies.clone();
    let fake = serve(move |path, query_and_body| {
        let body: Value = query_and_body
            .find('{')
            .and_then(|start| serde_json::from_str(&query_and_body[start..]).ok())
            .unwrap_or(Value::Null);
        match path {
            "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
            EVENTS => {
                seen.lock().unwrap().push(body.clone());
                let mut event = body;
                event["etag"] = "\"1\"".into();
                event["updated"] = "2026-10-02T00:00:00Z".into();
                (200, event)
            }
            _ => (404, json!({})),
        }
    });
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = inner();
    let draft_id = uuid::Uuid::new_v4().to_string();
    let start = tomorrow();
    let request = || WriteRequest {
        account_id: "a".into(),
        calendar_id: "work".into(),
        operation_id: "op-1".into(),
        change: brief_sync::Change::Create(CalendarEvent {
            event_id: draft_id.clone(),
            calendar_id: "work".into(),
            title: "Planning".into(),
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
    let own = EventReminders::Custom(vec![popup(30)]);

    inner.run_write(
        QueuedWrite::Edit {
            request: request(),
            extras: brief_sync::EventExtras {
                reminders: Some(own.clone()),
                ..Default::default()
            }
            .into(),
        },
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let Update::Write(result) = updates.last().unwrap() else {
        panic!("the result follows the snapshot");
    };
    assert_eq!(result.operation_id, "op-1");
    let created = result.outcome.as_ref().unwrap().event_id.clone();
    let snapshot = last_snapshot(updates);
    assert_eq!(
        snapshot.event_reminders(&format!("a/work/{created}")),
        own,
        "the snapshot that precedes the result already has the confirmed reminders"
    );
    assert_eq!(bodies.lock().unwrap().len(), 1);
    assert_eq!(
        bodies.lock().unwrap()[0]["reminders"]["overrides"][0]["minutes"],
        30
    );

    // The same operation again answers from the journal; Google is not asked a second time.
    inner.run_write(
        QueuedWrite::Edit {
            request: request(),
            extras: brief_sync::EventExtras {
                reminders: Some(own),
                ..Default::default()
            }
            .into(),
        },
        &mut syncer,
        &mut store,
        &vault.0,
    );
    assert!(matches!(
        drain(&receiver).last(),
        Some(Update::Write(WriteResult { outcome: Ok(_), .. }))
    ));
    assert_eq!(bodies.lock().unwrap().len(), 1);
}

#[test]
fn reminders_beyond_googles_limits_come_back_as_an_invalid_write_without_a_request() {
    let fake = serve(|path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        _ => (500, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = inner();
    let start = tomorrow();

    inner.run_write(
        QueuedWrite::Edit {
            request: WriteRequest {
                account_id: "a".into(),
                calendar_id: "work".into(),
                operation_id: "op-1".into(),
                change: brief_sync::Change::Create(CalendarEvent {
                    event_id: uuid::Uuid::new_v4().to_string(),
                    calendar_id: "work".into(),
                    title: "Planning".into(),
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
            },
            extras: brief_sync::EventExtras {
                reminders: Some(EventReminders::Custom((0..6).map(popup).collect())),
                ..Default::default()
            }
            .into(),
        },
        &mut syncer,
        &mut store,
        &vault.0,
    );

    let updates = drain(&receiver);
    let Some(Update::Write(result)) = updates.last() else {
        panic!("a result is always sent");
    };
    assert!(matches!(result.outcome, Err(WriteError::Invalid(_))));
}

fn account_fake(token_status: u16, healthy: Arc<AtomicBool>) -> Fake {
    serve(move |path, _| match path {
        "/token" if token_status != 200 => (token_status, json!({"error": "invalid_grant"})),
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        LIST => (
            200,
            json!({"items": [{"id": "work", "summary": "Work", "accessRole": "owner"}]}),
        ),
        EVENTS if healthy.load(Ordering::Relaxed) => {
            (200, json!({"nextSyncToken": "next", "items": []}))
        }
        _ => (404, json!({})),
    })
}

#[test]
fn offline_is_published_apart_from_account_errors_and_clears_when_google_answers() {
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let mut store = store_with(&["a"]);
    let (inner, receiver) = inner();
    let healthy = Arc::new(AtomicBool::new(true));

    // The first sync cannot reach Google: offline, with no successful sync to show yet.
    let dead = account_fake(200, healthy.clone());
    let mut syncer = Syncer::with_zone_source(google(&dead), || Some(chrono_tz::Asia::Jakarta));
    drop(dead);
    inner.sync_round(&mut syncer, &mut store, &vault.0, now());
    let offline = last_snapshot(drain(&receiver)).connectivity();
    assert!(offline.is_offline());
    assert_eq!(offline.last_successful_sync, None);

    // Back online: reachable, and the time of the success is kept in the cache.
    let live = account_fake(200, healthy.clone());
    let mut syncer = Syncer::with_zone_source(google(&live), || Some(chrono_tz::Asia::Jakarta));
    inner.sync_round(&mut syncer, &mut store, &vault.0, now());
    let online = last_snapshot(drain(&receiver)).connectivity();
    assert_eq!(online.reachability, Reachability::Reachable);
    assert_eq!(online.last_successful_sync, Some(now()));

    // Offline again: the time of the last success stays, the cached data is the last synced.
    drop(live);
    inner.sync_round(
        &mut syncer,
        &mut store,
        &vault.0,
        now() + Duration::minutes(10),
    );
    let later = last_snapshot(drain(&receiver)).connectivity();
    assert!(later.is_offline());
    assert_eq!(later.last_successful_sync, Some(now()));
}

#[test]
fn a_rejected_credential_is_an_account_error_and_not_offline() {
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let mut store = store_with(&["a"]);
    let (inner, receiver) = inner();
    let revoked = account_fake(400, Arc::new(AtomicBool::new(true)));
    let mut syncer = Syncer::with_zone_source(google(&revoked), || Some(chrono_tz::Asia::Jakarta));

    inner.sync_round(&mut syncer, &mut store, &vault.0, now());

    let snapshot = last_snapshot(drain(&receiver));
    assert_eq!(
        snapshot.connectivity().reachability,
        Reachability::Reachable,
        "Google answered"
    );
    assert!(!snapshot.connectivity().is_offline());
    assert!(
        snapshot.accounts[0].error.is_some(),
        "the account shows its own error"
    );
}

#[test]
fn a_missing_credential_says_nothing_about_the_connection() {
    let vault = TestVault::new();
    let mut store = store_with(&["a"]);
    let (inner, receiver) = inner();
    let live = account_fake(200, Arc::new(AtomicBool::new(true)));
    let mut syncer = Syncer::with_zone_source(google(&live), || Some(chrono_tz::Asia::Jakarta));

    inner.sync_round(&mut syncer, &mut store, &vault.0, now());

    let snapshot = last_snapshot(drain(&receiver));
    assert_eq!(snapshot.connectivity().reachability, Reachability::Unknown);
}

#[test]
fn retry_sync_queues_one_run_and_ignores_clicks_until_a_sync_starts() {
    let (updates, _receiver) = async_channel::unbounded();
    let inner = Inner::new(None, None, "brief.test.unused".into(), updates);
    let (sync, messages) = mpsc::channel();
    let handle = Handle {
        inner: inner.clone(),
        sync,
    };

    handle.retry_sync();
    handle.retry_sync();
    handle.retry_sync();
    assert_eq!(messages.try_recv(), Ok(Message::Run));
    assert!(messages.try_recv().is_err(), "three clicks, one run");

    // A sync starting (here, a round with nothing to sync) re-arms the button.
    let vault = TestVault::new();
    let mut store = store_with(&[]);
    let fake = account_fake(200, Arc::new(AtomicBool::new(true)));
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    inner.sync_round(&mut syncer, &mut store, &vault.0, now());
    handle.retry_sync();
    assert_eq!(messages.try_recv(), Ok(Message::Run));
}
