//! Cache and journal behaviour on in-memory databases, plus one test-owned file for two connections.

use super::*;
use crate::sync::tests::{calendar, change, now, store};
use brief_google::EventChange;
use chrono::{Duration, Utc};

fn state() -> SyncState {
    SyncState {
        sync_token: "t".into(),
        window_start: now(),
        window_end: now(),
    }
}

fn operation(operation_id: &str) -> Operation {
    Operation {
        operation_id: operation_id.into(),
        account_id: "a".into(),
        calendar_id: "work".into(),
        event_id: "event".into(),
        kind: OperationKind::Create,
        state: OperationState::Pending,
    }
}

fn count(store: &Store) -> usize {
    let (from, to) = (now() - Duration::days(365), now() + Duration::days(365));

    store.events_between(from, to).unwrap().len()
}

#[test]
fn a_repeated_operation_id_returns_the_stored_entry_instead_of_starting_over() {
    let mut store = store(&["a"]);

    let first = store.begin_operation(&operation("op-1")).unwrap();
    assert_eq!(first.state, OperationState::Pending);
    store
        .finish_operation(&first, OperationState::Applied, None)
        .unwrap();
    let retried = store.begin_operation(&operation("op-1")).unwrap();

    assert_eq!(retried.state, OperationState::Applied);
    assert!(store.pending_operations().unwrap().is_empty());
}

#[test]
fn pending_and_uncertain_writes_need_reconciling_and_disappear_with_the_account() {
    let mut store = store(&["a"]);
    for (operation_id, state) in [
        ("pending", None),
        ("uncertain", Some(OperationState::Uncertain)),
        ("applied", Some(OperationState::Applied)),
        ("failed", Some(OperationState::Failed)),
    ] {
        let begun = store.begin_operation(&operation(operation_id)).unwrap();
        if let Some(state) = state {
            store.finish_operation(&begun, state, None).unwrap();
        }
    }

    let unfinished: Vec<_> = store
        .pending_operations()
        .unwrap()
        .into_iter()
        .map(|operation| operation.operation_id)
        .collect();
    assert_eq!(unfinished, ["pending", "uncertain"]);

    store.remove_account("a").unwrap();
    assert!(store.pending_operations().unwrap().is_empty());
}

#[test]
fn finished_operations_are_pruned_by_age_but_unknown_outcomes_never_are() {
    let mut store = store(&["a"]);
    for (operation_id, state) in [
        ("applied", OperationState::Applied),
        ("failed", OperationState::Failed),
        ("uncertain", OperationState::Uncertain),
    ] {
        let begun = store.begin_operation(&operation(operation_id)).unwrap();
        store.finish_operation(&begun, state, None).unwrap();
    }

    store
        .prune_operations_before(chrono::DateTime::UNIX_EPOCH)
        .unwrap();
    assert!(store.operation("applied").unwrap().is_some());

    store
        .prune_operations_before(Utc::now() + Duration::days(1))
        .unwrap();
    assert!(store.operation("applied").unwrap().is_none());
    assert!(store.operation("failed").unwrap().is_none());
    assert!(store.operation("uncertain").unwrap().is_some());
}

#[test]
fn finishing_an_operation_updates_the_cached_event_in_the_same_transaction() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let begun = store.begin_operation(&operation("op-1")).unwrap();

    store
        .finish_operation(&begun, OperationState::Applied, Some(&change("one", "One")))
        .unwrap();

    let cached = store
        .event("a", "work", "google:d29yaw:one")
        .unwrap()
        .unwrap();
    assert_eq!(cached.google.event.title, "One");
    assert_eq!(
        store.operation("op-1").unwrap().unwrap().state,
        OperationState::Applied
    );
}

#[test]
fn a_series_id_is_recognised_by_its_cached_instances() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let mut instance = change("series_20261015T020000Z", "Standup");
    if let EventChange::Upsert(google) = &mut instance {
        google.recurring_event_id = Some("series".into());
    }
    store
        .store_incremental_sync("a", "work", &[instance], "t1")
        .unwrap();

    assert!(store.has_instances_of("a", "work", "series").unwrap());
    assert!(!store.has_instances_of("a", "work", "other").unwrap());
    assert!(!store.has_instances_of("b", "work", "series").unwrap());
}

