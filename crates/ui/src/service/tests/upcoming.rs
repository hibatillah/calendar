//! The calendar events list through the service. The fake Google, the in-memory cache and the
//! test-owned Credential Manager service stand in for the real ones: these tests show how the
//! list is assembled, kept and marked, not what Google returns for a real calendar.

use super::reminders_and_offline::{
    EDITABLE, cached_event, drain, inner, last_snapshot, seeded_store,
};
use super::*;
use brief_sync::SyncState;
use chrono::Timelike;

fn in_days(days: i64) -> DateTime<Utc> {
    (Utc::now() + Duration::days(days))
        .with_nanosecond(0)
        .unwrap()
}

/// A timed event as Google sends it.
fn timed(id: &str, start: DateTime<Utc>, title: &str) -> Value {
    json!({"id": id, "etag": "\"t\"", "summary": title,
        "start": {"dateTime": start.to_rfc3339()},
        "end": {"dateTime": (start + Duration::hours(1)).to_rfc3339()}})
}

/// One instance of a yearly all-day birthday, ending on the next date (Google's exclusive end).
fn birthday(days_ahead: i64) -> Value {
    let day = in_days(days_ahead).date_naive();

    json!({"id": format!("bday{}", day.format("%Y%m%d")), "etag": "\"b\"", "summary": "Birthday",
        "recurringEventId": "bday",
        "start": {"date": day.to_string()},
        "end": {"date": day.succ_opt().unwrap().to_string()}})
}

fn token() -> (u16, Value) {
    (200, json!({"access_token": "access", "expires_in": 3600}))
}

/// Everything one test needs: a handle whose messages the test reads, the sync thread's state and
/// the fake Google (dropped to simulate no network).
struct Rig {
    inner: Arc<Inner>,
    handle: Handle,
    messages: mpsc::Receiver<Message>,
    receiver: Receiver<Update>,
    store: Store,
    vault: TestVault,
    syncer: Syncer,
    #[allow(dead_code, reason = "holds the fake server open until it is dropped")]
    fake: Option<Fake>,
}

fn rig(fake: Fake, store: Store) -> Rig {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    vault.grant("b", EDITABLE);
    let syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let (inner, receiver) = inner();
    let (sync, messages) = mpsc::channel();

    Rig {
        handle: Handle {
            inner: inner.clone(),
            sync,
        },
        inner,
        messages,
        receiver,
        store,
        vault,
        syncer,
        fake: Some(fake),
    }
}

impl Rig {
    /// `load_upcoming`, then what the sync thread does with the queued read, then the snapshot.
    fn load(&mut self, account_id: &str, calendar_id: &str) -> Snapshot {
        self.handle.load_upcoming(account_id, calendar_id);
        let job = self
            .inner
            .upcoming_jobs
            .lock()
            .unwrap()
            .pop_front()
            .unwrap();
        self.inner
            .run_upcoming_job(job, &mut self.syncer, &mut self.store, &self.vault.0);

        last_snapshot(drain(&self.receiver))
    }

    fn publish(&self) -> Snapshot {
        self.inner.publish(&self.store, &self.vault.0);

        last_snapshot(drain(&self.receiver))
    }

    fn offline(&mut self) {
        self.fake = None;
    }
}

fn titles(events: &UpcomingEvents) -> Vec<&str> {
    events
        .events
        .iter()
        .map(|event| event.title.as_str())
        .collect()
}

fn with_near_event() -> Store {
    let mut store = seeded_store(Vec::new());
    store
        .store_incremental_sync("a", "work", &[cached_event("near", None)], "token")
        .unwrap();

    store
}

