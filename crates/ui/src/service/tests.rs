//! Snapshot flow against a local fake Google, an in-memory cache and a test-owned Credential
//! Manager service. Google and the user's real vault entries are never touched.

use super::*;
use brief_google::Account;
use brief_sync::CACHE_FUTURE;
use chrono::{Duration, TimeZone};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::atomic::AtomicUsize,
};

const LIST: &str = "/calendar/v3/users/me/calendarList";
const EVENTS: &str = "/calendar/v3/calendars/work/events";
const READ_AND_WRITE: &str = "https://www.googleapis.com/auth/calendar.calendarlist.readonly https://www.googleapis.com/auth/calendar.events";

fn now() -> DateTime<Utc> {
    chrono::Utc.with_ymd_and_hms(2026, 10, 1, 0, 0, 0).unwrap()
}

struct Fake {
    origin: String,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.address);
    }
}

/// Answers each request with the status and JSON the handler picks from `(path, query + body)`.
fn serve(handler: impl Fn(&str, &str) -> (u16, Value) + Send + 'static) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let halt = stop.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if halt.load(Ordering::Relaxed) {
                break;
            }
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let target = line.split_whitespace().nth(1).unwrap().to_owned();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let Some((name, value)) = header.trim_end().split_once(": ") else {
                    break;
                };
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();

            let (path, query) = target.split_once('?').unwrap_or((&target, ""));
            let (status, reply) = handler(
                path,
                &format!("{query}&{}", String::from_utf8(body).unwrap()),
            );
            let reply = reply.to_string();
            let _ = write!(
                reader.get_mut(),
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });

    Fake {
        origin: format!("http://{address}"),
        address,
        stop,
    }
}

/// Test-owned service name, so no real credential is read or overwritten. Entries are removed on drop.
struct TestVault(
    Vault,
    #[allow(dead_code)] std::sync::MutexGuard<'static, ()>,
);

/// Credential Manager returned nothing right after a write when tests ran in parallel, so vault tests take turns.
static VAULT_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl TestVault {
    fn new() -> Self {
        let turn = VAULT_TESTS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        Self(
            Vault::new(&format!("brief.test.{}", uuid::Uuid::new_v4())),
            turn,
        )
    }

    fn grant(&self, account_id: &str, scope: &str) {
        self.0
            .save(
                account_id,
                &Secret {
                    refresh_token: format!("refresh-{account_id}"),
                    scope: scope.into(),
                },
            )
            .unwrap();
    }
}

impl Drop for TestVault {
    fn drop(&mut self) {
        for account_id in ["a", "b", "subject-1"] {
            let _ = self.0.delete(account_id);
        }
    }
}

fn store_with(account_ids: &[&str]) -> Store {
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

fn google(fake: &Fake) -> Google {
    Google::for_fake_server(&fake.origin, chrono_tz::Asia::Jakarta)
}

fn param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name == key).then(|| percent_decode_str(value).decode_utf8_lossy().into_owned())
    })
}