#[test]
fn a_series_tombstone_removes_its_instances_and_nothing_else() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let mut instance = change("series_20261015T020000Z", "Standup");
    if let EventChange::Upsert(google) = &mut instance {
        google.recurring_event_id = Some("series".into());
    }
    store
        .store_incremental_sync("a", "work", &[instance, change("other", "Other")], "t1")
        .unwrap();
    assert_eq!(count(&store), 2);

    let tombstone = EventChange::Deleted {
        event_id: "google:d29yaw:series".into(),
    };
    store
        .store_incremental_sync("a", "work", &[tombstone], "t2")
        .unwrap();

    let remaining = store
        .events_between(now() - Duration::days(365), now() + Duration::days(365))
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].google.event.title, "Other");
}

#[test]
fn a_calendar_missing_from_the_list_takes_its_events_with_it() {
    let mut store = store(&["a"]);
    store
        .replace_calendars("a", &[calendar("work"), calendar("home")])
        .unwrap();
    store
        .store_full_sync("a", "work", &[change("one", "One")], &state())
        .unwrap();

    store.replace_calendars("a", &[calendar("home")]).unwrap();

    assert_eq!(count(&store), 0);
    assert_eq!(store.calendars("a").unwrap().len(), 1);
    assert!(store.sync_state("a", "work").unwrap().is_none());
}

#[test]
fn events_keep_their_etag_and_operation_marker_through_the_cache() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let mut marked = change("one", "One");
    if let EventChange::Upsert(google) = &mut marked {
        google.operation_id = Some("op-9".into());
    }

    store
        .store_full_sync("a", "work", &[marked], &state())
        .unwrap();

    let cached = store
        .events_between(now() - Duration::days(365), now() + Duration::days(365))
        .unwrap();
    assert_eq!(cached[0].google.etag, "\"One\"");
    assert_eq!(cached[0].google.operation_id.as_deref(), Some("op-9"));
}

#[test]
fn two_connections_share_one_file_in_wal_mode() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-test-{}", uuid::Uuid::new_v4()));
    let writer = Store::open(&directory).unwrap();
    let reader = Store::open(&directory).unwrap();

    writer
        .upsert_account(&brief_google::Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "A".into(),
            picture: String::new(),
        })
        .unwrap();

    assert_eq!(reader.accounts().unwrap().len(), 1);
    let mode: String = reader
        .connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    drop((writer, reader));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_cache_made_before_event_colours_gets_the_column_and_keeps_its_events() {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(
            &SCHEMA
                .replace("    color_id TEXT,\n", "")
                .replace("    reminders TEXT,\n", ""),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO accounts VALUES ('a', 'a@example.com', 'a', '');
             INSERT INTO calendars (account_id, calendar_id, summary, is_primary, access_role, background_color, time_zone)
               VALUES ('a', 'work', 'work', 0, 'owner', '#123456', 'UTC');
             INSERT INTO events (account_id, calendar_id, event_id, title, start_at, end_at, timezone, all_day, description, location, color, revision, read_only, etag)
               VALUES ('a', 'work', 'old', 'Old', 1792000000, 1792003600, 'UTC', 0, '', '', 1193046, 7, 0, 'etag');",
        )
        .unwrap();

    let store = Store::configure(connection, Encryption::Plaintext).unwrap();

    let old = store.event("a", "work", "old").unwrap().unwrap();
    assert_eq!(old.google.event.title, "Old");
    assert_eq!(old.google.color_id, None);
    // Opening it again, with the column already there, changes nothing.
    let connection = store.connection;
    let store = Store::configure(connection, Encryption::Plaintext).unwrap();
    assert!(store.event("a", "work", "old").unwrap().is_some());
}

