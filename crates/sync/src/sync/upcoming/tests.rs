//! The upcoming read against a fake Google and an in-memory cache. Google is never contacted.

use super::*;
use crate::SyncState;
use crate::sync::tests::{
    calendar, change, event, google_fake, now, refresh_token, store, syncer, titles,
};
use brief_google::Google;
use chrono::TimeZone;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const EVENTS: &str = "/calendar/v3/calendars/work/events";

/// A yearly all-day birthday as Google expands it: one instance per year, an exclusive end date.
fn birthday(year: i32) -> Value {
    json!({"id": format!("bday{year}"), "etag": "\"b\"", "summary": "Birthday", "recurringEventId": "bday",
        "start": {"date": format!("{year}-12-10")}, "end": {"date": format!("{year}-12-11")}})
}

/// A cache that holds the calendar `work` for each account, with one synced event and a token.
fn seeded(account_ids: &[&str]) -> Store {
    let mut store = store(account_ids);
    // A sync has already recorded the zone, as it has before any list is asked for.
    crate::align_cache_zone(&mut store, Some(chrono_tz::Asia::Jakarta)).unwrap();
    for account_id in account_ids {
        store
            .replace_calendars(account_id, &[calendar("work")])
            .unwrap();
        store
            .store_full_sync(
                account_id,
                "work",
                &[change("one", "One")],
                &SyncState {
                    sync_token: "token".into(),
                    window_start: now() - Duration::days(30),
                    window_end: now() + Duration::days(180),
                },
            )
            .unwrap();
    }

    store
}

#[test]
fn recurring_instances_years_ahead_are_stored_apart_from_the_sync_and_keep_local_all_day_dates() {
    let fake = google_fake(&["work"], |_| {
        (
            200,
            json!({"items": [birthday(2026), birthday(2027), birthday(2028), birthday(2030)]}),
        )
    });
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a"]));
    let events_before = titles(&store);
    let state_before = store.sync_state("a", "work").unwrap();

    let refresh = syncer
        .refresh_upcoming(&mut store, "a", "work", now(), refresh_token)
        .unwrap();

    assert_eq!(refresh, UpcomingRefresh::Fetched { truncated: false });
    let cache = store.upcoming("a", "work").unwrap().unwrap();
    let years: Vec<_> = cache
        .events
        .iter()
        .map(|google| google.event.event_id.clone())
        .collect();
    assert_eq!(years.len(), 4);
    for (google, year) in cache.events.iter().zip([2026, 2027, 2028, 2030]) {
        // Local midnight in Jakarta is 17:00 UTC the day before; the end date stays exclusive.
        assert_eq!(
            google.event.start,
            Utc.with_ymd_and_hms(year, 12, 9, 17, 0, 0).unwrap()
        );
        assert_eq!(google.event.end - google.event.start, Duration::days(1));
        assert!(google.event.all_day);
        assert_eq!(google.recurring_event_id.as_deref(), Some("bday"));
    }
    assert_eq!(cache.state.fetched_at, now());
    assert_eq!(cache.state.zone, "Asia/Jakarta");
    assert_eq!(cache.state.complete_through, cache.state.window_end);
    assert_eq!(cache.state.window_end, now() + UPCOMING_HORIZON);
    assert!(!cache.state.truncated && !cache.state.dirty);

    let query = &fake.queries(EVENTS)[0];
    assert!(query.contains("singleEvents=true") && query.contains("orderBy=startTime"));
    assert!(
        query.contains("timeMin=2026-09-30T17"),
        "local midnight of today"
    );
    assert!(!query.contains("syncToken"));

    assert_eq!(
        titles(&store),
        events_before,
        "the synced events are untouched"
    );
    assert_eq!(
        store.sync_state("a", "work").unwrap(),
        state_before,
        "the sync token and window are untouched"
    );
}

