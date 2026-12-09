//! Photos in the snapshot, with the in-memory cache and the test-owned Credential Manager
//! service. Downloading is tested in `brief-sync`; here the photo is put in the cache directly.

use super::reminders_and_offline::{EDITABLE, drain, inner, last_snapshot};
use super::*;
use brief_google::ImageFormat;
use brief_sync::Syncer;
use serde_json::json;

fn png() -> Vec<u8> {
    brief_google::test_png(128, 128)
}
const URL: &str = "https://lh3.googleusercontent.com/a/abc=s96-c";

fn snapshot_with_avatars(inner: &Inner, store: &Store, vault: &TestVault) -> Snapshot {
    let mut snapshot = build_snapshot(
        store,
        &vault.0,
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        Utc::now(),
    )
    .unwrap();
    inner.attach_avatars(&mut snapshot, store);

    snapshot
}

fn store_with_photo(account_ids: &[&str], photo_of: &str) -> Store {
    let store = store_with(account_ids);
    store
        .set_avatar(photo_of, URL, Some(&png()), Utc::now())
        .unwrap();

    store
}

#[test]
fn a_stored_photo_reaches_the_snapshot_of_its_own_account_only() {
    let vault = TestVault::new();
    let (inner, _receiver) = inner();
    let store = store_with_photo(&["a", "b"], "a");

    let snapshot = snapshot_with_avatars(&inner, &store, &vault);

    let avatar = snapshot.account_avatar("a").expect("a has a photo");
    assert_eq!(avatar.format, ImageFormat::Png);
    assert_eq!(&*avatar.bytes, png().as_slice());
    assert!(
        snapshot.account_avatar("b").is_none(),
        "no photo means the initial letter"
    );
    assert!(snapshot.account_avatar("unknown").is_none());
}

#[test]
fn the_same_allocation_is_shared_until_the_photo_changes_and_a_removed_account_drops_it() {
    let vault = TestVault::new();
    let (inner, _receiver) = inner();
    let store = store_with_photo(&["a"], "a");

    let first = snapshot_with_avatars(&inner, &store, &vault);
    let second = snapshot_with_avatars(&inner, &store, &vault);
    assert!(Arc::ptr_eq(
        &first.account_avatar("a").unwrap().bytes,
        &second.account_avatar("a").unwrap().bytes
    ));

    let mut newer = png();
    newer.extend(b"newer");
    store
        .set_avatar(
            "a",
            "https://lh3.googleusercontent.com/a/new",
            Some(&newer),
            Utc::now(),
        )
        .unwrap();
    let third = snapshot_with_avatars(&inner, &store, &vault);
    assert_eq!(&*third.account_avatar("a").unwrap().bytes, newer.as_slice());

    store.remove_account("a").unwrap();
    let after_disconnect = snapshot_with_avatars(&inner, &store, &vault);
    assert!(after_disconnect.account_avatar("a").is_none());
    assert!(inner.avatars.lock().unwrap().is_empty());
}

#[test]
fn a_stored_blob_that_is_not_a_picture_is_left_out() {
    let vault = TestVault::new();
    let (inner, _receiver) = inner();
    let store = store_with(&["a"]);
    store
        .set_avatar("a", URL, Some(b"<html>oops</html>"), Utc::now())
        .unwrap();

    assert!(
        snapshot_with_avatars(&inner, &store, &vault)
            .account_avatar("a")
            .is_none()
    );
}

#[test]
fn a_sync_round_whose_photo_cannot_be_fetched_publishes_none_and_the_initial_letter_stays() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    // Every request, including the picture's, gets JSON: not an image.
    let fake = serve(|path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/calendar/v3/users/me/calendarList" => (200, json!({"items": []})),
        _ => (200, json!({})),
    });
    let (inner, receiver) = inner();
    let mut store = store_with(&[]);
    store
        .upsert_account(&brief_google::Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "a".into(),
            picture: format!("{}/photo/abc", fake.origin),
        })
        .unwrap();
    let mut syncer = Syncer::new(google(&fake));

    inner.sync_round(&mut syncer, &mut store, &vault.0, Utc::now());

    let snapshot = last_snapshot(drain(&receiver));
    assert_eq!(snapshot.accounts.len(), 1);
    assert!(snapshot.account_avatar("a").is_none());
    assert_eq!(store.avatar_status("a").unwrap(), None);
}