#[test]
fn an_events_own_colour_is_stored_and_survives_a_later_sync_of_the_same_event() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let EventChange::Upsert(mut coloured) = change("one", "One") else {
        unreachable!()
    };
    coloured.color_id = Some("11".into());
    store
        .store_incremental_sync("a", "work", &[EventChange::Upsert(coloured)], "t")
        .unwrap();

    let stored = store
        .event("a", "work", "google:d29yaw:one")
        .unwrap()
        .unwrap();
    assert_eq!(stored.google.color_id.as_deref(), Some("11"));

    // Google reports the event again without a colour: it was cleared there.
    store
        .store_incremental_sync("a", "work", &[change("one", "One")], "t2")
        .unwrap();
    let cleared = store
        .event("a", "work", "google:d29yaw:one")
        .unwrap()
        .unwrap();
    assert_eq!(cleared.google.color_id, None);
}

fn change_with_reminders(id: &str, reminders: Option<EventReminders>) -> EventChange {
    let EventChange::Upsert(mut event) = change(id, id) else {
        unreachable!()
    };
    event.reminders = reminders;

    EventChange::Upsert(event)
}

fn popup(minutes_before_start: u32) -> ReminderOverride {
    ReminderOverride {
        method: brief_model::ReminderMethod::Popup,
        minutes_before_start,
    }
}

#[test]
fn an_events_reminders_are_stored_replaced_and_cleared_with_the_event() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let own = EventReminders::Custom(vec![popup(30), popup(5)]);
    store
        .store_incremental_sync(
            "a",
            "work",
            &[
                change_with_reminders("own", Some(own.clone())),
                change_with_reminders("following", Some(EventReminders::UseCalendarDefaults)),
                change_with_reminders("unknown", None),
            ],
            "t",
        )
        .unwrap();

    let reminders_of = |store: &Store, id: &str| {
        store
            .event("a", "work", &format!("google:d29yaw:{id}"))
            .unwrap()
            .unwrap()
            .google
            .reminders
    };
    assert_eq!(reminders_of(&store, "own"), Some(own));
    assert_eq!(
        reminders_of(&store, "following"),
        Some(EventReminders::UseCalendarDefaults)
    );
    assert_eq!(reminders_of(&store, "unknown"), None);

    // The same event reported again with its reminders removed: no reminders at all.
    store
        .store_incremental_sync(
            "a",
            "work",
            &[change_with_reminders(
                "own",
                Some(EventReminders::Custom(Vec::new())),
            )],
            "t2",
        )
        .unwrap();
    assert_eq!(
        reminders_of(&store, "own"),
        Some(EventReminders::Custom(Vec::new()))
    );
}