#[test]
fn a_recent_copy_is_reused_and_an_old_one_an_edit_or_another_zone_reads_again() {
    let fake = google_fake(&["work"], |_| {
        (200, json!({"items": [event("one", "One")]}))
    });
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a"]));
    let load = |syncer: &mut Syncer, store: &mut Store, at| {
        syncer
            .refresh_upcoming(store, "a", "work", at, refresh_token)
            .unwrap()
    };

    assert!(matches!(
        load(&mut syncer, &mut store, now()),
        UpcomingRefresh::Fetched { .. }
    ));
    let soon = now() + UPCOMING_MAX_AGE - Duration::seconds(1);
    assert_eq!(load(&mut syncer, &mut store, soon), UpcomingRefresh::Fresh);
    assert_eq!(fake.count("GET"), 1, "no request for a recent copy");

    let later = now() + UPCOMING_MAX_AGE;
    assert!(matches!(
        load(&mut syncer, &mut store, later),
        UpcomingRefresh::Fetched { .. }
    ));
    assert_eq!(fake.count("GET"), 2);

    store.mark_upcoming_dirty("a", "work").unwrap();
    assert!(store.upcoming_state("a", "work").unwrap().unwrap().dirty);
    assert!(
        matches!(
            load(&mut syncer, &mut store, later),
            UpcomingRefresh::Fetched { .. }
        ),
        "an edit made the copy out of date"
    );
    assert!(!store.upcoming_state("a", "work").unwrap().unwrap().dirty);
    assert_eq!(load(&mut syncer, &mut store, later), UpcomingRefresh::Fresh);

    // A clock that moved back is never "fresh": the copy was made in the future.
    let before_the_copy = later - Duration::hours(1);
    assert_eq!(
        load(&mut syncer, &mut store, before_the_copy),
        UpcomingRefresh::Fetched { truncated: false }
    );
    assert_eq!(
        load(&mut syncer, &mut store, before_the_copy),
        UpcomingRefresh::Fresh
    );

    let mut other_zone = Syncer::with_zone_source(
        Google::for_fake_server(&fake.origin, chrono_tz::UTC),
        || Some(chrono_tz::UTC),
    );
    assert!(
        matches!(
            load(&mut other_zone, &mut store, before_the_copy),
            UpcomingRefresh::Fetched { .. }
        ),
        "a copy built in another zone has other all-day dates"
    );
}

/// Pages that are always full and always say another follows, with starts one hour apart.
fn endless_pages() -> impl Fn(&crate::sync::tests::fake::Request) -> (u16, Value) {
    |request| {
        let page_size: usize = request.param("maxResults").unwrap().parse().unwrap();
        let first: usize = request
            .param("pageToken")
            .map_or(0, |token| token.parse().unwrap());
        let items: Vec<Value> = (first..first + page_size)
            .map(|index| {
                let start = Utc.with_ymd_and_hms(2026, 10, 2, 0, 0, 0).unwrap()
                    + Duration::hours(index as i64);
                let end = start + Duration::minutes(30);
                json!({"id": format!("e{index}"), "etag": "\"e\"", "summary": format!("Event {index}"),
                    "start": {"dateTime": start.to_rfc3339()}, "end": {"dateTime": end.to_rfc3339()}})
            })
            .collect();

        (
            200,
            json!({"nextPageToken": (first + page_size).to_string(), "items": items}),
        )
    }
}

#[test]
fn a_calendar_with_more_events_than_the_cap_is_cut_at_the_earliest_and_says_where() {
    let fake = google_fake(&["work"], endless_pages());
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a"]));

    let refresh = syncer
        .refresh_upcoming(&mut store, "a", "work", now(), refresh_token)
        .unwrap();

    assert_eq!(refresh, UpcomingRefresh::Fetched { truncated: true });
    let cache = store.upcoming("a", "work").unwrap().unwrap();
    assert_eq!(cache.events.len(), UPCOMING_CAP);
    assert_eq!(
        fake.queries(EVENTS).len(),
        2,
        "250 and 250, not one request more"
    );
    assert!(cache.state.truncated);
    let last_start = cache.events.last().unwrap().event.start;
    assert_eq!(cache.state.complete_through, last_start);
    assert!(
        cache.state.complete_through < cache.state.window_end,
        "nothing is claimed beyond the last event kept"
    );
    assert!(
        cache
            .events
            .windows(2)
            .all(|pair| pair[0].event.start <= pair[1].event.start),
        "ordered by start"
    );
}

