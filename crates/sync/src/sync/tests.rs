//! Sync behaviour against a local fake Google and an in-memory cache. Google is never contacted.

use super::*;
use crate::{Operation, OperationKind, OperationState, Reachability};
use brief_google::Account;
use chrono::TimeZone;
use chrono_tz::Asia::Jakarta;
use fake::{Fake, Request, serve};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(crate) mod fake;
mod zone;

const LIST: &str = "/calendar/v3/users/me/calendarList";

fn events_path(calendar_id: &str) -> String {
    format!("/calendar/v3/calendars/{calendar_id}/events")
}

/// Token endpoint and calendar list shared by most tests; `events` answers the event reads.
/// Access tokens are `access-<refresh token>`, so a handler can tell which account is asking.
pub(crate) fn google_fake(
    calendar_ids: &'static [&'static str],
    events: impl Fn(&Request) -> (u16, Value) + Send + 'static,
) -> Fake {
    serve(move |request| match request.path.as_str() {
        "/token" => (
            200,
            json!({"access_token": format!("access-{}", request.param("refresh_token").unwrap()), "expires_in": 3600}),
        ),
        LIST => (
            200,
            json!({"items": calendar_ids.iter().map(|id| json!({"id": id, "accessRole": "owner"})).collect::<Vec<_>>()}),
        ),
        _ => events(request),
    })
}

pub(crate) fn event(id: &str, title: &str) -> Value {
    json!({"id": id, "etag": format!("\"{title}\""), "summary": title,
        "start": {"dateTime": "2026-10-15T09:00:00+07:00"}, "end": {"dateTime": "2026-10-15T10:00:00+07:00"}})
}

fn tombstone(id: &str) -> Value {
    json!({"id": id, "status": "cancelled"})
}

pub(crate) fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap()
}

pub(crate) fn syncer(fake: &Fake) -> Syncer {
    Syncer::with_zone_source(Google::for_fake_server(&fake.origin, Jakarta), || {
        Some(Jakarta)
    })
}

pub(crate) fn store(account_ids: &[&str]) -> Store {
    let store = Store::in_memory();
    for account_id in account_ids {
        store
            .upsert_account(&Account {
                account_id: (*account_id).into(),
                email: format!("{account_id}@example.com"),
                name: (*account_id).into(),
                picture: String::new(),
            })
            .unwrap();
    }

    store
}

pub(crate) fn refresh_token(account_id: &str) -> Option<String> {
    Some(format!("refresh-{account_id}"))
}

pub(crate) fn sync(
    syncer: &mut Syncer,
    store: &mut Store,
    at: DateTime<Utc>,
) -> Vec<Result<(), Error>> {
    syncer
        .sync_all(store, at, refresh_token)
        .unwrap()
        .into_iter()
        .map(|outcome| outcome.result)
        .collect()
}

/// Titles of every cached event, as `account:title`, in start order.
pub(crate) fn titles(store: &Store) -> Vec<String> {
    let all = store
        .events_between(now() - Duration::days(365), now() + Duration::days(365))
        .unwrap();

    all.into_iter()
        .map(|cached| format!("{}:{}", cached.account_id, cached.google.event.title))
        .collect()
}