#[test]
fn default_reminders_are_kept_per_calendar_and_account_and_resolve_event_lead_times() {
    let mut store = store(&["a", "b"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    store.replace_calendars("b", &[calendar("work")]).unwrap();
    let entry = |reminders: Vec<ReminderOverride>| CalendarEntry {
        calendar: calendar("work"),
        default_reminders: Some(reminders),
    };
    store
        .set_default_reminders("a", &[entry(vec![popup(45)])])
        .unwrap();

    let defaults = store.default_reminders().unwrap();
    assert_eq!(defaults.of_calendar("a", "work"), Some(&[popup(45)][..]));
    assert_eq!(
        defaults.of_calendar("b", "work"),
        None,
        "another account's calendar of the same id is not known yet"
    );

    store
        .store_incremental_sync(
            "a",
            "work",
            &[
                change_with_reminders("following", Some(EventReminders::UseCalendarDefaults)),
                change_with_reminders("own", Some(EventReminders::Custom(vec![popup(5)]))),
                change_with_reminders("silent", Some(EventReminders::Custom(Vec::new()))),
            ],
            "t",
        )
        .unwrap();
    let cached = |store: &Store, id: &str| {
        store
            .event("a", "work", &format!("google:d29yaw:{id}"))
            .unwrap()
            .unwrap()
    };
    assert_eq!(
        defaults.lead_minutes(&cached(&store, "following")),
        vec![45]
    );
    assert_eq!(defaults.lead_minutes(&cached(&store, "own")), vec![5]);
    assert!(defaults.lead_minutes(&cached(&store, "silent")).is_empty());

    // Defaults that were never read leave the legacy lead time instead of silence.
    let mut other = cached(&store, "following");
    other.account_id = "b".into();
    assert_eq!(
        defaults.lead_minutes(&other),
        vec![brief_model::FALLBACK_POPUP_MINUTES]
    );

    // A calendar that has none now: an empty list, not unknown.
    store
        .set_default_reminders("a", &[entry(Vec::new())])
        .unwrap();
    assert!(
        store
            .default_reminders()
            .unwrap()
            .lead_minutes(&cached(&store, "following"))
            .is_empty()
    );
}

#[test]
fn a_calendar_entry_without_default_reminders_is_stored_as_unknown_not_as_an_empty_list() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let entry = |default_reminders| CalendarEntry {
        calendar: calendar("work"),
        default_reminders,
    };

    store.set_default_reminders("a", &[entry(None)]).unwrap();
    assert_eq!(
        store.default_reminders().unwrap().of_calendar("a", "work"),
        None
    );

    store
        .set_default_reminders("a", &[entry(Some(Vec::new()))])
        .unwrap();
    assert_eq!(
        store.default_reminders().unwrap().of_calendar("a", "work"),
        Some(&[][..])
    );

    store.set_default_reminders("a", &[entry(None)]).unwrap();
    assert_eq!(
        store.default_reminders().unwrap().of_calendar("a", "work"),
        None,
        "an answer that leaves the field out does not keep an older value either"
    );
}

#[test]
fn a_cache_made_before_reminders_gets_the_columns_and_refetches_every_calendar() {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(
            &SCHEMA
                .replace("    reminders TEXT,\n", "")
                .replace("    default_reminders TEXT,\n", ""),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO accounts VALUES ('a', 'a@example.com', 'a', '');
             INSERT INTO calendars (account_id, calendar_id, summary, is_primary, access_role, background_color, time_zone, sync_token, window_start, window_end)
               VALUES ('a', 'work', 'work', 0, 'owner', '#123456', 'UTC', 'old-token', 1, 2);
             INSERT INTO events (account_id, calendar_id, event_id, title, start_at, end_at, timezone, all_day, description, location, color, revision, read_only, etag)
               VALUES ('a', 'work', 'old', 'Old', 1792000000, 1792003600, 'UTC', 0, '', '', 1193046, 7, 0, 'etag');",
        )
        .unwrap();

    let store = Store::configure(connection, Encryption::Plaintext).unwrap();

    assert_eq!(
        store
            .event("a", "work", "old")
            .unwrap()
            .unwrap()
            .google
            .reminders,
        None
    );
    assert_eq!(
        store.sync_state("a", "work").unwrap(),
        None,
        "the token is dropped so the next sync is a full one that reads the reminders"
    );
    assert_eq!(
        store.default_reminders().unwrap(),
        CalendarDefaultReminders::default()
    );

    // Opening it again must not drop a token that a later sync stored.
    store
        .connection
        .execute(
            "UPDATE calendars SET sync_token = 'fresh', window_start = 1, window_end = 2",
            [],
        )
        .unwrap();
    let store = Store::configure(store.connection, Encryption::Plaintext).unwrap();
    assert!(store.sync_state("a", "work").unwrap().is_some());
}

#[test]
fn the_cached_window_survives_a_dropped_sync_token() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    assert_eq!(store.cached_window("a", "work").unwrap(), None);
    store
        .store_full_sync("a", "work", &[change("one", "One")], &state())
        .unwrap();

    store.clear_sync_token("a", "work").unwrap();

    assert!(store.sync_state("a", "work").unwrap().is_none());
    assert_eq!(
        store.cached_window("a", "work").unwrap(),
        Some((state().window_start, state().window_end))
    );
    assert_eq!(count(&store), 1);
}

/// A cache file in the shape an older build left: no colour, reminder or default-reminder column.
fn write_old_cache(path: &Path) {
    let connection = Connection::open(path).unwrap();
    // Every older build already ran in WAL mode; the switch itself is not what is tested here.
    connection
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    connection
        .execute_batch(
            &SCHEMA
                .replace("    color_id TEXT,\n", "")
                .replace("    reminders TEXT,\n", "")
                .replace("    default_reminders TEXT,\n", ""),
        )
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO accounts VALUES ('a', 'a@example.com', 'a', '');
             INSERT INTO calendars (account_id, calendar_id, summary, is_primary, access_role, background_color, time_zone, sync_token, window_start, window_end)
               VALUES ('a', 'work', 'work', 0, 'owner', '#123456', 'UTC', 'old-token', 1, 2);",
        )
        .unwrap();
}