#[test]
fn the_list_joins_the_cache_window_and_the_far_read_with_identity_and_read_only_beyond_the_cache() {
    let fake = serve(|path, _| match path {
        "/token" => token(),
        EVENTS => (
            200,
            json!({"items": [
                // Inside the cache window: the synced copy wins, and what the cache lacks is gone.
                timed("near", in_days(1), "Old copy of near"),
                timed("deleted", in_days(10), "Deleted since"),
                // Years ahead, each instance of a yearly series.
                birthday(400), birthday(765), birthday(1130), birthday(1495),
            ]}),
        ),
        _ => (404, json!({})),
    });
    let mut rig = rig(fake, with_near_event());

    // Asked twice: one read is queued and one run is woken, and the list says it is loading.
    rig.handle.load_upcoming("a", "work");
    rig.handle.load_upcoming("a", "work");
    assert_eq!(rig.messages.try_iter().count(), 1);
    assert_eq!(rig.inner.upcoming_jobs.lock().unwrap().len(), 1);
    let waiting = rig.publish().upcoming_events("a", "work");
    assert!(waiting.loading && waiting.fetched_at.is_none() && waiting.error.is_none());
    assert_eq!(titles(&waiting), ["near"], "the cache window shows at once");
    assert!(waiting.complete_through.is_some(), "and says where it ends");
    let job = rig.inner.upcoming_jobs.lock().unwrap().pop_front().unwrap();
    rig.inner
        .run_upcoming_job(job, &mut rig.syncer, &mut rig.store, &rig.vault.0);

    let snapshot = last_snapshot(drain(&rig.receiver));
    let list = snapshot.upcoming_events("a", "work");
    assert!(!list.loading && list.error.is_none() && !list.stale && !list.truncated);
    assert!(list.fetched_at.is_some());
    assert_eq!(
        titles(&list),
        ["near", "Birthday", "Birthday", "Birthday", "Birthday"]
    );
    assert!(
        list.events
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start)
    );
    assert!(
        list.complete_through.unwrap() > in_days(1800),
        "a complete read is complete through the whole range"
    );

    let (near, far) = (&list.events[0], &list.events[1..]);
    assert_eq!(near.calendar_id, "a/work");
    assert!(near.event_id.starts_with("a/work/") && !near.read_only);
    for event in far {
        assert_eq!(event.calendar_id, "a/work");
        assert!(event.event_id.starts_with("a/work/"));
        assert!(event.all_day && event.read_only);
        assert_eq!(
            event.end - event.start,
            Duration::days(1),
            "exclusive all-day end"
        );
        assert!(snapshot.recurring.contains(&event.event_id));
    }
    assert!(!snapshot.recurring.contains(&near.event_id));
    assert_eq!(
        snapshot.upcoming_events("a", "nothing"),
        UpcomingEvents::default(),
        "a calendar nobody asked for has no list"
    );

    // Closing the panel drops the list from later snapshots; the copy stays cached.
    rig.handle.release_upcoming("a", "work");
    assert_eq!(
        rig.publish().upcoming_events("a", "work"),
        UpcomingEvents::default()
    );
    assert!(rig.store.upcoming("a", "work").unwrap().is_some());
}

#[test]
fn offline_keeps_the_last_list_marked_saved_and_never_turns_into_an_empty_calendar() {
    let fake = serve(|path, _| match path {
        "/token" => token(),
        EVENTS => (200, json!({"items": [birthday(400), birthday(765)]})),
        _ => (404, json!({})),
    });
    let mut store = with_near_event();
    let other = brief_google::Calendar {
        id: "other".into(),
        summary: "Other".into(),
        primary: false,
        access_role: "owner".into(),
        background_color: "#445566".into(),
        time_zone: "Asia/Jakarta".into(),
    };
    let work = store.calendars("a").unwrap().remove(0);
    store.replace_calendars("a", &[work, other]).unwrap();
    store
        .store_incremental_sync("a", "other", &[cached_event("other-near", None)], "token")
        .unwrap();
    let mut rig = rig(fake, store);

    let online = rig.load("a", "work").upcoming_events("a", "work");
    assert_eq!(online.events.len(), 3);
    assert!(!online.stale);

    // The next load is due (an edit outdated the copy) and Google cannot be reached.
    rig.offline();
    rig.store.mark_upcoming_dirty("a", "work").unwrap();
    let offline = rig.load("a", "work").upcoming_events("a", "work");
    assert_eq!(offline.events, online.events, "the saved list stays whole");
    assert!(offline.stale && !offline.loading);
    assert_eq!(offline.fetched_at, online.fetched_at);
    assert!(
        offline
            .error
            .as_deref()
            .is_some_and(|reason| !reason.is_empty()),
        "the reason is shown next to the events"
    );

    // A calendar that was never read still shows its cache window, flagged as unfinished.
    let unread = rig.load("a", "other").upcoming_events("a", "other");
    assert_eq!(titles(&unread), ["other-near"]);
    assert!(unread.fetched_at.is_none() && unread.stale && unread.error.is_some());
    assert!(unread.complete_through.is_some());

    // Google answers again: the error clears.
    let back = serve(|path, _| match path {
        "/token" => token(),
        _ => (200, json!({"items": []})),
    });
    rig.syncer = Syncer::with_zone_source(google(&back), || Some(chrono_tz::Asia::Jakarta));
    rig.fake = Some(back);
    let recovered = rig.load("a", "work").upcoming_events("a", "work");
    assert!(recovered.error.is_none() && !recovered.stale);
    assert_eq!(
        titles(&recovered),
        ["near"],
        "a real empty answer is a success"
    );
}