#[test]
fn cached_events_come_first_then_each_account_keeps_its_own_copy_and_failures_keep_them() {
    let healthy = Arc::new(AtomicBool::new(true));
    let switch = healthy.clone();
    let fake = serve(move |path, query| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        LIST => (
            200,
            json!({"items": [{"id": "work", "summary": "Work", "accessRole": "owner", "backgroundColor": "#112233"}]}),
        ),
        EVENTS if switch.load(Ordering::Relaxed) => {
            let token = param(query, "syncToken");
            let items = if token.is_some() {
                json!([])
            } else {
                json!([{"id": "one", "etag": "\"1\"", "summary": "Planning",
                    "start": {"dateTime": "2026-10-15T09:00:00+07:00"},
                    "end": {"dateTime": "2026-10-15T10:00:00+07:00"}}])
            };
            (200, json!({"nextSyncToken": "next", "items": items}))
        }
        EVENTS => (503, json!({})),
        _ => (404, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    vault.grant("b", READ_AND_WRITE);
    let mut store = store_with(&["a", "b"]);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    let errors = Mutex::default();

    // Before any network call: accounts are listed, nothing is claimed about events.
    let cached = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        now(),
    )
    .unwrap();
    assert_eq!(cached.accounts.len(), 2);
    assert!(cached.events.is_empty() && cached.covered.is_none());
    assert_eq!(
        cached.zone, None,
        "no zone is claimed before a sync records one"
    );

    refresh(&mut syncer, &mut store, &vault.0, &errors, now()).unwrap();
    let synced = build_snapshot(
        &store,
        &vault.0,
        &errors.lock().unwrap(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        now(),
    )
    .unwrap();
    assert_eq!(
        synced.zone,
        Some(chrono_tz::Asia::Jakarta),
        "the snapshot carries the cache's zone"
    );
    // Google event ids are provider-scoped, not account-scoped: the view key adds the account.
    let ids: Vec<_> = synced
        .events
        .iter()
        .map(|event| event.event_id.as_str())
        .collect();
    assert!(ids[0].starts_with("a/work/") && ids[1].starts_with("b/work/"));
    assert!(ids[0].ends_with(":one") && ids[1].ends_with(":one"));
    assert_ne!(
        ids[0], ids[1],
        "one calendar shared by two accounts stays two"
    );
    assert_eq!(synced.events[0].calendar_id, "a/work");
    // Colours come from the account palette, not from Google.
    assert_eq!(
        synced.accounts[0].calendars[0].color,
        brief_model::account_color(synced.accounts[0].color_index)
    );
    assert!(
        synced
            .accounts
            .iter()
            .all(|account| account.error.is_none())
    );
    let (start, end) = synced.covered.unwrap();
    assert_eq!((start, end), (now() - CACHE_PAST, now() + CACHE_FUTURE));

    healthy.store(false, Ordering::Relaxed);
    refresh(
        &mut syncer,
        &mut store,
        &vault.0,
        &errors,
        now() + Duration::seconds(60),
    )
    .unwrap();
    let failed = build_snapshot(
        &store,
        &vault.0,
        &errors.lock().unwrap(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        now(),
    )
    .unwrap();
    assert_eq!(
        failed.events.len(),
        2,
        "a failed refresh keeps the saved events"
    );
    assert!(failed.accounts.iter().all(|account| {
        account
            .error
            .as_deref()
            .is_some_and(|error| error.contains("temporarily unavailable"))
    }));

    healthy.store(true, Ordering::Relaxed);
    refresh(
        &mut syncer,
        &mut store,
        &vault.0,
        &errors,
        now() + Duration::seconds(120),
    )
    .unwrap();
    assert!(errors.lock().unwrap().is_empty());
}

#[test]
fn permissions_are_reported_per_grant_and_a_missing_credential_is_unknown() {
    let vault = TestVault::new();
    vault.grant(
        "a",
        "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
    );
    let store = store_with(&["a", "b"]);

    let snapshot = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        now(),
    )
    .unwrap();
    let permissions = snapshot.accounts[0].permissions.unwrap();

    assert!(permissions.calendar_list && !permissions.read_events && !permissions.write_events);
    assert!(snapshot.accounts[1].permissions.is_none());
}

/// Plays the browser: one GET to the redirect the consent URL names.
fn browse(url: &str, outcome: &str) {
    let query = url.split_once('?').unwrap().1;
    let redirect = param(query, "redirect_uri").unwrap();
    let state = param(query, "state").unwrap();
    let mut stream =
        TcpStream::connect(redirect.trim_start_matches("http://").trim_end_matches('/')).unwrap();
    write!(
        stream,
        "GET /?state={state}&{outcome} HTTP/1.1\r\nHost: localhost\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
}

/// One whole sign-in: consent URL, the browser's redirect on another thread, then the exchange.
fn sign_in(
    google: &Google,
    store: &Store,
    vault: &Vault,
    outcome: &'static str,
) -> Result<&'static str, Error> {
    let sign_in = google.begin_sign_in().unwrap();
    let url = sign_in.authorization_url().to_owned();
    let browser = std::thread::spawn(move || browse(&url, outcome));
    let result = finish_sign_in(google, sign_in, store, vault);
    browser.join().unwrap();

    result
}

#[test]
fn sign_in_adds_an_account_once_refreshes_a_duplicate_and_keeps_accounts_when_denied() {
    let grants = Arc::new(AtomicUsize::new(0));
    let counter = grants.clone();
    let fake = serve(move |path, _| match path {
        "/token" => (
            200,
            json!({"access_token": "access", "refresh_token": format!("refresh-{}", counter.fetch_add(1, Ordering::Relaxed)),
                "expires_in": 3600, "scope": READ_AND_WRITE}),
        ),
        "/userinfo" => (
            200,
            json!({"sub": "subject-1", "email": "s@example.com", "name": "S"}),
        ),
        _ => (404, json!({})),
    });
    let google = google(&fake);
    let vault = TestVault::new();
    let store = store_with(&["a"]);
    // New account.
    let outcome = sign_in(&google, &store, &vault.0, "code=one");
    assert_eq!(outcome.unwrap(), "Account connected. Fetching calendars…");
    assert_eq!(store.accounts().unwrap().len(), 2);
    assert_eq!(
        vault.0.load("subject-1").unwrap().unwrap().refresh_token,
        "refresh-0"
    );

    // Same account again: credentials replaced, no second row.
    let outcome = sign_in(&google, &store, &vault.0, "code=two");
    assert!(outcome.unwrap().contains("already connected"));
    assert_eq!(store.accounts().unwrap().len(), 2);
    assert_eq!(
        vault.0.load("subject-1").unwrap().unwrap().refresh_token,
        "refresh-1"
    );

    // Denied consent: an error, and nothing changes.
    let outcome = sign_in(&google, &store, &vault.0, "error=access_denied");
    assert!(outcome.is_err());
    assert_eq!(store.accounts().unwrap().len(), 2);
    assert_eq!(
        vault.0.load("subject-1").unwrap().unwrap().refresh_token,
        "refresh-1"
    );
}

#[test]
fn an_unconfigured_build_publishes_cached_data_and_refuses_to_connect() {
    let directory = std::env::temp_dir().join(format!("calendar-test-{}", uuid::Uuid::new_v4()));
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(
        None,
        Some(directory.clone()),
        format!("brief.test.{}", uuid::Uuid::new_v4()),
        updates,
    );
    let (sender, messages) = mpsc::channel();
    // Without a client the loop keeps waiting for one; closing the channel ends it for the test.
    drop(sender);

    inner.run_sync(&messages);
    let handle = Handle {
        inner: inner.clone(),
        sync: mpsc::channel().0,
    };
    handle.connect();

    let Ok(Update::Snapshot(snapshot)) = receiver.try_recv() else {
        panic!("the cached snapshot is sent first");
    };
    assert!(!snapshot.configured && snapshot.accounts.is_empty());
    // The idle loop may publish again, but connecting without a client starts no sign-in.
    while let Ok(update) = receiver.try_recv() {
        assert!(
            !matches!(update, Update::SignIn(_)),
            "no sign-in update, no thread"
        );
    }
    assert!(!inner.connecting.load(Ordering::SeqCst));
    drop(inner);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_snapshot_clears_the_cache_error_and_updates_replace_state() {
    let mut model = Model::default();

    model.apply(Update::Error(
        "The local calendar cache is unavailable.".into(),
    ));
    model.apply(Update::Syncing(true));
    model.apply(Update::SignIn(SignInState::Waiting));
    assert!(model.error.is_some() && model.syncing && model.sign_in == SignInState::Waiting);

    model.apply(Update::Snapshot(Snapshot::default()));
    assert!(model.error.is_none());
}

#[test]
fn unfinished_writes_appear_in_the_snapshot_under_the_views_event_key() {
    use brief_sync::{Operation, OperationKind, OperationState};
    use snapshot::{split_calendar_key, split_event_key};

    let vault = TestVault::new();
    let mut store = store_with(&["a"]);
    let operation = |operation_id: &str| Operation {
        operation_id: operation_id.into(),
        account_id: "a".into(),
        calendar_id: "work".into(),
        event_id: format!("google:d29yaw:{operation_id}"),
        kind: OperationKind::Create,
        state: OperationState::Pending,
    };
    let done = store.begin_operation(&operation("done")).unwrap();
    store
        .finish_operation(&done, OperationState::Applied, None)
        .unwrap();
    store.begin_operation(&operation("open")).unwrap();

    let snapshot = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &HashMap::new(),
        &CalendarPreferences::default(),
        true,
        now(),
    )
    .unwrap();

    assert_eq!(snapshot.pending.len(), 1, "a finished write is not pending");
    let open = &snapshot.pending[0];
    assert_eq!(open.event_id, "a/work/google:d29yaw:open");
    assert_eq!(
        split_event_key(&open.event_id),
        Some(("a", "work", "google:d29yaw:open"))
    );
    assert_eq!(split_calendar_key("a/work"), Some(("a", "work")));
    assert_eq!(split_event_key("no-separator"), None);
}

// ---- Gmail ----

const GMAIL_SCOPE: &str = "https://www.googleapis.com/auth/gmail.modify";

fn gmail_message(id: &str, labels: &[&str], subject: &str, received_ms: i64) -> Value {
    json!({
        "id": id, "threadId": format!("thread{id}"), "historyId": "50", "labelIds": labels,
        "snippet": format!("about {subject}"), "internalDate": received_ms.to_string(),
        "payload": {"mimeType": "text/plain", "headers": [
            {"name": "From", "value": "Ann <ann@example.com>"},
            {"name": "Subject", "value": subject},
            {"name": "Message-ID", "value": format!("<{id}@x.com>")}
        ]}
    })
}

/// A fake mailbox for one sync: a first read, then one new message through history.
fn gmail_server(new_mail: Arc<AtomicBool>, requests: Arc<std::sync::Mutex<Vec<String>>>) -> Fake {
    let received = chrono::Utc::now().timestamp_millis();
    serve(move |path, query| {
        requests.lock().unwrap().push(path.to_owned());
        let arrived = new_mail.load(Ordering::Relaxed);
        match path {
            "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
            "/gmail/v1/users/me/labels" => (200, json!({"labels": []})),
            "/gmail/v1/users/me/profile" => (200, json!({"historyId": "10"})),
            "/gmail/v1/users/me/messages" => (
                200,
                json!({"messages": if param(query, "labelIds").as_deref() == Some("INBOX") {
                    vec![json!({"id": "m1", "threadId": "threadm1"})]
                } else { Vec::new() }}),
            ),
            "/gmail/v1/users/me/messages/m1" => (
                200,
                gmail_message("m1", &["INBOX", "UNREAD"], "First", received - 3_600_000),
            ),
            "/gmail/v1/users/me/messages/m2" => (
                200,
                gmail_message("m2", &["INBOX", "UNREAD"], "Second", received + 1000),
            ),
            "/gmail/v1/users/me/history" if arrived => (
                200,
                json!({"history": [{"id": "11", "messagesAdded": [{"message": {"id": "m2"}}]}], "historyId": "11"}),
            ),
            "/gmail/v1/users/me/history" => (200, json!({"historyId": "10"})),
            _ => (404, json!({})),
        }
    })
}

#[test]
fn mail_syncs_only_accounts_with_the_grant_announces_new_inbox_mail_and_shows_each_state() {
    let new_mail = Arc::new(AtomicBool::new(false));
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let fake = gmail_server(new_mail.clone(), requests.clone());
    let vault = TestVault::new();
    vault.grant("a", &format!("{READ_AND_WRITE} {GMAIL_SCOPE}"));
    vault.grant("b", READ_AND_WRITE);
    let mut store = store_with(&["a", "b"]);
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(None, None, "brief.test.unused".into(), updates);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));

    // The first sync fills the cache and announces nothing.
    inner.sync_mail(&mut syncer, &mut store, &vault.0, Utc::now());
    assert!(
        receiver.try_recv().is_err(),
        "connecting must not announce old mail"
    );
    let snapshot = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &inner.mail_errors.lock().unwrap(),
        &CalendarPreferences::default(),
        true,
        Utc::now(),
    )
    .unwrap();
    assert_eq!(
        snapshot.mail.status("a").unwrap().state,
        MailAccountState::Ready
    );
    assert!(snapshot.mail.status("a").unwrap().last_synced.is_some());
    assert_eq!(
        snapshot.mail.status("b").unwrap().state,
        MailAccountState::NotGranted,
        "a calendar-only account stays a working calendar account"
    );
    assert_eq!(snapshot.mail.messages.len(), 1);
    assert_eq!(snapshot.mail.messages[0].message_key, "gmail:a:m1");
    assert!(snapshot.accounts[0].gmail_modify && !snapshot.accounts[1].gmail_modify);
    assert!(
        store
            .mail_messages()
            .unwrap()
            .iter()
            .all(|message| message.account_id == "a"),
        "account b never reached Gmail"
    );

    // New mail arrives: one announcement with the sender, subject and the count.
    new_mail.store(true, Ordering::Relaxed);
    inner.sync_mail(&mut syncer, &mut store, &vault.0, Utc::now());
    let Ok(Update::Mail(MailEvent::NewInbox(arrived))) = receiver.try_recv() else {
        panic!("new Inbox mail is announced");
    };
    assert_eq!(arrived.account_id, "a");
    assert_eq!(arrived.account_email, "a@example.com");
    assert_eq!(arrived.count, 1);
    assert_eq!(arrived.messages[0].from, "Ann");
    assert_eq!(arrived.messages[0].subject, "Second");
    assert!(receiver.try_recv().is_err());
}