#[test]
fn a_failed_read_keeps_the_earlier_copy_and_a_first_failed_read_stores_no_empty_list() {
    let healthy = Arc::new(AtomicBool::new(false));
    let switch = healthy.clone();
    let fake = google_fake(&["work"], move |_| {
        if switch.load(Ordering::Relaxed) {
            (200, json!({"items": [event("one", "One")]}))
        } else {
            (503, json!({}))
        }
    });
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a"]));

    let failed = syncer.refresh_upcoming(&mut store, "a", "work", now(), refresh_token);
    assert!(matches!(
        failed,
        Err(Error::Google(brief_google::Error::ServerUnavailable))
    ));
    assert_eq!(
        store.upcoming("a", "work").unwrap(),
        None,
        "a failed fetch is not a stored empty result"
    );

    healthy.store(true, Ordering::Relaxed);
    syncer
        .refresh_upcoming(&mut store, "a", "work", now(), refresh_token)
        .unwrap();
    let before = store.upcoming("a", "work").unwrap().unwrap();
    assert_eq!(before.events.len(), 1);

    // Google goes away: the next load is due, fails as unreachable and leaves the copy as it was.
    drop(fake);
    let due = now() + UPCOMING_MAX_AGE;
    let offline = syncer.refresh_upcoming(&mut store, "a", "work", due, refresh_token);
    assert!(matches!(
        offline,
        Err(Error::Google(brief_google::Error::Unreachable))
    ));
    assert_eq!(store.upcoming("a", "work").unwrap().unwrap(), before);
}

#[test]
fn two_accounts_with_the_same_calendar_id_keep_separate_copies_and_leave_with_their_account() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    let fake = google_fake(&["work"], move |request| {
        counter.fetch_add(1, Ordering::Relaxed);
        // Access tokens are `access-<refresh token>`: answer for whoever is asking.
        let title = if request.authorization.ends_with("refresh-a") {
            "From A"
        } else {
            "From B"
        };
        (200, json!({"items": [event("same", title)]}))
    });
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a", "b"]));

    for account_id in ["a", "b"] {
        syncer
            .refresh_upcoming(&mut store, account_id, "work", now(), refresh_token)
            .unwrap();
    }

    let title_of = |store: &Store, account_id: &str| {
        store.upcoming(account_id, "work").unwrap().unwrap().events[0]
            .event
            .title
            .clone()
    };
    assert_eq!(title_of(&store, "a"), "From A");
    assert_eq!(title_of(&store, "b"), "From B");
    assert_eq!(asked.load(Ordering::Relaxed), 2, "each account read once");

    store.remove_account("a").unwrap();
    assert_eq!(store.upcoming("a", "work").unwrap(), None);
    assert_eq!(title_of(&store, "b"), "From B");
}

#[test]
fn nothing_is_sent_for_a_calendar_or_credential_that_does_not_exist() {
    let fake = google_fake(&["work"], |_| (200, json!({"items": []})));
    let (mut syncer, mut store) = (syncer(&fake), seeded(&["a"]));

    assert!(matches!(
        syncer.refresh_upcoming(&mut store, "a", "other", now(), refresh_token),
        Err(Error::Google(brief_google::Error::NotFound))
    ));
    assert!(matches!(
        syncer.refresh_upcoming(&mut store, "a", "work", now(), |_| None),
        Err(Error::Vault)
    ));
    assert_eq!(fake.count("GET"), 0);

    // A real, empty answer is a success: an empty copy that says it was fetched.
    syncer
        .refresh_upcoming(&mut store, "a", "work", now(), refresh_token)
        .unwrap();
    let cache = store.upcoming("a", "work").unwrap().unwrap();
    assert!(cache.events.is_empty());
    assert_eq!(cache.state.fetched_at, now());
}

#[test]
fn only_the_most_recently_fetched_calendars_and_the_young_copies_are_kept() {
    let fake = google_fake(&["work"], |_| (200, json!({"items": []})));
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    let ids: Vec<String> = (0..14).map(|index| format!("cal{index}")).collect();
    let calendars: Vec<_> = ids.iter().map(|id| calendar(id)).collect();
    store.replace_calendars("a", &calendars).unwrap();
    for (index, id) in ids.iter().enumerate() {
        let at = now() + Duration::minutes(index as i64);
        // The fake answers every calendar path the same way; only the cache bookkeeping matters.
        syncer
            .refresh_upcoming(&mut store, "a", id, at, refresh_token)
            .unwrap();
    }

    let kept = ids
        .iter()
        .filter(|id| store.upcoming_state("a", id).unwrap().is_some())
        .count();
    assert_eq!(kept, 12);
    assert!(store.upcoming_state("a", "cal0").unwrap().is_none());
    assert!(store.upcoming_state("a", "cal13").unwrap().is_some());

    // Thirty days later the next fetch drops every older copy.
    let much_later = now() + Duration::days(31);
    syncer
        .refresh_upcoming(&mut store, "a", "cal5", much_later, refresh_token)
        .unwrap();
    let remaining: Vec<_> = ids
        .iter()
        .filter(|id| store.upcoming_state("a", id).unwrap().is_some())
        .collect();
    assert_eq!(remaining, ["cal5"]);
}
