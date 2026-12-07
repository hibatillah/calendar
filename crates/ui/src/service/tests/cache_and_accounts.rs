//! Cache coverage, snapshot order, preference files and account changes through the service. The
//! in-memory cache, temporary folders and the test-owned Credential Manager service stand in for
//! the real ones.

use super::reminders_and_offline::{EDITABLE, cached_event, seeded_store, snapshot_of};
use super::*;

#[test]
fn a_calendar_whose_sync_token_was_dropped_keeps_its_events_in_the_snapshot() {
    let vault = TestVault::new();
    vault.grant("a", EDITABLE);
    let mut store = seeded_store(Vec::new());
    store
        .store_incremental_sync("a", "work", &[cached_event("kept", None)], "token")
        .unwrap();
    assert_eq!(snapshot_of(&store, &vault).events.len(), 1);

    // A 410, a zone change and the reminders migration all end here: no token, events still cached.
    store.clear_sync_token("a", "work").unwrap();
    let snapshot = snapshot_of(&store, &vault);

    assert!(
        snapshot.covered.is_some(),
        "the window stays known without the token"
    );
    assert_eq!(
        snapshot.events.len(),
        1,
        "cached events must not vanish while the resync is pending"
    );
}

fn temporary_directory() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("brief-service-test-{}", uuid::Uuid::new_v4()))
}

// ---- snapshot order ----