#[test]
fn a_sign_in_that_reports_no_picture_removes_the_photo_from_the_next_snapshot() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let fake = serve(|path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/calendar/v3/users/me/calendarList" => (200, json!({"items": []})),
        _ => (404, json!({})),
    });
    let (inner, receiver) = inner();
    let mut store = store_with_photo(&["a"], "a");
    let mut syncer = Syncer::new(google(&fake));

    // The account has no picture URL (a sign-in stored the empty answer) but a photo is cached.
    inner.sync_round(&mut syncer, &mut store, &vault.0, Utc::now());

    let snapshot = last_snapshot(drain(&receiver));
    assert!(snapshot.account_avatar("a").is_none());
    assert!(!store.avatar_status("a").unwrap().unwrap().has_image);
}

fn signed_in_credentials(picture: &str) -> brief_google::Credentials {
    brief_google::Credentials {
        account: Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "A".into(),
            picture: picture.into(),
        },
        refresh_token: "refresh-a".into(),
        scope: EDITABLE.into(),
    }
}

#[test]
fn a_sign_in_replaces_the_picture_only_when_userinfo_could_say() {
    let vault = TestVault::new();
    let store = store_with(&[]);
    store
        .upsert_account(&Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "A".into(),
            picture: URL.into(),
        })
        .unwrap();
    let picture = |store: &Store| store.accounts().unwrap().remove(0).picture;

    // Could not say (no profile grant, a foreign host): the stored picture stays.
    keep_signed_in(&store, &vault.0, signed_in_credentials(""), true, false).unwrap();
    assert_eq!(picture(&store), URL);

    // A new URL replaces it.
    let newer = "https://lh3.googleusercontent.com/a/new";
    keep_signed_in(&store, &vault.0, signed_in_credentials(newer), true, true).unwrap();
    assert_eq!(picture(&store), newer);

    // Really none: stored as none, so the photo goes at the next refresh.
    keep_signed_in(&store, &vault.0, signed_in_credentials(""), true, true).unwrap();
    assert_eq!(picture(&store), "");
}

/// A fake whose image host takes `delay` to answer; everything else answers at once.
fn slow_image_host(delay: std::time::Duration) -> (Fake, Arc<AtomicUsize>) {
    let photo_requests = Arc::new(AtomicUsize::new(0));
    let counted = photo_requests.clone();
    let fake = serve(move |path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        path if path.starts_with("/photo/") => {
            counted.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(delay);

            (200, json!({}))
        }
        _ => (404, json!({})),
    });

    (fake, photo_requests)
}

fn store_with_picture_url(fake: &Fake) -> Store {
    let store = store_with(&[]);
    store
        .upsert_account(&Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "A".into(),
            picture: format!("{}/photo/abc", fake.origin),
        })
        .unwrap();

    store
}

fn queued_delete() -> QueuedWrite {
    QueuedWrite::Edit {
        request: brief_sync::WriteRequest {
            account_id: "a".into(),
            calendar_id: "work".into(),
            operation_id: "op-1".into(),
            change: brief_sync::Change::Delete {
                event_id: "event".into(),
                expected_revision: 1,
            },
        },
        extras: Box::default(),
    }
}

#[test]
fn a_stalled_image_host_holds_the_sync_thread_for_no_longer_than_the_avatar_timeout() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let (fake, photo_requests) = slow_image_host(std::time::Duration::from_millis(1500));
    let (inner, _receiver) = inner();
    let store = store_with_picture_url(&fake);
    let mut google = google(&fake);
    google.set_avatar_timeout(std::time::Duration::from_millis(300));
    let mut syncer = Syncer::new(google);

    let started = std::time::Instant::now();
    inner.refresh_avatars(&mut syncer, &store, &vault.0, Utc::now());

    assert!(
        started.elapsed() < std::time::Duration::from_millis(1200),
        "the host stalls for 1.5 s, the call must stop at its own limit"
    );
    assert_eq!(photo_requests.load(Ordering::SeqCst), 1);
    assert_eq!(store.avatar_status("a").unwrap(), None);
}

#[test]
fn a_queued_write_is_not_held_up_by_the_photo_fetch() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let (fake, photo_requests) = slow_image_host(std::time::Duration::from_millis(1500));
    let (inner, _receiver) = inner();
    let store = store_with_picture_url(&fake);
    let mut google = google(&fake);
    google.set_avatar_timeout(std::time::Duration::from_millis(300));
    let mut syncer = Syncer::new(google);
    inner.writes.lock().unwrap().push_back(queued_delete());

    let started = std::time::Instant::now();
    inner.refresh_avatars(&mut syncer, &store, &vault.0, Utc::now());

    assert!(started.elapsed() < std::time::Duration::from_millis(250));
    assert_eq!(
        photo_requests.load(Ordering::SeqCst),
        0,
        "no request starts while a write is waiting"
    );
    assert_eq!(
        inner.writes.lock().unwrap().len(),
        1,
        "the write is untouched"
    );
}