#[test]
fn a_rejected_or_revoked_gmail_grant_is_a_reconnect_state_not_an_empty_inbox() {
    let fake = serve(|path, _| match path {
        "/token" => (200, json!({"access_token": "access", "expires_in": 3600})),
        "/gmail/v1/users/me/labels" => (
            403,
            json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
        ),
        _ => (404, json!({})),
    });
    let vault = TestVault::new();
    vault.grant("a", &format!("{READ_AND_WRITE} {GMAIL_SCOPE}"));
    let mut store = store_with(&["a"]);
    let (updates, _receiver) = async_channel::unbounded();
    let inner = Inner::new(None, None, "brief.test.unused".into(), updates);
    let mut syncer = Syncer::with_zone_source(google(&fake), || Some(chrono_tz::Asia::Jakarta));
    store
        .store_mail_full_sync(
            "a",
            &[brief_sync::CachedMail {
                summary: brief_mail::MessageSummary {
                    message_key: "gmail:a:kept".into(),
                    account_id: "a".into(),
                    thread_id: "t".into(),
                    from_name: "Ann".into(),
                    from_address: "ann@example.com".into(),
                    subject: "Cached".into(),
                    snippet: String::new(),
                    received_at: Utc::now(),
                    unread: true,
                    starred: false,
                    has_attachments: false,
                    labels: Vec::new(),
                    folder: brief_mail::Folder::Inbox,
                },
                to: String::new(),
                cc: String::new(),
                rfc_message_id: String::new(),
                references: String::new(),
            }],
            "5",
            Utc::now(),
        )
        .unwrap();

    inner.sync_mail(&mut syncer, &mut store, &vault.0, Utc::now());

    let snapshot = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &inner.mail_errors.lock().unwrap(),
        &CalendarPreferences::default(),
        true,
        Utc::now(),
    )
    .unwrap();
    assert_eq!(
        snapshot.mail.status("a").unwrap().state,
        MailAccountState::NeedsReconnect
    );
    assert_eq!(
        snapshot.mail.messages.len(),
        1,
        "the cached mail stays visible"
    );

    // Transient trouble is a message, not a reconnect.
    inner
        .mail_errors
        .lock()
        .unwrap()
        .insert("a".into(), MailFailure::Message("offline".into()));
    let snapshot = build_snapshot(
        &store,
        &vault.0,
        &HashMap::new(),
        &inner.mail_errors.lock().unwrap(),
        &CalendarPreferences::default(),
        true,
        Utc::now(),
    )
    .unwrap();
    assert_eq!(
        snapshot.mail.status("a").unwrap().state,
        MailAccountState::Failed("offline".into())
    );
}