#[test]
fn a_snapshot_is_built_and_sent_under_one_lock_so_a_stale_one_cannot_overtake() {
    let (inner, receiver) = super::reminders_and_offline::inner();
    let held = inner.publish_order.lock().unwrap();

    let publisher = {
        let inner = inner.clone();
        std::thread::spawn(move || {
            inner.publish(&store_with(&[]), &Vault::new("brief.test.unused"));
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        receiver.try_recv().is_err(),
        "no snapshot may be sent while another publisher holds the order"
    );

    drop(held);
    publisher.join().unwrap();
    assert!(matches!(receiver.try_recv(), Ok(Update::Snapshot(_))));
}

// ---- the preferences file ----

#[test]
fn a_zero_length_preferences_file_is_set_aside_and_never_overwritten_silently() {
    let directory = temporary_directory();
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("calendar-preferences.json"), "").unwrap();
    let (updates, _receiver) = async_channel::unbounded();

    let inner = Inner::new(
        None,
        Some(directory.clone()),
        "brief.test.unused".into(),
        updates,
    );
    inner
        .calendar_preferences
        .lock()
        .unwrap()
        .set_default_calendar("a", "work")
        .unwrap();
    inner.save_calendar_preferences();

    let copies = std::fs::read_dir(&directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("calendar-preferences.json.corrupt-")
        })
        .count();
    assert_eq!(copies, 1, "the unreadable file is kept as a copy");
    let saved = brief_platform::calendar_preferences::load_from(&directory).unwrap();
    assert_eq!(saved.default_calendar_id("a"), Some("work"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_preferences_file_that_cannot_be_read_stops_saving_instead_of_writing_defaults() {
    let directory = temporary_directory();
    // A directory in the file's place cannot be read, like a file another program holds open.
    std::fs::create_dir_all(directory.join("calendar-preferences.json")).unwrap();
    let (updates, receiver) = async_channel::unbounded();

    let inner = Inner::new(
        None,
        Some(directory.clone()),
        "brief.test.unused".into(),
        updates,
    );
    inner.save_calendar_preferences();

    assert!(
        directory.join("calendar-preferences.json").is_dir(),
        "nothing was written over it"
    );
    let told = super::reminders_and_offline::drain(&receiver);
    assert!(
        told.iter().any(
            |update| matches!(update, Update::Error(message) if message.contains("not saved"))
        ),
        "the user is told that changes are not saved"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

// ---- reconnect and sign-in ----

/// A fake Google whose sign-in answer (account and granted scopes) the test chooses.
fn sign_in_fake(subject: &'static str, scope: &'static str) -> Fake {
    serve(move |path, _| match path {
        "/token" => (
            200,
            json!({"access_token": "access", "refresh_token": "refresh-new", "expires_in": 3600, "scope": scope}),
        ),
        "/userinfo" => (
            200,
            json!({"sub": subject, "email": format!("{subject}@example.com"), "name": "N"}),
        ),
        "/revoke" => (200, json!({})),
        _ => (404, json!({})),
    })
}

/// One whole reconnect of account `a`: consent URL, the browser on another thread, the exchange.
fn reconnect_a(google: &Google, store: &Store, vault: &Vault) -> Result<&'static str, String> {
    let sign_in = google
        .begin_reconnect("a", "a@example.com")
        .expect("the listener binds");
    let url = sign_in.authorization_url().to_owned();
    assert_eq!(
        param(url.split_once('?').unwrap().1, "login_hint").as_deref(),
        Some("a@example.com")
    );
    let browser = std::thread::spawn(move || browse(&url, "code=one"));
    let result = finish_reconnect(google, sign_in, store, vault, "a");
    browser.join().unwrap();

    result
}

#[test]
fn a_reconnect_refuses_a_different_google_account_and_changes_nothing() {
    let fake = sign_in_fake("other", READ_AND_WRITE);
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let store = store_with(&["a"]);

    let outcome = reconnect_a(&google(&fake), &store, &vault.0);

    assert!(outcome.unwrap_err().contains("different account"));
    assert_eq!(
        vault.0.load("a").unwrap().unwrap().refresh_token,
        "refresh-a",
        "the stored credential is not replaced"
    );
    assert!(vault.0.load("other").unwrap().is_none());
    assert_eq!(store.accounts().unwrap().len(), 1, "no second account");
}

#[test]
fn a_reconnect_of_the_same_account_replaces_its_credential() {
    let fake = sign_in_fake("a", READ_AND_WRITE);
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let store = store_with(&["a"]);

    let outcome = reconnect_a(&google(&fake), &store, &vault.0);

    assert!(outcome.unwrap().contains("already connected"));
    assert_eq!(
        vault.0.load("a").unwrap().unwrap().refresh_token,
        "refresh-new"
    );
}

#[test]
fn a_reconnect_that_would_drop_a_calendar_permission_is_refused() {
    // The account may edit events; the new answer only reads them.
    let fake = sign_in_fake(
        "a",
        "openid https://www.googleapis.com/auth/calendar.calendarlist https://www.googleapis.com/auth/calendar.events.readonly",
    );
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let store = store_with(&["a"]);

    let outcome = sign_in(&google(&fake), &store, &vault.0, "code=one");

    assert_eq!(
        outcome.unwrap_err().to_string(),
        brief_google::Error::AccessWouldShrink.to_string()
    );
    assert_eq!(
        vault.0.load("a").unwrap().unwrap().refresh_token,
        "refresh-a",
        "less access never replaces more"
    );
}

// ---- disconnect ----

#[test]
fn disconnect_removes_rows_credential_errors_and_preferences_and_the_snapshot_forgets_it() {
    let _turn = VAULT_TESTS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let directory = temporary_directory();
    let service = format!("brief.test.{}", uuid::Uuid::new_v4());
    let vault = Vault::new(&service);
    {
        let store = Store::open(&directory).unwrap();
        for account_id in ["a", "b"] {
            store
                .upsert_account(&Account {
                    account_id: account_id.into(),
                    email: format!("{account_id}@example.com"),
                    name: account_id.into(),
                    picture: String::new(),
                })
                .unwrap();
            vault
                .save(
                    account_id,
                    &Secret {
                        refresh_token: format!("refresh-{account_id}"),
                        scope: READ_AND_WRITE.into(),
                    },
                )
                .unwrap();
        }
    }
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(None, Some(directory.clone()), service, updates);
    inner
        .errors
        .lock()
        .unwrap()
        .insert("a".into(), "Google rejected the access token.".into());
    inner
        .mail_errors
        .lock()
        .unwrap()
        .insert("a".into(), MailFailure::NeedsReconnect);
    inner
        .calendar_preferences
        .lock()
        .unwrap()
        .set_default_calendar("a", "work")
        .unwrap();

    inner.disconnect("a");

    assert!(vault.load("a").unwrap().is_none());
    assert!(
        vault.load("b").unwrap().is_some(),
        "other accounts are untouched"
    );
    let remaining: Vec<_> = Store::open(&directory)
        .unwrap()
        .accounts()
        .unwrap()
        .into_iter()
        .map(|account| account.account_id)
        .collect();
    assert_eq!(remaining, ["b"]);
    assert!(inner.errors.lock().unwrap().is_empty());
    assert!(
        inner.mail_errors.lock().unwrap().is_empty(),
        "a disconnected account keeps no mail error"
    );
    assert_eq!(
        inner
            .calendar_preferences
            .lock()
            .unwrap()
            .default_calendar_id("a"),
        None
    );
    let saved = brief_platform::calendar_preferences::load_from(&directory).unwrap();
    assert_eq!(saved.default_calendar_id("a"), None);
    let snapshot =
        super::reminders_and_offline::last_snapshot(super::reminders_and_offline::drain(&receiver));
    assert_eq!(snapshot.accounts.len(), 1);
    assert_eq!(snapshot.accounts[0].account_id, "b");

    // Disconnecting twice is harmless.
    inner.disconnect("a");
    let _ = vault.delete("b");
    drop(inner);
    let _ = std::fs::remove_dir_all(directory);
}