#[test]
fn a_calendar_id_shared_by_two_accounts_keeps_two_lists() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let fake = serve(move |path, _| match path {
        "/token" => token(),
        EVENTS => {
            // The first read is account a's, the second account b's.
            let title = if counter.fetch_add(1, Ordering::Relaxed) == 0 {
                "Only for A"
            } else {
                "Only for B"
            };
            (
                200,
                json!({"items": [timed("shared", in_days(500), title)]}),
            )
        }
        _ => (404, json!({})),
    });
    let mut store = store_with(&["a", "b"]);
    for account_id in ["a", "b"] {
        store
            .replace_calendars(
                account_id,
                &[brief_google::Calendar {
                    id: "work".into(),
                    summary: "Work".into(),
                    primary: true,
                    access_role: "owner".into(),
                    background_color: "#112233".into(),
                    time_zone: "Asia/Jakarta".into(),
                }],
            )
            .unwrap();
        store
            .store_full_sync(
                account_id,
                "work",
                &[],
                &SyncState {
                    sync_token: "token".into(),
                    window_start: Utc::now() - Duration::days(30),
                    window_end: Utc::now() + Duration::days(180),
                },
            )
            .unwrap();
    }
    let mut rig = rig(fake, store);

    rig.load("a", "work");
    let snapshot = rig.load("b", "work");

    let (a, b) = (
        snapshot.upcoming_events("a", "work"),
        snapshot.upcoming_events("b", "work"),
    );
    assert_eq!(
        (titles(&a), titles(&b)),
        (vec!["Only for A"], vec!["Only for B"])
    );
    assert!(a.events[0].event_id.starts_with("a/work/"));
    assert!(b.events[0].event_id.starts_with("b/work/"));
    assert_ne!(a.events[0].event_id, b.events[0].event_id);
    assert_eq!(reads.load(Ordering::Relaxed), 2);

    // Disconnecting one account removes its list and leaves the other.
    rig.inner.forget_account_upcoming("a");
    rig.store.remove_account("a").unwrap();
    assert_eq!(rig.store.upcoming("a", "work").unwrap(), None);
    let after = rig.publish();
    assert_eq!(
        after.upcoming_events("a", "work"),
        UpcomingEvents::default()
    );
    assert_eq!(titles(&after.upcoming_events("b", "work")), ["Only for B"]);
}

#[test]
fn an_edit_outdates_the_far_copy_and_the_next_load_reads_it_again() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counter = reads.clone();
    let fake = serve(move |path, query_and_body| match path {
        "/token" => token(),
        EVENTS => match query_and_body.find('{') {
            // A create: echo what was sent, with the answer's etag.
            Some(start) => {
                let mut event: Value = serde_json::from_str(&query_and_body[start..]).unwrap();
                event["etag"] = "\"1\"".into();
                event["updated"] = "2026-10-02T00:00:00Z".into();
                (200, event)
            }
            None => {
                counter.fetch_add(1, Ordering::Relaxed);
                (200, json!({"items": [birthday(400)]}))
            }
        },
        _ => (404, json!({})),
    });
    let mut rig = rig(fake, with_near_event());
    rig.load("a", "work");
    assert!(!rig.publish().upcoming_events("a", "work").stale);

    let start = in_days(2);
    rig.inner.run_write(
        QueuedWrite::Edit {
            request: WriteRequest {
                account_id: "a".into(),
                calendar_id: "work".into(),
                operation_id: "op-1".into(),
                change: brief_sync::Change::Create(CalendarEvent {
                    event_id: uuid::Uuid::new_v4().to_string(),
                    calendar_id: "work".into(),
                    title: "Added".into(),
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
                reminders: None,
                ..Default::default()
            }
            .into(),
        },
        &mut rig.syncer,
        &mut rig.store,
        &rig.vault.0,
    );
    let after_write = last_snapshot(drain(&rig.receiver)).upcoming_events("a", "work");
    assert!(after_write.stale, "the copy is out of date");
    assert!(
        titles(&after_write).contains(&"Added"),
        "the new event shows at once, from the cache window"
    );

    let refreshed = rig.load("a", "work").upcoming_events("a", "work");
    assert!(!refreshed.stale);
    assert_eq!(reads.load(Ordering::Relaxed), 2, "read again, once");
}

#[test]
fn a_read_cut_at_the_cap_inside_the_cache_window_still_reports_the_window_as_complete() {
    // Every page is full and says another follows; the starts are an hour apart from tomorrow, so
    // 500 of them end about three weeks out, well inside the cache window.
    let fake = serve(|path, query| match path {
        "/token" => token(),
        EVENTS => {
            let size: usize = param(query, "maxResults").unwrap().parse().unwrap();
            let first: usize = param(query, "pageToken").map_or(0, |token| token.parse().unwrap());
            let items: Vec<Value> = (first..first + size)
                .map(|index| {
                    timed(
                        &format!("e{index}"),
                        in_days(1) + Duration::hours(index as i64),
                        "Hourly",
                    )
                })
                .collect();

            (
                200,
                json!({"nextPageToken": (first + size).to_string(), "items": items}),
            )
        }
        _ => (404, json!({})),
    });
    let mut rig = rig(fake, with_near_event());

    let snapshot = rig.load("a", "work");

    let list = snapshot.upcoming_events("a", "work");
    assert!(list.truncated, "Google had more than the cap");
    assert_eq!(
        titles(&list),
        ["near"],
        "the window's events come from the cache"
    );
    assert_eq!(list.complete_through, snapshot.covered.map(|(_, end)| end));
    assert!(list.error.is_none() && list.fetched_at.is_some());
}