/// One Gmail consent: the browser answers on another thread while the exchange runs.
fn mail_grant(
    google: &Google,
    store: &Store,
    vault: &Vault,
    account_id: &str,
    outcome: &'static str,
) -> Result<&'static str, String> {
    let sign_in = google
        .begin_mail_grant(account_id, "a@example.com")
        .unwrap();
    let url = sign_in.authorization_url().to_owned();
    let browser = std::thread::spawn(move || browse(&url, outcome));
    let result = finish_mail_grant(google, sign_in, store, vault, account_id);
    browser.join().unwrap();

    result
}

#[test]
fn the_mail_grant_widens_one_account_and_a_partial_or_foreign_consent_changes_nothing() {
    let answer_scope = Arc::new(std::sync::Mutex::new(String::new()));
    let scope = answer_scope.clone();
    let subject = Arc::new(std::sync::Mutex::new("a".to_owned()));
    let who = subject.clone();
    let fake = serve(move |path, _| match path {
        "/token" => (
            200,
            json!({"access_token": "access", "refresh_token": "widened", "expires_in": 3600,
                "scope": scope.lock().unwrap().clone()}),
        ),
        "/userinfo" => (
            200,
            json!({"sub": who.lock().unwrap().clone(), "email": "a@example.com"}),
        ),
        _ => (404, json!({})),
    });
    let google = google(&fake);
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);
    let store = store_with(&["a", "b"]);
    let stored = || vault.0.load("a").unwrap().unwrap();

    // Google returns Calendar and Gmail: the credential is replaced and keeps both.
    *answer_scope.lock().unwrap() = format!("{READ_AND_WRITE} {GMAIL_SCOPE}");
    let notice = mail_grant(&google, &store, &vault.0, "a", "code=one").unwrap();
    assert!(notice.contains("Gmail access added"));
    assert_eq!(stored().refresh_token, "widened");
    assert!(gmail_granted(&stored().scope));
    assert!(Permissions::from_scope(&stored().scope).write_events);

    // Only Gmail comes back: the account would lose Calendar, so nothing is stored.
    vault.grant("a", READ_AND_WRITE);
    *answer_scope.lock().unwrap() = GMAIL_SCOPE.into();
    let refused = mail_grant(&google, &store, &vault.0, "a", "code=two").unwrap_err();
    assert!(refused.contains("Nothing was changed"));
    assert_eq!(stored().refresh_token, "refresh-a");
    assert!(!gmail_granted(&stored().scope));

    // Google answers without the Gmail scope.
    *answer_scope.lock().unwrap() = READ_AND_WRITE.into();
    assert!(
        mail_grant(&google, &store, &vault.0, "a", "code=three")
            .unwrap_err()
            .contains("did not grant Gmail")
    );

    // The browser signs in a different account: refused, nothing stored.
    *answer_scope.lock().unwrap() = format!("{READ_AND_WRITE} {GMAIL_SCOPE}");
    *subject.lock().unwrap() = "b".into();
    assert!(mail_grant(&google, &store, &vault.0, "a", "code=four").is_err());
    assert_eq!(stored().refresh_token, "refresh-a");
    assert!(vault.0.load("b").unwrap().is_none());

    // Denied consent: an error, the account is untouched.
    assert!(mail_grant(&google, &store, &vault.0, "a", "error=access_denied").is_err());
    assert_eq!(stored().refresh_token, "refresh-a");

    // The stored credential cannot be read, so there is nothing to compare: refused, kept as is.
    *answer_scope.lock().unwrap() = format!("{READ_AND_WRITE} {GMAIL_SCOPE}");
    *subject.lock().unwrap() = "a".into();
    vault.0.save_text("a", "not a credential").unwrap();
    let refused = mail_grant(&google, &store, &vault.0, "a", "code=five").unwrap_err();
    assert!(refused.contains("Nothing was changed"), "{refused}");
    assert_eq!(
        vault.0.load_text("a").unwrap().as_deref(),
        Some("not a credential")
    );

    // A connected account with no stored credential must be reconnected first.
    vault.0.delete("a").unwrap();
    let refused = mail_grant(&google, &store, &vault.0, "a", "code=six").unwrap_err();
    assert!(refused.contains("no stored credential"), "{refused}");
    assert!(vault.0.load("a").unwrap().is_none());
}