#[test]
fn a_second_process_migrating_the_same_file_waits_and_finds_nothing_left_to_do() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("calendar.db");
    write_old_cache(&path);

    // The first process holds the write lock, has added one column and has not committed yet.
    let first = Connection::open(&path).unwrap();
    first.execute_batch("BEGIN IMMEDIATE").unwrap();
    first
        .execute_batch("ALTER TABLE events ADD COLUMN color_id TEXT")
        .unwrap();
    let (started, wait_for_second) = std::sync::mpsc::channel();
    let second_path = path.clone();
    let second = std::thread::spawn(move || {
        let connection = Connection::open(second_path).unwrap();
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        started.send(()).unwrap();

        add_missing_columns(&connection)
    });
    wait_for_second.recv().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    first.execute_batch("COMMIT").unwrap();

    second
        .join()
        .unwrap()
        .expect("the second migration must treat the added column as done, not fail");
    let store = Store::configure(Connection::open(&path).unwrap(), Encryption::Plaintext).unwrap();
    assert!(store.event("a", "work", "none").unwrap().is_none());
    drop((first, store));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn many_connections_opening_an_old_file_at_once_all_succeed_and_drop_the_tokens_once() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("calendar.db");
    write_old_cache(&path);

    let openers: Vec<_> = (0..6)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || {
                Store::configure(Connection::open(path).unwrap(), Encryption::Plaintext).map(drop)
            })
        })
        .collect();
    for opener in openers {
        opener
            .join()
            .unwrap()
            .expect("every opener migrates or finds it done");
    }

    let store = Store::configure(Connection::open(&path).unwrap(), Encryption::Plaintext).unwrap();
    assert_eq!(store.sync_state("a", "work").unwrap(), None);
    store
        .connection
        .execute("UPDATE calendars SET sync_token = 'fresh'", [])
        .unwrap();
    // Another start after the migration keeps the token a sync stored.
    let again = Store::configure(Connection::open(&path).unwrap(), Encryption::Plaintext).unwrap();
    assert!(again.sync_state("a", "work").unwrap().is_some());
    drop((store, again));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn an_already_added_column_is_reported_as_not_added_here() {
    let store = store(&[]);

    assert!(
        !add_column_if_missing(&store.connection, "events", "color_id", "TEXT").unwrap(),
        "present columns are left alone"
    );
    assert!(add_column_if_missing(&store.connection, "events", "scratch_note", "TEXT").unwrap());
    assert!(!add_column_if_missing(&store.connection, "events", "scratch_note", "TEXT").unwrap());
}

fn event_on(id: &str, day: u32, location: &str, details: brief_model::EventDetails) -> EventChange {
    let EventChange::Upsert(mut event) = change(id, id) else {
        unreachable!()
    };
    event.event.location = location.into();
    event.event.start += Duration::days(i64::from(day));
    event.event.end += Duration::days(i64::from(day));
    event.details = details;

    EventChange::Upsert(event)
}

fn guests(list: &[(&str, Option<&str>)]) -> brief_model::EventDetails {
    brief_model::EventDetails {
        attendees: list
            .iter()
            .map(|(email, name)| brief_model::Attendee::invitee(email, *name))
            .chain([brief_model::Attendee {
                is_self: true,
                ..brief_model::Attendee::invitee("me@example.com", None)
            }])
            .collect(),
        ..brief_model::EventDetails::default()
    }
}