#[test]
fn full_sync_is_bounded_then_increments_use_only_the_token_and_apply_deletions() {
    let fake = google_fake(&["work"], |request| match request.param("syncToken") {
        None => (
            200,
            json!({"nextSyncToken": "t1", "items": [event("one", "One"), event("two", "Two")]}),
        ),
        Some("t1") => (
            200,
            json!({"nextSyncToken": "t2", "items": [event("one", "One moved"), tombstone("two")]}),
        ),
        Some(_) => (410, json!({})),
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    assert!(sync(&mut syncer, &mut store, now())[0].is_ok());
    assert_eq!(titles(&store), ["a:One", "a:Two"]);
    let state = store.sync_state("a", "work").unwrap().unwrap();
    assert_eq!(state.sync_token, "t1");
    assert_eq!(state.window_start, now() - Duration::days(365));
    assert_eq!(state.window_end, now() + FUTURE);
    assert!(
        state.window_end >= now() + Duration::days(365),
        "a full year ahead is covered"
    );
    let full = &fake.queries(&events_path("work"))[0];
    assert!(
        full.contains("singleEvents=true")
            && full.contains("timeMin=")
            && full.contains("timeMax=")
    );

    assert!(sync(&mut syncer, &mut store, now() + Duration::seconds(60))[0].is_ok());
    assert_eq!(titles(&store), ["a:One moved"]);
    assert_eq!(
        store.sync_state("a", "work").unwrap().unwrap().sync_token,
        "t2"
    );
    let incremental = &fake.queries(&events_path("work"))[1];
    assert!(incremental.contains("syncToken=t1"));
    assert!(!incremental.contains("timeMin") && !incremental.contains("timeMax"));
    assert_eq!(
        fake.queries("/token").len(),
        1,
        "the access token is reused while fresh"
    );
}

#[test]
fn a_410_clears_the_token_and_the_full_resync_replaces_the_calendar() {
    let resync_fails = Arc::new(AtomicBool::new(false));
    let flag = resync_fails.clone();
    let fake = google_fake(&["work"], move |request| match request.param("syncToken") {
        Some("t1") => (
            410,
            json!({"error": {"errors": [{"reason": "fullSyncRequired"}]}}),
        ),
        Some(_) => (500, json!({})),
        None if flag.load(Ordering::Relaxed) => (500, json!({})),
        None => (
            200,
            json!({"nextSyncToken": "t9", "items": [event("fresh", "Fresh")]}),
        ),
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    store
        .store_full_sync(
            "a",
            "work",
            &[change("stale", "Stale")],
            &SyncState {
                sync_token: "t1".into(),
                window_start: now() - PAST,
                window_end: now() + FUTURE,
            },
        )
        .unwrap();

    // The resync fails: the token is cleared, the cached event stays visible, and the error is reported.
    resync_fails.store(true, Ordering::Relaxed);
    let failed = sync(&mut syncer, &mut store, now());
    assert!(matches!(
        failed[0],
        Err(Error::Google(brief_google::Error::ServerUnavailable))
    ));
    assert_eq!(titles(&store), ["a:Stale"]);
    assert!(store.sync_state("a", "work").unwrap().is_none());

    resync_fails.store(false, Ordering::Relaxed);
    assert!(sync(&mut syncer, &mut store, now())[0].is_ok());
    assert_eq!(titles(&store), ["a:Fresh"]);
    assert_eq!(
        store.sync_state("a", "work").unwrap().unwrap().sync_token,
        "t9"
    );
}

#[test]
fn a_failed_fetch_keeps_the_cache_while_an_empty_increment_changes_nothing() {
    let mode = Arc::new(Mutex::new("full"));
    let current = mode.clone();
    let fake = google_fake(&["work", "home"], move |request| {
        let calendar = request.path.split('/').rev().nth(1).unwrap().to_owned();
        match (*current.lock().unwrap(), calendar.as_str()) {
            ("full", _) => (
                200,
                json!({"nextSyncToken": "t1", "items": [event(&format!("{calendar}-one"), &calendar)]}),
            ),
            ("down", "work") => (503, json!({})),
            _ => (200, json!({"nextSyncToken": "t2", "items": []})),
        }
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    sync(&mut syncer, &mut store, now());
    assert_eq!(titles(&store), ["a:home", "a:work"]);

    // One calendar failing is an error for the account, the other still syncs, nothing is cleared.
    *mode.lock().unwrap() = "down";
    let outcome = sync(&mut syncer, &mut store, now() + Duration::seconds(60));
    assert!(matches!(
        outcome[0],
        Err(Error::Google(brief_google::Error::ServerUnavailable))
    ));
    assert_eq!(titles(&store), ["a:home", "a:work"]);
    assert_eq!(
        store.sync_state("a", "work").unwrap().unwrap().sync_token,
        "t1"
    );
    assert_eq!(
        store.sync_state("a", "home").unwrap().unwrap().sync_token,
        "t2"
    );

    // A successful empty increment is not a failure and does not delete anything either.
    *mode.lock().unwrap() = "empty";
    assert!(sync(&mut syncer, &mut store, now() + Duration::seconds(120))[0].is_ok());
    assert_eq!(titles(&store), ["a:home", "a:work"]);
}

#[test]
fn two_accounts_sharing_a_calendar_stay_separate() {
    let fake = google_fake(&["shared"], |request| {
        let owner = request
            .authorization
            .strip_prefix("Bearer access-refresh-")
            .unwrap()
            .to_owned();
        match request.param("syncToken") {
            None => (
                200,
                json!({"nextSyncToken": "t1", "items": [event("same", &format!("from {owner}"))]}),
            ),
            Some(_) if owner == "b" => (
                200,
                json!({"nextSyncToken": "t2", "items": [tombstone("same")]}),
            ),
            Some(_) => (200, json!({"nextSyncToken": "t2", "items": []})),
        }
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a", "b"]));

    sync(&mut syncer, &mut store, now());
    assert_eq!(titles(&store), ["a:from a", "b:from b"]);

    // Account b loses the event; account a keeps its own copy.
    sync(&mut syncer, &mut store, now() + Duration::seconds(60));
    assert_eq!(titles(&store), ["a:from a"]);

    store.remove_account("a").unwrap();
    assert!(titles(&store).is_empty());
    assert!(store.sync_state("b", "shared").unwrap().is_some());
}

#[test]
fn a_window_close_to_its_end_triggers_a_full_sync_with_a_new_window() {
    let fake = google_fake(&["work"], |_| {
        (
            200,
            json!({"nextSyncToken": "next", "items": [event("one", "One")]}),
        )
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    sync(&mut syncer, &mut store, now());

    // The window ends 455 days out: while it still reaches 365 days past the current time (up to
    // day 90) an increment is enough; after that the next sync is full and moves the window.
    sync(&mut syncer, &mut store, now() + Duration::days(89));
    sync(&mut syncer, &mut store, now() + Duration::days(91));
    sync(&mut syncer, &mut store, now() + Duration::days(92));

    let queries = fake.queries(&events_path("work"));
    assert!(queries[1].contains("syncToken"));
    assert!(
        !queries[2].contains("syncToken"),
        "re-bound runs a full sync"
    );
    assert!(
        queries[3].contains("syncToken"),
        "the new window is good for months"
    );
    let state = store.sync_state("a", "work").unwrap().unwrap();
    assert_eq!(state.window_end, now() + Duration::days(91) + FUTURE);
}

#[test]
fn a_cache_stored_with_the_old_narrow_window_is_widened_by_one_full_sync() {
    let fake = google_fake(&["work"], |request| match request.param("syncToken") {
        None => (
            200,
            json!({"nextSyncToken": "wide", "items": [event("kept", "Refetched")]}),
        ),
        Some(_) => (200, json!({"nextSyncToken": "wider", "items": []})),
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    // What the 30-day/180-day build left behind: a valid token and a narrow window.
    store
        .store_full_sync(
            "a",
            "work",
            &[change("kept", "Old title"), change("gone", "Gone")],
            &SyncState {
                sync_token: "narrow".into(),
                window_start: now() - Duration::days(30),
                window_end: now() + Duration::days(180),
            },
        )
        .unwrap();
    let finished = Operation {
        operation_id: "finished".into(),
        account_id: "a".into(),
        calendar_id: "work".into(),
        event_id: "google:d29yaw:kept".into(),
        kind: OperationKind::Update,
        state: OperationState::Pending,
    };
    store.begin_operation(&finished).unwrap();
    store
        .finish_operation(&finished, OperationState::Applied, None)
        .unwrap();

    assert!(sync(&mut syncer, &mut store, now() + Duration::days(1))[0].is_ok());

    let queries = fake.queries(&events_path("work"));
    assert_eq!(queries.len(), 1, "one full sync, no increment first");
    assert!(!queries[0].contains("syncToken"));
    assert!(queries[0].contains("timeMin=2025-10-02") && queries[0].contains("timeMax=2027-12-"));
    let state = store.sync_state("a", "work").unwrap().unwrap();
    assert_eq!(state.sync_token, "wide");
    assert_eq!(state.window_start, now() + Duration::days(1) - PAST);
    assert_eq!(state.window_end, now() + Duration::days(1) + FUTURE);
    assert_eq!(
        titles(&store),
        ["a:Refetched"],
        "replaced, not duplicated, and the event Google no longer lists is gone"
    );
    assert_eq!(
        store.operation("finished").unwrap().unwrap().state,
        OperationState::Applied,
        "the journal is untouched"
    );

    // The widened cache now takes increments again.
    sync(&mut syncer, &mut store, now() + Duration::days(2));
    assert!(
        fake.queries(&events_path("work"))[1].contains("syncToken=wide"),
        "the next sync is an increment on the new token"
    );
}

#[test]
fn missing_credentials_fail_the_account_without_calling_google_or_touching_the_cache() {
    let fake = google_fake(&["work"], |_| {
        (200, json!({"nextSyncToken": "t", "items": []}))
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    let outcomes = syncer.sync_all(&mut store, now(), |_| None).unwrap();

    assert!(matches!(outcomes[0].result, Err(Error::Vault)));
    assert!(fake.requests.lock().unwrap().is_empty());
}

#[test]
fn events_that_ended_before_the_window_are_pruned() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let moved = |id: &str, title: &str, days_ago: i64| {
        let mut moved = change(id, title);
        if let brief_google::EventChange::Upsert(google) = &mut moved {
            google.event.start = now() - Duration::days(days_ago);
            google.event.end = google.event.start + Duration::hours(1);
        }
        moved
    };
    store
        .store_incremental_sync(
            "a",
            "work",
            &[
                moved("stale", "Stale", 400),
                moved("year", "Within the year", 300),
                change("current", "Current"),
            ],
            "t",
        )
        .unwrap();

    store.prune_ended_before(now() - PAST).unwrap();

    let kept: Vec<_> = store
        .events_between(now() - Duration::days(800), now() + Duration::days(365))
        .unwrap()
        .into_iter()
        .map(|cached| cached.google.event.title)
        .collect();
    assert_eq!(kept, ["Within the year", "Current"]);
}

#[test]
fn a_sync_reads_event_reminders_and_each_calendars_default_reminders() {
    let fake = serve(|request| match request.path.as_str() {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        LIST => (
            200,
            json!({"items": [
                {"id": "work", "accessRole": "owner",
                 "defaultReminders": [{"method": "popup", "minutes": 20}]},
                {"id": "home", "accessRole": "owner", "defaultReminders": []},
                {"id": "quiet", "accessRole": "owner"},
            ]}),
        ),
        _ => {
            let mut following = event("following", "Following");
            following["reminders"] = json!({"useDefault": true});
            let mut own = event("own", "Own");
            own["reminders"] =
                json!({"useDefault": false, "overrides": [{"method": "popup", "minutes": 5}]});
            (
                200,
                json!({"nextSyncToken": "t1", "items": [following, own, event("unreported", "Unreported")]}),
            )
        }
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    assert!(sync(&mut syncer, &mut store, now())[0].is_ok());

    let defaults = store.default_reminders().unwrap();
    assert_eq!(defaults.of_calendar("a", "work").unwrap().len(), 1);
    assert_eq!(
        defaults.of_calendar("a", "home"),
        Some(&[][..]),
        "a calendar that reports an empty list is known to have none"
    );
    assert_eq!(
        defaults.of_calendar("a", "quiet"),
        None,
        "a calendar whose answer left the field out stays unknown"
    );
    let lead = |id: &str| {
        let cached = store
            .event("a", "work", &format!("google:d29yaw:{id}"))
            .unwrap()
            .unwrap();

        defaults.lead_minutes(&cached)
    };
    assert_eq!(lead("following"), vec![20]);
    assert_eq!(lead("own"), vec![5]);
    assert_eq!(
        lead("unreported"),
        vec![20],
        "no reminders in the answer: the defaults"
    );
    assert!(fake.queries(&events_path("work"))[0].contains("reminders"));
}

#[test]
fn the_time_of_the_last_successful_sync_moves_only_when_an_account_succeeded() {
    let fake = google_fake(&["work"], |_| {
        (200, json!({"nextSyncToken": "t", "items": []}))
    });
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    assert_eq!(store.last_successful_sync().unwrap(), None);

    assert!(sync(&mut syncer, &mut store, now())[0].is_ok());
    assert_eq!(store.last_successful_sync().unwrap(), Some(now()));

    drop(fake);
    let failed = sync(&mut syncer, &mut store, now() + Duration::minutes(5));
    assert!(failed[0].is_err());
    assert_eq!(
        store.last_successful_sync().unwrap(),
        Some(now()),
        "a failed run does not look like a success"
    );

    // An older clock reading (the other process finished later) never moves the time back.
    store
        .record_successful_sync(now() - Duration::hours(1))
        .unwrap();
    assert_eq!(store.last_successful_sync().unwrap(), Some(now()));
}

#[test]
fn offline_is_told_from_a_rejected_credential_by_whether_google_answered() {
    let fake = google_fake(&["work"], |_| {
        (200, json!({"nextSyncToken": "t", "items": []}))
    });
    let mut store = store(&["a"]);
    let mut online_syncer = syncer(&fake);
    let run = |syncer: &mut Syncer, store: &mut Store| {
        syncer.sync_all(store, now(), refresh_token).unwrap()
    };

    let online = run(&mut online_syncer, &mut store);
    assert_eq!(
        Reachability::Unknown.after(&online),
        Reachability::Reachable
    );

    drop(fake);
    let offline = run(&mut online_syncer, &mut store);
    assert_eq!(
        Reachability::Reachable.after(&offline),
        Reachability::Offline
    );
    assert_eq!(titles(&store), Vec::<String>::new());

    let revoked = serve(|_| (400, json!({"error": "invalid_grant"})));
    let mut refused = syncer(&revoked);
    let outcomes = run(&mut refused, &mut store);
    assert!(matches!(
        outcomes[0].result,
        Err(Error::Google(brief_google::Error::TokenRejected))
    ));
    assert_eq!(
        Reachability::Offline.after(&outcomes),
        Reachability::Reachable,
        "Google answered, so this is an account problem and not an offline one"
    );
}

pub(crate) fn calendar(id: &str) -> Calendar {
    Calendar {
        id: id.into(),
        summary: id.into(),
        primary: false,
        access_role: "owner".into(),
        background_color: "#123456".into(),
        time_zone: "Asia/Jakarta".into(),
    }
}

/// An upsert as the mapper would produce it, for seeding the cache directly.
pub(crate) fn change(id: &str, title: &str) -> brief_google::EventChange {
    let start = Utc.with_ymd_and_hms(2026, 10, 15, 2, 0, 0).unwrap();

    brief_google::EventChange::Upsert(Box::new(brief_google::GoogleEvent {
        event: brief_calendar::CalendarEvent {
            event_id: format!("google:d29yaw:{id}"),
            calendar_id: "work".into(),
            title: title.into(),
            start,
            end: start + Duration::hours(1),
            timezone: "Asia/Jakarta".into(),
            all_day: false,
            description: String::new(),
            location: String::new(),
            color: 0x123456,
            revision: 0,
            read_only: false,
        },
        etag: format!("\"{title}\""),
        recurring_event_id: None,
        operation_id: None,
        color_id: None,
        reminders: None,
        details: Default::default(),
    }))
}