#[test]
fn a_gmail_grant_for_an_account_disconnected_during_consent_is_revoked_and_not_stored() {
    let directory = std::env::temp_dir().join(format!("brief-grant-test-{}", uuid::Uuid::new_v4()));
    let store = Store::open(&directory).unwrap();
    store
        .upsert_account(&Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "a".into(),
            picture: String::new(),
        })
        .unwrap();
    let revoked = Arc::new(AtomicUsize::new(0));
    let (counter, other_connection) = (revoked.clone(), directory.clone());
    let fake = serve(move |path, _| match path {
        "/token" => {
            // The user disconnects the account while the browser consent is still open.
            Store::open(&other_connection)
                .unwrap()
                .remove_account("a")
                .unwrap();
            (
                200,
                json!({"access_token": "access", "refresh_token": "widened", "expires_in": 3600,
                    "scope": format!("{READ_AND_WRITE} {GMAIL_SCOPE}")}),
            )
        }
        "/userinfo" => (200, json!({"sub": "a", "email": "a@example.com"})),
        "/revoke" => {
            counter.fetch_add(1, Ordering::Relaxed);
            (200, json!({}))
        }
        _ => (404, json!({})),
    });
    let google = google(&fake);
    let vault = TestVault::new();
    vault.grant("a", READ_AND_WRITE);

    let outcome = mail_grant(&google, &store, &vault.0, "a", "code=one");

    assert!(outcome.unwrap_err().contains("disconnected"));
    assert_eq!(
        revoked.load(Ordering::Relaxed),
        1,
        "the new grant is revoked"
    );
    assert_eq!(
        vault.0.load("a").unwrap().unwrap().refresh_token,
        "refresh-a",
        "nothing was stored"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn reconnecting_calendar_never_downgrades_a_stored_gmail_grant() {
    let answer_scope = Arc::new(std::sync::Mutex::new(String::new()));
    let scope = answer_scope.clone();
    let fake = serve(move |path, _| match path {
        "/token" => (
            200,
            json!({"access_token": "access", "refresh_token": "reconnected", "expires_in": 3600,
                "scope": scope.lock().unwrap().clone()}),
        ),
        "/userinfo" => (
            200,
            json!({"sub": "subject-1", "email": "s@example.com", "name": "S"}),
        ),
        _ => (404, json!({})),
    });
    let google = google(&fake);
    let vault = TestVault::new();
    vault.grant("subject-1", &format!("{READ_AND_WRITE} {GMAIL_SCOPE}"));
    let store = store_with(&["subject-1"]);
    let stored = || vault.0.load("subject-1").unwrap().unwrap();

    // Google answers with Calendar only: the stored credential, Gmail included, is kept.
    *answer_scope.lock().unwrap() = READ_AND_WRITE.into();
    let outcome = sign_in(&google, &store, &vault.0, "code=one");
    assert!(matches!(
        outcome,
        Err(Error::Google(brief_google::Error::AccessWouldShrink))
    ));
    assert_eq!(stored().refresh_token, "refresh-subject-1");
    assert!(gmail_granted(&stored().scope));

    // Google answers with both: the credential is replaced.
    *answer_scope.lock().unwrap() = format!("{READ_AND_WRITE} {GMAIL_SCOPE}");
    sign_in(&google, &store, &vault.0, "code=two").unwrap();
    assert_eq!(stored().refresh_token, "reconnected");

    // A stored credential that cannot be read is not overwritten blindly.
    vault.0.save_text("subject-1", "not a credential").unwrap();
    let outcome = sign_in(&google, &store, &vault.0, "code=three");
    assert!(matches!(outcome, Err(Error::Vault)));
    assert_eq!(
        vault.0.load_text("subject-1").unwrap().as_deref(),
        Some("not a credential")
    );
}

#[test]
fn mail_commands_without_an_oauth_client_answer_at_once_and_bad_keys_are_refused() {
    let handle = Handle::disconnected();
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(None, None, "brief.test.unused".into(), updates);
    let handle = Handle {
        inner,
        sync: handle.sync,
    };
    let request = |operation_id: &str| SendRequest {
        account_id: "a".into(),
        operation_id: operation_id.into(),
        draft: brief_mail::ComposeDraft::default(),
        reply_to: None,
    };

    handle.send_mail(request("op-1"));
    handle.save_mail_draft(request("op-2"));
    handle.load_message_body("gmail:a:m1");
    handle.load_message_body("not-a-key");

    let mut events = Vec::new();
    while let Ok(Update::Mail(event)) = receiver.try_recv() {
        events.push(event);
    }
    assert_eq!(events.len(), 4);
    assert!(matches!(&events[0], MailEvent::Sent(sent)
        if sent.operation_id == "op-1" && matches!(sent.outcome, Err(brief_sync::SendError::Failed(Error::Vault)))));
    assert!(
        matches!(&events[1], MailEvent::DraftSaved { operation_id, result: Err(_) } if operation_id == "op-2")
    );
    assert!(
        matches!(&events[2], MailEvent::Body { message_key, result: Err(_) } if message_key == "gmail:a:m1")
    );
    assert!(
        matches!(&events[3], MailEvent::Body { message_key, result: Err(_) } if message_key == "not-a-key")
    );
    assert!(handle.inner.mail_jobs.lock().unwrap().is_empty());

    let mut model = Model::default();
    for event in events {
        model.apply(Update::Mail(event));
    }
    assert_eq!(std::mem::take(&mut model.mail_events).len(), 4);
}

fn consent_handle(
    config: Option<Config>,
    directory: Option<PathBuf>,
) -> (Handle, Receiver<Update>, mpsc::Receiver<Message>) {
    let (updates, receiver) = async_channel::unbounded();
    let (sync, messages) = mpsc::channel();
    let inner = Inner::new(
        config,
        directory,
        format!("brief.test.{}", uuid::Uuid::new_v4()),
        updates,
    );

    (Handle { inner, sync }, receiver, messages)
}

fn google_client() -> Option<Config> {
    Config::new("test.apps.googleusercontent.com", "test-secret")
}

fn is_finished(update: &Update) -> bool {
    matches!(
        update,
        Update::Consent(ConsentUpdate {
            progress: ConsentProgress::Finished(_),
            ..
        })
    )
}

/// Every update up to and including the first terminal consent update; fails after ten seconds.
fn updates_until_finished(receiver: &Receiver<Update>) -> Vec<Update> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut updates = Vec::new();
    loop {
        match receiver.try_recv() {
            Ok(update) => {
                let finished = is_finished(&update);
                updates.push(update);
                if finished {
                    return updates;
                }
            }
            Err(_) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the attempt never ended"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}

fn consent_updates(updates: &[Update]) -> Vec<ConsentUpdate> {
    updates
        .iter()
        .filter_map(|update| match update {
            Update::Consent(consent) => Some(consent.clone()),
            _ => None,
        })
        .collect()
}

fn sign_in_messages(updates: &[Update]) -> Vec<SignInState> {
    updates
        .iter()
        .filter_map(|update| match update {
            Update::SignIn(state) => Some(state.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn an_attempt_that_fails_before_the_browser_opens_still_ends_with_one_tagged_update() {
    // A client but no data directory: the flow fails at the store, before any network call.
    let (handle, receiver, _messages) = consent_handle(google_client(), None);

    let attempt = handle.connect_mail_attempt("a".into());
    let updates = updates_until_finished(&receiver);

    let consent = consent_updates(&updates);
    assert_eq!(
        consent.len(),
        1,
        "no Waiting was sent, only the terminal update"
    );
    assert_eq!(consent[0].attempt, attempt);
    let ConsentProgress::Finished(ConsentOutcome::Failed(reason)) = &consent[0].progress else {
        panic!("an early failure is a failed attempt");
    };
    assert!(reason.contains("No data directory"));
    assert_eq!(
        sign_in_messages(&updates),
        [SignInState::Message(reason.clone())],
        "the legacy sign-in message is still sent"
    );
    assert!(
        !handle.inner.connecting.load(Ordering::SeqCst),
        "a retry is not refused as busy"
    );
    assert!(
        receiver.try_recv().is_err(),
        "nothing follows the terminal update"
    );
}

#[test]
fn an_account_that_is_gone_ends_the_attempt_before_the_browser_opens() {
    let directory = std::env::temp_dir().join(format!("calendar-test-{}", uuid::Uuid::new_v4()));
    let (handle, receiver, _messages) = consent_handle(google_client(), Some(directory.clone()));

    let attempt = handle.connect_mail_attempt("gone".into());
    let updates = updates_until_finished(&receiver);

    assert_eq!(
        consent_updates(&updates),
        [ConsentUpdate {
            attempt,
            progress: ConsentProgress::Finished(ConsentOutcome::Failed(
                "That account is not connected.".into()
            )),
        }]
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_request_while_another_sign_in_runs_is_refused_at_once_with_its_own_id() {
    let (handle, receiver, _messages) = consent_handle(google_client(), None);
    handle.inner.connecting.store(true, Ordering::SeqCst);

    let first = handle.connect_mail_attempt("a".into());
    let second = handle.connect_mail_attempt("a".into());

    assert_ne!(first, second, "every attempt has its own id");
    let mut updates = Vec::new();
    while let Ok(update) = receiver.try_recv() {
        updates.push(update);
    }
    assert_eq!(
        consent_updates(&updates),
        [first, second].map(|attempt| ConsentUpdate {
            attempt,
            progress: ConsentProgress::Finished(ConsentOutcome::Busy),
        }),
        "answered on the calling thread, one terminal update each"
    );
    assert!(
        sign_in_messages(&updates).is_empty(),
        "the running sign-in's state is not overwritten"
    );
    assert!(
        handle.inner.connecting.load(Ordering::SeqCst),
        "the running sign-in keeps its hold"
    );
}

#[test]
fn an_untracked_caller_gets_no_consent_updates_and_a_busy_one_gets_nothing() {
    let (handle, receiver, _messages) = consent_handle(google_client(), None);

    handle.connect_mail("a".into());
    let mut updates = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while sign_in_messages(&updates).is_empty() {
        match receiver.try_recv() {
            Ok(update) => updates.push(update),
            Err(_) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the sign-in never ended"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
    assert!(consent_updates(&updates).is_empty());

    handle.inner.connecting.store(true, Ordering::SeqCst);
    handle.connect_mail("a".into());
    assert!(
        receiver.try_recv().is_err(),
        "unchanged: a refused untracked call is silent"
    );
}

#[test]
fn a_missing_oauth_client_ends_a_tracked_attempt_without_starting_a_thread() {
    let (handle, receiver, _messages) = consent_handle(None, None);

    let attempt = handle.connect_mail_attempt("a".into());

    let Ok(Update::Consent(update)) = receiver.try_recv() else {
        panic!("the refusal is answered on the calling thread");
    };
    assert_eq!(update.attempt, attempt);
    assert!(matches!(
        update.progress,
        ConsentProgress::Finished(ConsentOutcome::Failed(_))
    ));
    assert!(receiver.try_recv().is_err());
    assert!(!handle.inner.connecting.load(Ordering::SeqCst));
}

#[test]
fn a_started_attempt_reports_waiting_then_one_result_with_the_same_id() {
    let (handle, receiver, messages) = consent_handle(google_client(), None);

    let attempt =
        ConsentAttemptId(handle.inner.consent_attempts.fetch_add(1, Ordering::SeqCst) + 1);
    handle.run_consent(Some(attempt), |inner, _config, attempt| {
        inner.announce_waiting(attempt);

        Ok("Gmail access added. Fetching mail…")
    });
    let updates = updates_until_finished(&receiver);

    assert_eq!(
        consent_updates(&updates),
        [
            ConsentUpdate {
                attempt,
                progress: ConsentProgress::Waiting,
            },
            ConsentUpdate {
                attempt,
                progress: ConsentProgress::Finished(ConsentOutcome::Granted(
                    "Gmail access added. Fetching mail…".into()
                )),
            },
        ]
    );
    assert_eq!(
        sign_in_messages(&updates),
        [
            SignInState::Waiting,
            SignInState::Message("Gmail access added. Fetching mail…".into())
        ]
    );
    assert!(matches!(messages.try_recv(), Ok(Message::SyncNow)));
    assert!(!handle.inner.connecting.load(Ordering::SeqCst));
}

#[test]
fn the_model_keeps_consent_updates_in_arrival_order() {
    let mut model = Model::default();
    let attempt = ConsentAttemptId(7);
    for progress in [
        ConsentProgress::Waiting,
        ConsentProgress::Finished(ConsentOutcome::Busy),
    ] {
        model.apply(Update::Consent(ConsentUpdate { attempt, progress }));
    }

    let taken = std::mem::take(&mut model.consent_updates);

    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0].progress, ConsentProgress::Waiting);
    assert!(model.consent_updates.is_empty());
    assert_eq!(
        model.sign_in,
        SignInState::Idle,
        "the legacy state is separate"
    );
}

mod cache_and_accounts;
mod calendar_settings;
mod event_fields;
mod reminders_and_offline;
mod upcoming;