#[test]
fn details_are_stored_with_the_event_and_a_default_row_stores_none() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let details = brief_model::EventDetails {
        meet_link: Some("https://meet.google.com/abc-defg-hij".into()),
        availability: brief_model::Availability::Free,
        visibility: brief_model::Visibility::Private,
        recurrence: Vec::new(),
        ..guests(&[("ann@example.com", Some("Ann"))])
    };
    store
        .store_full_sync(
            "a",
            "work",
            &[
                event_on("rich", 0, "", details.clone()),
                event_on("plain", 1, "", Default::default()),
            ],
            &state(),
        )
        .unwrap();

    let read = store
        .event("a", "work", "google:d29yaw:rich")
        .unwrap()
        .unwrap();
    assert_eq!(read.google.details, details);
    let stored: Option<String> = store
        .connection
        .query_row(
            "SELECT details FROM events WHERE event_id = 'google:d29yaw:plain'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, None);
}

#[test]
fn past_guests_are_ranked_by_use_then_recency_per_account_without_the_user_or_rooms() {
    let mut store = store(&["a", "b"]);
    for account in ["a", "b"] {
        store
            .replace_calendars(account, &[calendar("work")])
            .unwrap();
    }
    let room = brief_model::EventDetails {
        attendees: vec![brief_model::Attendee {
            resource: true,
            ..brief_model::Attendee::invitee("room@example.com", None)
        }],
        ..Default::default()
    };
    store
        .store_full_sync(
            "a",
            "work",
            &[
                event_on(
                    "one",
                    0,
                    "",
                    guests(&[("ann@example.com", None), ("bob@example.com", Some("Bob"))]),
                ),
                event_on(
                    "two",
                    1,
                    "",
                    guests(&[("ANN@example.com", Some("Ann Lee"))]),
                ),
                event_on("three", 2, "", guests(&[("cy@example.com", None)])),
                event_on("room", 3, "", room),
            ],
            &state(),
        )
        .unwrap();
    store
        .store_full_sync(
            "b",
            "work",
            &[event_on(
                "other",
                0,
                "",
                guests(&[("zed@example.com", None)]),
            )],
            &state(),
        )
        .unwrap();

    let suggestions = store.past_attendees("a", 10).unwrap();

    let emails: Vec<_> = suggestions
        .iter()
        .map(|s| s.email.to_ascii_lowercase())
        .collect();
    assert_eq!(
        emails,
        ["ann@example.com", "cy@example.com", "bob@example.com"]
    );
    assert_eq!(suggestions[0].times_used, 2);
    assert_eq!(
        suggestions[0].display_name.as_deref(),
        Some("Ann Lee"),
        "the latest name wins"
    );
    assert_eq!(store.past_attendees("a", 1).unwrap().len(), 1);
    assert_eq!(
        store.past_attendees("b", 10).unwrap().len(),
        1,
        "another account's guests stay apart"
    );
}

#[test]
fn past_locations_are_ranked_by_use_then_recency_and_skip_empty_ones() {
    let mut store = store(&["a", "b"]);
    for account in ["a", "b"] {
        store
            .replace_calendars(account, &[calendar("work")])
            .unwrap();
    }
    let none = brief_model::EventDetails::default;
    store
        .store_full_sync(
            "a",
            "work",
            &[
                event_on("one", 0, "Cafe Kopi", none()),
                event_on("two", 1, " Cafe Kopi ", none()),
                event_on("three", 2, "Office", none()),
                event_on("four", 3, "Library", none()),
                event_on("five", 4, "", none()),
            ],
            &state(),
        )
        .unwrap();
    store
        .store_full_sync(
            "b",
            "work",
            &[event_on("six", 0, "Elsewhere", none())],
            &state(),
        )
        .unwrap();

    let places = store.past_locations("a", 10).unwrap();

    let names: Vec<_> = places.iter().map(|place| place.location.as_str()).collect();
    assert_eq!(names, ["Cafe Kopi", "Library", "Office"]);
    assert_eq!(places[0].times_used, 2);
    assert_eq!(store.past_locations("a", 2).unwrap().len(), 2);
}

#[test]
fn a_cache_made_before_event_details_gets_the_column_and_refetches_every_calendar() {
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(&SCHEMA.replace("    details TEXT,\n", ""))
        .unwrap();
    connection
        .execute_batch(
            "INSERT INTO accounts VALUES ('a', 'a@example.com', 'a', '');
             INSERT INTO calendars (account_id, calendar_id, summary, is_primary, access_role, background_color, time_zone, sync_token, window_start, window_end)
               VALUES ('a', 'work', 'work', 0, 'owner', '#123456', 'UTC', 'old-token', 1, 2);
             INSERT INTO events (account_id, calendar_id, event_id, title, start_at, end_at, timezone, all_day, description, location, color, revision, read_only, etag)
               VALUES ('a', 'work', 'old', 'Old', 1792000000, 1792003600, 'UTC', 0, '', '', 1193046, 7, 0, 'etag');
             INSERT INTO upcoming_state (account_id, calendar_id, fetched_at, window_start, window_end, complete_through, truncated, dirty, zone)
               VALUES ('a', 'work', 1, 1, 2, 2, 0, 0, 'UTC');",
        )
        .unwrap();

    let store = Store::configure(connection, Encryption::Plaintext).unwrap();

    let old = store.event("a", "work", "old").unwrap().unwrap();
    assert!(old.google.details.is_default());
    assert_eq!(store.sync_state("a", "work").unwrap(), None);
    assert!(
        store.upcoming("a", "work").unwrap().is_none(),
        "the long-range copy is read again"
    );
    store
        .connection
        .prepare("SELECT details FROM upcoming_events LIMIT 1")
        .expect("the long-range table has the column too");
}

#[test]
fn series_rules_and_move_destinations_are_kept_and_series_nobody_shows_are_pruned() {
    let mut store = store(&["a"]);
    store.replace_calendars("a", &[calendar("work")]).unwrap();
    let record = SeriesRecord {
        recurrence: vec!["RRULE:FREQ=DAILY".into()],
        start_date: chrono::NaiveDate::from_ymd_opt(2026, 10, 8).unwrap(),
        timezone: "Asia/Jakarta".into(),
        etag: "\"m1\"".into(),
    };
    store.save_series("a", "work", "shown", &record).unwrap();
    store.save_series("a", "work", "gone", &record).unwrap();
    let EventChange::Upsert(mut occurrence) = change("shown_20261015", "Standup") else {
        unreachable!()
    };
    occurrence.recurring_event_id = Some("shown".into());
    store
        .store_full_sync("a", "work", &[EventChange::Upsert(occurrence)], &state())
        .unwrap();

    assert_eq!(store.series().unwrap().len(), 2);
    store
        .prune_ended_before(now() - Duration::days(365))
        .unwrap();

    let kept = store.series().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[&("a".into(), "work".into(), "shown".into())], record);

    store.begin_operation(&operation("plain")).unwrap();
    assert_eq!(store.move_destination("plain").unwrap(), None);
    store
        .begin_move_operation(&operation("move"), "other")
        .unwrap();
    assert_eq!(
        store.move_destination("move").unwrap().as_deref(),
        Some("other")
    );
}

/// The mail tables an older build left in the cache file, with the foreign keys they had.
const OLD_MAIL_TABLES: &str = "
CREATE TABLE mail_state (
    account_id TEXT PRIMARY KEY REFERENCES accounts(account_id) ON DELETE CASCADE,
    history_id TEXT, synced_at INTEGER
) WITHOUT ROWID;
CREATE TABLE mail_labels (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    label_id TEXT NOT NULL, name TEXT NOT NULL, is_system INTEGER NOT NULL,
    PRIMARY KEY (account_id, label_id)
) WITHOUT ROWID;
CREATE TABLE mail_messages (
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    message_id TEXT NOT NULL, thread_id TEXT NOT NULL, from_name TEXT NOT NULL,
    from_address TEXT NOT NULL, subject TEXT NOT NULL, snippet TEXT NOT NULL,
    received_at INTEGER NOT NULL, unread INTEGER NOT NULL, starred INTEGER NOT NULL,
    has_attachments INTEGER NOT NULL, folder TEXT NOT NULL, labels TEXT NOT NULL,
    to_line TEXT NOT NULL, cc_line TEXT NOT NULL, rfc_message_id TEXT NOT NULL,
    references_header TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id)
) WITHOUT ROWID;
CREATE INDEX mail_messages_received ON mail_messages (received_at);
CREATE TABLE mail_bodies (
    account_id TEXT NOT NULL, message_id TEXT NOT NULL, blocks TEXT NOT NULL,
    attachments TEXT NOT NULL,
    PRIMARY KEY (account_id, message_id),
    FOREIGN KEY (account_id, message_id) REFERENCES mail_messages(account_id, message_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE mail_sends (
    operation_id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    rfc_message_id TEXT NOT NULL, thread_id TEXT NOT NULL, state TEXT NOT NULL,
    message_id TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    issued INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
INSERT INTO mail_state VALUES ('a', 'history', 1);
INSERT INTO mail_labels VALUES ('a', 'INBOX', 'Inbox', 1);
INSERT INTO mail_messages VALUES ('a', 'm1', 't1', 'Ann', 'ann@example.com', 'Hello', 'snippet',
    1, 1, 0, 0, 'inbox', '[]', '', '', '<id@example.com>', '');
INSERT INTO mail_bodies VALUES ('a', 'm1', '[]', '[]');
INSERT INTO mail_sends (operation_id, account_id, rfc_message_id, thread_id, state)
    VALUES ('send-1', 'a', '<id@example.com>', 't1', 'sent');
";

fn table_names(store: &Store) -> Vec<String> {
    store
        .connection
        .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'index') ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn opening_a_cache_that_still_has_the_mail_tables_drops_them_and_keeps_the_calendar() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("calendar.db");
    {
        let mut store = Store::open(&directory).unwrap();
        store
            .upsert_account(&brief_google::Account {
                account_id: "a".into(),
                email: "a@example.com".into(),
                name: "A".into(),
                picture: String::new(),
            })
            .unwrap();
        store.replace_calendars("a", &[calendar("work")]).unwrap();
        store
            .store_full_sync("a", "work", &[change("one", "One")], &state())
            .unwrap();
        store.connection.execute_batch(OLD_MAIL_TABLES).unwrap();
        assert!(table_names(&store).contains(&"mail_messages".to_owned()));
    }

    let store = Store::open(&directory).unwrap();

    assert_eq!(
        store.encryption() == Encryption::Encrypted,
        ENCRYPTED_BUILD,
        "the SQLCipher build opens the file encrypted"
    );
    let names = table_names(&store);
    assert!(
        names.iter().all(|name| !name.contains("mail")),
        "left behind: {names:?}"
    );
    assert_eq!(store.accounts().unwrap().len(), 1);
    assert_eq!(store.calendars("a").unwrap().len(), 1);
    assert_eq!(count(&store), 1);
    assert!(store.sync_state("a", "work").unwrap().is_some());
    // A cache without the tables opens again without trouble.
    drop(store);
    Store::open(&directory).unwrap();
    assert!(path.exists());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_failed_clean_up_of_the_mail_tables_does_not_stop_the_store_opening() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-test-{}", uuid::Uuid::new_v4()));
    {
        let mut store = Store::open(&directory).unwrap();
        store
            .upsert_account(&brief_google::Account {
                account_id: "a".into(),
                email: "a@example.com".into(),
                name: "A".into(),
                picture: String::new(),
            })
            .unwrap();
        store.replace_calendars("a", &[calendar("work")]).unwrap();
        store
            .store_full_sync("a", "work", &[change("one", "One")], &state())
            .unwrap();
        // `DROP TABLE` refuses a view of that name, so the last drop fails.
        store
            .connection
            .execute_batch("CREATE VIEW mail_sends AS SELECT 1 AS operation_id")
            .unwrap();
    }

    let store = Store::open(&directory).unwrap();

    assert_eq!(
        store.encryption() == Encryption::Encrypted,
        ENCRYPTED_BUILD,
        "the SQLCipher build opens the file encrypted"
    );
    let view_left: i64 = store
        .connection
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'view' AND name = 'mail_sends'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(view_left, 1, "the failing drop really ran and failed");
    assert_eq!(store.accounts().unwrap().len(), 1);
    assert_eq!(count(&store), 1);
    assert!(store.sync_state("a", "work").unwrap().is_some());
    drop(store);
    std::fs::remove_dir_all(directory).unwrap();
}
