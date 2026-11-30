//! Gmail sync and sending against a stateful fake mailbox and an in-memory cache. Google is never
//! contacted.

use super::*;
use crate::{
    SendState,
    sync::tests::{fake::serve, now, refresh_token, store, syncer},
};
use base64::{Engine, engine::general_purpose::URL_SAFE};
use brief_mail::ComposeDraft;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const MS_PER_DAY: i64 = 86_400_000;

/// What the fake Gmail holds and how it misbehaves.
struct Mailbox {
    messages: BTreeMap<String, Value>,
    /// History records as `(history id, record)`.
    history: Vec<(u32, Value)>,
    current: u32,
    history_expired: bool,
    /// Everything fails with 503.
    outage: bool,
    /// Only the profile read fails.
    profile_outage: bool,
    /// Only single-message reads fail.
    reads_fail: bool,
    /// Sends: 0 apply, 1 fail with 503 after delivering, 2 reject with 403.
    send_mode: u8,
    sent_bodies: Vec<Value>,
    /// Gmail answers 403 `insufficientPermissions` unless the bearer token is exactly this.
    required_bearer: Option<String>,
    /// The next Gmail request answers 403 `insufficientPermissions`, then it works again.
    forbid_once: bool,
    /// Runs while a send is being answered, after the request arrived.
    on_send: Option<Box<dyn Fn() + Send>>,
}

type Remote = Arc<Mutex<Mailbox>>;

fn remote() -> Remote {
    Arc::new(Mutex::new(Mailbox {
        messages: BTreeMap::new(),
        history: Vec::new(),
        current: 100,
        history_expired: false,
        outage: false,
        profile_outage: false,
        reads_fail: false,
        send_mode: 0,
        sent_bodies: Vec::new(),
        required_bearer: None,
        forbid_once: false,
        on_send: None,
    }))
}

fn gmail_message(id: &str, labels: &[&str], subject: &str, received_ms: i64) -> Value {
    json!({
        "id": id, "threadId": format!("thread{id}"), "historyId": "50", "labelIds": labels,
        "snippet": format!("snippet {subject}"), "internalDate": received_ms.to_string(),
        "payload": {"mimeType": "text/plain", "headers": [
            {"name": "From", "value": "Ann <ann@example.com>"},
            {"name": "To", "value": "me@example.com"},
            {"name": "Subject", "value": subject},
            {"name": "Message-ID", "value": format!("<{id}@mail.example.com>")},
            {"name": "References", "value": "<root@mail.example.com>"},
        ]}
    })
}

fn received(days_before_now: i64) -> i64 {
    now().timestamp_millis() - days_before_now * MS_PER_DAY
}

impl Mailbox {
    /// A change from outside: stores the message and records it in history.
    fn deliver(&mut self, message: Value) {
        let id = message["id"].as_str().unwrap().to_owned();
        self.current += 1;
        self.history.push((
            self.current,
            json!({"id": self.current.to_string(), "messagesAdded": [{"message": {"id": id}}]}),
        ));
        self.messages.insert(id, message);
    }

    fn relabel(&mut self, id: &str, labels: &[&str]) {
        self.messages.get_mut(id).unwrap()["labelIds"] = json!(labels);
        self.current += 1;
        self.history.push((
            self.current,
            json!({"id": self.current.to_string(), "labelsRemoved": [{"message": {"id": id}}]}),
        ));
    }

    fn remove(&mut self, id: &str) {
        self.messages.remove(id);
        self.current += 1;
        self.history.push((
            self.current,
            json!({"id": self.current.to_string(), "messagesDeleted": [{"message": {"id": id}}]}),
        ));
    }

    fn has_label(message: &Value, label: &str) -> bool {
        message["labelIds"]
            .as_array()
            .is_some_and(|labels| labels.iter().any(|candidate| candidate == label))
    }
}

fn gmail_fake(remote: &Remote) -> crate::sync::tests::fake::Fake {
    let remote = remote.clone();

    serve(move |request| {
        let mut mailbox = remote.lock().unwrap();
        let path = request.path.as_str();
        if path == "/token" {
            let token = request.param("refresh_token").unwrap();
            return (
                200,
                json!({"access_token": format!("access-{token}"), "expires_in": 3600}),
            );
        }
        if mailbox.outage && path.starts_with("/gmail/") {
            return (503, json!({}));
        }
        let wrong_token = mailbox
            .required_bearer
            .as_ref()
            .is_some_and(|required| *required != request.authorization);
        if path.starts_with("/gmail/") && (wrong_token || mailbox.forbid_once) {
            mailbox.forbid_once = false;

            return (
                403,
                json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
            );
        }
        if mailbox.reads_fail
            && request.method == "GET"
            && path.starts_with("/gmail/v1/users/me/messages/")
        {
            return (503, json!({}));
        }
        match (request.method.as_str(), path) {
            ("GET", "/gmail/v1/users/me/profile") if mailbox.profile_outage => (503, json!({})),
            ("GET", "/gmail/v1/users/me/profile") => {
                (200, json!({"historyId": mailbox.current.to_string()}))
            }
            ("GET", "/gmail/v1/users/me/labels") => (
                200,
                json!({"labels": [
                    {"id": "INBOX", "name": "INBOX", "type": "system"},
                    {"id": "Label1", "name": "Receipts", "type": "user"}
                ]}),
            ),
            ("GET", "/gmail/v1/users/me/messages") => {
                let query = request.param("q").unwrap_or_default().to_owned();
                let label = request.param("labelIds").map(str::to_owned);
                let found: Vec<Value> = mailbox
                    .messages
                    .values()
                    .filter(|message| match &label {
                        Some(label) => Mailbox::has_label(message, label),
                        None if query.contains("inbox") => {
                            !["INBOX", "SENT", "DRAFT", "SPAM", "TRASH"]
                                .iter()
                                .any(|label| Mailbox::has_label(message, label))
                        }
                        None => true,
                    })
                    .map(|message| json!({"id": message["id"], "threadId": message["threadId"]}))
                    .collect();

                (200, json!({"messages": found}))
            }
            ("GET", "/gmail/v1/users/me/history") => {
                if mailbox.history_expired {
                    return (404, json!({"error": {"code": 404}}));
                }
                let start: u32 = request.param("startHistoryId").unwrap().parse().unwrap();
                let records: Vec<Value> = mailbox
                    .history
                    .iter()
                    .filter(|(id, _)| *id > start)
                    .map(|(_, record)| record.clone())
                    .collect();

                (
                    200,
                    json!({"history": records, "historyId": mailbox.current.to_string()}),
                )
            }
            ("POST", "/gmail/v1/users/me/messages/send") => {
                let body: Value = serde_json::from_str(&request.body).unwrap();
                mailbox.sent_bodies.push(body);
                if let Some(hook) = &mailbox.on_send {
                    hook();
                }
                match mailbox.send_mode {
                    2 => (
                        403,
                        json!({"error": {"errors": [{"reason": "insufficientPermissions"}]}}),
                    ),
                    1 => (503, json!({})),
                    _ => (200, json!({"id": "sentmsg1", "threadId": "threadsent"})),
                }
            }
            ("POST", "/gmail/v1/users/me/drafts") => (200, json!({"id": "draft1"})),
            ("GET", path) if path.starts_with("/gmail/v1/users/me/messages/") => {
                let id = path.rsplit('/').next().unwrap();
                match mailbox.messages.get(id) {
                    Some(message) => {
                        let mut message = message.clone();
                        if request.param("format") == Some("full") {
                            message["payload"] = json!({
                                "mimeType": "text/html",
                                "headers": message["payload"]["headers"].clone(),
                                "body": {"data": URL_SAFE.encode("<p>Hello <b>world</b></p><img src=\"https://tracker.example/p.gif\"><script>bad()</script>")}
                            });
                        }
                        (200, message)
                    }
                    None => (404, json!({"error": {"code": 404}})),
                }
            }
            _ => (500, json!({})),
        }
    })
}

fn gmail_requests(fake: &crate::sync::tests::fake::Fake) -> Vec<String> {
    fake.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.starts_with("/gmail/"))
        .map(|(path, query)| format!("{path}?{query}"))
        .collect()
}

fn run_sync(
    syncer: &mut Syncer,
    store: &mut Store,
    account_id: &str,
    at: DateTime<Utc>,
) -> Result<MailReport, Error> {
    syncer.sync_mail(store, at, account_id, &refresh_token)
}

fn titles(store: &Store) -> Vec<String> {
    store
        .mail_messages()
        .unwrap()
        .into_iter()
        .map(|message| format!("{:?}:{}", message.folder, message.subject))
        .collect()
}

fn seeded_remote() -> Remote {
    let remote = remote();
    {
        let mut mailbox = remote.lock().unwrap();
        for (id, labels, subject, days) in [
            ("m1", vec!["INBOX", "UNREAD", "Label1"], "Inbox one", 1),
            ("m2", vec!["INBOX"], "Inbox two", 2),
            ("m3", vec!["SENT"], "Sent one", 3),
            ("m4", vec![], "Archived one", 4),
            ("m5", vec!["TRASH"], "Trashed one", 5),
        ] {
            let message = gmail_message(id, &labels, subject, received(days));
            mailbox.messages.insert(id.into(), message);
        }
    }

    remote
}

#[test]
fn the_first_sync_reads_the_profile_first_stores_every_folder_and_announces_nothing() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    let report = run_sync(&mut syncer, &mut store, "a", now()).unwrap();

    assert!(report.full_sync);
    assert!(
        report.new_inbox.is_empty(),
        "connecting must not announce old mail"
    );
    let mut stored = titles(&store);
    stored.sort();
    assert_eq!(
        stored,
        [
            "Archive:Archived one",
            "Inbox:Inbox one",
            "Inbox:Inbox two",
            "Sent:Sent one",
            "Trash:Trashed one"
        ]
    );
    let first = store.mail_message("a", "m1").unwrap().unwrap();
    assert_eq!(first.summary.labels, ["Receipts"]);
    assert!(first.summary.unread);
    assert_eq!(
        store.mail_cursor("a").unwrap().history_id.as_deref(),
        Some("100")
    );
    let requests = gmail_requests(&fake);
    let profile = requests
        .iter()
        .position(|request| request.starts_with("/gmail/v1/users/me/profile"))
        .unwrap();
    let first_list = requests
        .iter()
        .position(|request| request.starts_with("/gmail/v1/users/me/messages?"))
        .unwrap();
    assert!(
        profile < first_list,
        "the baseline is read before anything is listed"
    );
    assert!(
        requests
            .iter()
            .any(|request| request.contains("newer_than%3A90d"))
    );
    assert!(
        !requests
            .iter()
            .any(|request| request.contains("format=full")),
        "bodies are fetched on demand, not during sync"
    );
}

#[test]
fn history_applies_new_relabelled_and_deleted_mail_and_announces_only_new_unread_inbox_mail() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();

    let later = now() + Duration::minutes(5);
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.deliver(gmail_message(
            "m6",
            &["INBOX", "UNREAD"],
            "Fresh unread",
            later.timestamp_millis(),
        ));
        // A new message that is already read, and one that goes to Sent: no announcement.
        mailbox.deliver(gmail_message(
            "m7",
            &["INBOX"],
            "Fresh read",
            later.timestamp_millis(),
        ));
        mailbox.deliver(gmail_message(
            "m8",
            &["SENT"],
            "Fresh sent",
            later.timestamp_millis(),
        ));
        mailbox.relabel("m1", &["INBOX", "Label1"]);
        mailbox.remove("m2");
    }
    let report = run_sync(&mut syncer, &mut store, "a", later).unwrap();

    assert!(!report.full_sync);
    assert_eq!(
        report
            .new_inbox
            .iter()
            .map(|message| message.subject.as_str())
            .collect::<Vec<_>>(),
        ["Fresh unread"]
    );
    assert!(
        !store
            .mail_message("a", "m1")
            .unwrap()
            .unwrap()
            .summary
            .unread
    );
    assert!(store.mail_message("a", "m2").unwrap().is_none());
    assert!(store.mail_message("a", "m8").unwrap().is_some());
    assert_eq!(
        store.mail_cursor("a").unwrap().history_id.as_deref(),
        Some("105")
    );
    let history_calls: Vec<String> = gmail_requests(&fake)
        .into_iter()
        .filter(|request| request.starts_with("/gmail/v1/users/me/history"))
        .collect();
    assert_eq!(history_calls.len(), 1);
    assert!(history_calls[0].contains("startHistoryId=100"));

    // Nothing new: the cursor stays valid and nothing is announced.
    let quiet = run_sync(&mut syncer, &mut store, "a", later + Duration::minutes(1)).unwrap();
    assert!(quiet.new_inbox.is_empty() && !quiet.full_sync);
}

#[test]
fn an_expired_history_id_runs_a_full_sync_and_replaces_what_is_gone() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();

    let later = now() + Duration::days(8);
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.history_expired = true;
        mailbox.messages.remove("m2");
        mailbox.messages.insert(
            "m9".into(),
            gmail_message(
                "m9",
                &["INBOX", "UNREAD"],
                "While away",
                later.timestamp_millis() - 1000,
            ),
        );
    }
    let report = run_sync(&mut syncer, &mut store, "a", later).unwrap();

    assert!(report.full_sync);
    assert!(store.mail_message("a", "m2").unwrap().is_none());
    assert!(store.mail_message("a", "m9").unwrap().is_some());
    assert_eq!(
        report
            .new_inbox
            .iter()
            .map(|message| message.subject.as_str())
            .collect::<Vec<_>>(),
        ["While away"],
        "mail that arrived while the cursor was expired is still announced"
    );
}

#[test]
fn a_failed_fetch_keeps_the_cache_and_the_cursor_instead_of_looking_like_an_empty_mailbox() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();
    let before = titles(&store);

    // An outage during an incremental sync.
    remote.lock().unwrap().outage = true;
    let failed = run_sync(&mut syncer, &mut store, "a", now() + Duration::minutes(1));
    assert!(matches!(
        failed,
        Err(Error::Google(brief_google::Error::ServerUnavailable))
    ));
    assert_eq!(titles(&store), before);
    assert_eq!(
        store.mail_cursor("a").unwrap().history_id.as_deref(),
        Some("100")
    );

    // An expired cursor followed by a failing full sync: the cursor is cleared (the next run is
    // a full sync) but not one cached message is removed.
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.outage = false;
        mailbox.history_expired = true;
        mailbox.profile_outage = true;
    }
    let failed = run_sync(&mut syncer, &mut store, "a", now() + Duration::minutes(2));
    assert!(failed.is_err());
    assert_eq!(
        titles(&store),
        before,
        "a failed resync leaves every cached message"
    );
    assert_eq!(store.mail_cursor("a").unwrap().history_id, None);
}

#[test]
fn a_failed_message_read_during_history_does_not_advance_the_cursor() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();
    let later = now() + Duration::minutes(2);

    // History names m6, which Gmail no longer has (404): that is a deletion, and the cursor moves.
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.current += 1;
        let current = mailbox.current;
        mailbox.history.push((
            current,
            json!({"id": current.to_string(), "messagesAdded": [{"message": {"id": "m6"}}]}),
        ));
    }
    let report = run_sync(&mut syncer, &mut store, "a", later).unwrap();
    assert!(report.new_inbox.is_empty());
    assert_eq!(
        store.mail_cursor("a").unwrap().history_id.as_deref(),
        Some("101")
    );

    // A real read failure leaves the cursor where it was, so the change is read again next time.
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.deliver(gmail_message(
            "m7",
            &["INBOX", "UNREAD"],
            "Seven",
            later.timestamp_millis(),
        ));
        mailbox.reads_fail = true;
    }
    let failed = run_sync(&mut syncer, &mut store, "a", later + Duration::minutes(1));
    assert!(failed.is_err());
    assert_eq!(
        store.mail_cursor("a").unwrap().history_id.as_deref(),
        Some("101")
    );
    assert!(store.mail_message("a", "m7").unwrap().is_none());

    remote.lock().unwrap().reads_fail = false;
    let report = run_sync(&mut syncer, &mut store, "a", later + Duration::minutes(2)).unwrap();
    assert_eq!(report.new_inbox.len(), 1);
    assert!(store.mail_message("a", "m7").unwrap().is_some());
}

#[test]
fn too_many_changes_fall_back_to_a_full_sync() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();
    let later = now() + Duration::minutes(5);
    {
        let mut mailbox = remote.lock().unwrap();
        for index in 0..(HISTORY_REFETCH_LIMIT + 5) {
            mailbox.deliver(gmail_message(
                &format!("bulk{index}"),
                &["INBOX"],
                "Bulk",
                later.timestamp_millis(),
            ));
        }
    }

    let report = run_sync(&mut syncer, &mut store, "a", later).unwrap();

    assert!(report.full_sync);
    assert!(store.mail_message("a", "bulk0").unwrap().is_some());
}

#[test]
fn accounts_are_isolated_grants_gate_the_sync_and_removal_clears_only_one_account() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a", "b", "calendar-only"]));

    let outcomes = syncer
        .sync_mail_all(
            &mut store,
            now(),
            |account_id| account_id != "calendar-only",
            refresh_token,
        )
        .unwrap();

    assert_eq!(
        outcomes.len(),
        2,
        "an account without the Gmail grant is skipped"
    );
    assert!(outcomes.iter().all(|outcome| outcome.result.is_ok()));
    // The same provider ids under two accounts are two separate rows.
    assert!(store.mail_message("a", "m1").unwrap().is_some());
    assert!(store.mail_message("b", "m1").unwrap().is_some());
    assert!(store.mail_message("calendar-only", "m1").unwrap().is_none());
    assert_eq!(store.mail_messages().unwrap().len(), 10);
    assert!(!gmail_requests(&fake).is_empty());

    store.remove_account("a").unwrap();
    let remaining = store.mail_messages().unwrap();
    assert_eq!(remaining.len(), 5);
    assert!(remaining.iter().all(|message| message.account_id == "b"));
    assert!(store.mail_cursor("a").unwrap().history_id.is_none());
    assert!(store.mail_cursor("b").unwrap().history_id.is_some());
}

#[test]
fn messages_older_than_the_window_are_pruned_and_the_cursor_survives() {
    let remote = remote();
    {
        let mut mailbox = remote.lock().unwrap();
        mailbox.messages.insert(
            "old".into(),
            gmail_message("old", &["INBOX"], "Old", received(100)),
        );
        mailbox.messages.insert(
            "new".into(),
            gmail_message("new", &["INBOX"], "New", received(1)),
        );
    }
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    syncer
        .sync_mail_all(&mut store, now(), |_| true, refresh_token)
        .unwrap();

    assert_eq!(titles(&store), ["Inbox:New"]);
    assert!(store.mail_cursor("a").unwrap().history_id.is_some());
}

#[test]
fn a_body_is_fetched_once_cached_and_never_holds_raw_html_or_remote_images() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();

    let body = syncer
        .mail_body(&mut store, "a", "m1", &refresh_token)
        .unwrap()
        .unwrap();

    assert_eq!(body.message_key, "gmail:a:m1");
    assert_eq!(body.to, "me@example.com");
    assert!(body.has_blocked_images());
    let stored = serde_json::to_string(&body.blocks).unwrap();
    assert!(!stored.contains("script") && !stored.contains("<p>") && !stored.contains("tracker"));
    let fetches = |fake: &crate::sync::tests::fake::Fake| {
        gmail_requests(fake)
            .iter()
            .filter(|request| request.contains("format=full"))
            .count()
    };
    assert_eq!(fetches(&fake), 1);

    // The second read comes from the cache, also while Gmail is down.
    remote.lock().unwrap().outage = true;
    assert_eq!(
        syncer
            .mail_body(&mut store, "a", "m1", &refresh_token)
            .unwrap(),
        Some(body)
    );
    assert_eq!(fetches(&fake), 1);
    // A message Gmail no longer has has no body.
    remote.lock().unwrap().outage = false;
    remote.lock().unwrap().messages.remove("m2");
    assert_eq!(
        syncer
            .mail_body(&mut store, "a", "m2", &refresh_token)
            .unwrap(),
        None
    );
}

fn draft(to: &str) -> ComposeDraft {
    ComposeDraft {
        from_account_id: "a".into(),
        to: vec![to.into()],
        subject: "Re: Inbox one".into(),
        body: "Thanks!".into(),
        ..ComposeDraft::default()
    }
}

fn request(operation_id: &str, draft: ComposeDraft, reply_to: Option<&str>) -> SendRequest {
    SendRequest {
        account_id: "a".into(),
        operation_id: operation_id.into(),
        draft,
        reply_to: reply_to.map(str::to_owned),
    }
}

fn raw_of(body: &Value) -> String {
    String::from_utf8(URL_SAFE.decode(body["raw"].as_str().unwrap()).unwrap()).unwrap()
}

#[test]
fn a_reply_keeps_its_thread_and_a_repeated_operation_id_never_sends_twice() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();
    let reply = request("op-reply", draft("ann@example.com"), Some("gmail:a:m1"));

    let receipt = syncer
        .send_mail(&mut store, &reply, now(), &refresh_token)
        .unwrap();

    assert_eq!(receipt.message_key, "gmail:a:sentmsg1");
    assert_eq!(receipt.thread_id, "threadsent");
    {
        let mailbox = remote.lock().unwrap();
        assert_eq!(mailbox.sent_bodies.len(), 1);
        assert_eq!(mailbox.sent_bodies[0]["threadId"], "threadm1");
        let raw = raw_of(&mailbox.sent_bodies[0]);
        assert!(raw.contains("In-Reply-To: <m1@mail.example.com>\r\n"));
        assert!(raw.contains("References: <root@mail.example.com> <m1@mail.example.com>\r\n"));
        assert!(raw.contains("X-Brief-Operation: op-reply\r\n"));
        assert!(raw.contains("To: ann@example.com\r\n"));
        assert!(raw.contains("From: a <a@example.com>\r\n"));
    }
    assert_eq!(
        store.send_record("op-reply").unwrap().unwrap().state,
        SendState::Applied
    );

    // A retry of the same operation answers from the journal.
    let again = syncer
        .send_mail(&mut store, &reply, now(), &refresh_token)
        .unwrap();
    assert_eq!(again, receipt);
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);
}

#[test]
fn an_unknown_send_is_never_resent_and_is_settled_by_finding_it_in_sent() {
    let remote = seeded_remote();
    remote.lock().unwrap().send_mode = 1;
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    let message = request("op-lost", draft("ann@example.com"), None);

    let first = syncer.send_mail(&mut store, &message, now(), &refresh_token);
    assert!(matches!(first, Err(SendError::Unknown)));
    assert_eq!(
        store.send_record("op-lost").unwrap().unwrap().state,
        SendState::Uncertain
    );

    // Still not in Sent: the answer stays unknown and nothing is posted again.
    let second = syncer.send_mail(&mut store, &message, now(), &refresh_token);
    assert!(matches!(second, Err(SendError::Unknown)));
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);

    // The message turns out to have been delivered: it appears in Sent with our marker.
    {
        let mut delivered = gmail_message(
            "sentmsg9",
            &["SENT"],
            "Re: Inbox one",
            now().timestamp_millis(),
        );
        delivered["payload"]["headers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "X-Brief-Operation", "value": "op-lost"}));
        remote
            .lock()
            .unwrap()
            .messages
            .insert("sentmsg9".into(), delivered);
    }
    let settled = syncer
        .send_mail(&mut store, &message, now(), &refresh_token)
        .unwrap();

    assert_eq!(settled.message_key, "gmail:a:sentmsg9");
    assert_eq!(
        remote.lock().unwrap().sent_bodies.len(),
        1,
        "settling never resends"
    );
    assert_eq!(
        store.send_record("op-lost").unwrap().unwrap().state,
        SendState::Applied
    );
}

#[test]
fn a_sync_settles_an_open_send_found_in_sent() {
    let remote = seeded_remote();
    remote.lock().unwrap().send_mode = 1;
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    let message = request("op-sync", draft("ann@example.com"), None);
    let _ = syncer.send_mail(&mut store, &message, now(), &refresh_token);
    {
        let mut delivered = gmail_message(
            "sentmsg8",
            &["SENT"],
            "Re: Inbox one",
            now().timestamp_millis(),
        );
        delivered["payload"]["headers"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "X-Brief-Operation", "value": "op-sync"}));
        remote
            .lock()
            .unwrap()
            .messages
            .insert("sentmsg8".into(), delivered);
    }

    run_sync(&mut syncer, &mut store, "a", now() + Duration::minutes(1)).unwrap();

    let record = store.send_record("op-sync").unwrap().unwrap();
    assert_eq!(record.state, SendState::Applied);
    assert_eq!(record.message_id, "sentmsg8");
    assert!(store.open_sends("a").unwrap().is_empty());
}

#[test]
fn rejected_invalid_and_unanswerable_sends_fail_clearly_before_or_without_sending() {
    let remote = seeded_remote();
    remote.lock().unwrap().send_mode = 2;
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a", "b"]));
    run_sync(&mut syncer, &mut store, "a", now()).unwrap();

    // Google refuses (no Gmail grant): a certain failure, journaled as failed.
    let refused = request("op-refused", draft("ann@example.com"), None);
    let outcome = syncer.send_mail(&mut store, &refused, now(), &refresh_token);
    assert!(matches!(
        outcome,
        Err(SendError::Failed(Error::Google(
            brief_google::Error::InsufficientPermissions
        )))
    ));
    assert_eq!(
        store.send_record("op-refused").unwrap().unwrap().state,
        SendState::Failed
    );
    let again = syncer.send_mail(&mut store, &refused, now(), &refresh_token);
    assert!(matches!(again, Err(SendError::NotApplied)));
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);

    // Nothing is sent or journaled for messages that cannot be built.
    for (operation_id, message, expected) in [
        (
            "op-bad-address",
            request("op-bad-address", draft("not-an-address"), None),
            "invalid",
        ),
        (
            "op-empty",
            request("op-empty", ComposeDraft::default(), None),
            "empty",
        ),
        (
            "op-no-original",
            request(
                "op-no-original",
                draft("ann@example.com"),
                Some("gmail:a:missing"),
            ),
            "reply",
        ),
        (
            "op-other-account",
            request(
                "op-other-account",
                draft("ann@example.com"),
                Some("gmail:b:m1"),
            ),
            "reply",
        ),
    ] {
        let error = syncer
            .send_mail(&mut store, &message, now(), &refresh_token)
            .unwrap_err();
        let kind = match error {
            SendError::Invalid(_) => "invalid",
            SendError::Empty => "empty",
            SendError::ReplyTargetMissing => "reply",
            other => panic!("unexpected {other}"),
        };
        assert_eq!(kind, expected, "{operation_id}");
        assert!(store.send_record(operation_id).unwrap().is_none());
    }
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);

    // No credential: a certain failure before anything is sent. A fresh syncer has no token cached.
    let no_token = |_: &str| -> Option<String> { None };
    let mut fresh = crate::sync::tests::syncer(&fake);
    let missing = fresh.send_mail(
        &mut store,
        &request("op-no-token", draft("ann@example.com"), None),
        now(),
        &no_token,
    );
    assert!(matches!(missing, Err(SendError::Failed(Error::Vault))));
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);
}

#[test]
fn drafts_are_saved_without_being_sent() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));

    let draft_id = syncer
        .save_mail_draft(
            &mut store,
            &request("draft-op", draft("ann@example.com"), None),
            now(),
            &refresh_token,
        )
        .unwrap();

    assert_eq!(draft_id, "draft1");
    assert!(remote.lock().unwrap().sent_bodies.is_empty());
}

fn token_requests(fake: &crate::sync::tests::fake::Fake) -> usize {
    fake.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _)| path == "/token")
        .count()
}

#[test]
fn a_replaced_credential_is_used_at_once_not_after_the_cached_token_expires() {
    let remote = seeded_remote();
    remote.lock().unwrap().required_bearer = Some("Bearer access-refresh-new".into());
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    let stored = std::cell::RefCell::new("refresh-old".to_owned());
    let token = |_: &str| Some(stored.borrow().clone());

    // A Calendar-only credential: Gmail refuses its token, and that token is now cached.
    let first = syncer.sync_mail(&mut store, now(), "a", &token);
    assert!(matches!(
        first,
        Err(Error::Google(brief_google::Error::InsufficientPermissions))
    ));
    assert_eq!(token_requests(&fake), 1);

    // The vault now holds the credential from a Gmail grant (or a Calendar reconnect).
    *stored.borrow_mut() = "refresh-new".into();
    let second = syncer
        .sync_mail(&mut store, now() + Duration::minutes(1), "a", &token)
        .unwrap();

    assert!(second.full_sync, "the new credential's token was used");
    assert_eq!(token_requests(&fake), 2);
    // Unchanged credential: the token is reused, nothing is requested again.
    syncer
        .sync_mail(&mut store, now() + Duration::minutes(2), "a", &token)
        .unwrap();
    assert_eq!(token_requests(&fake), 2);
}

#[test]
fn a_permission_error_drops_the_cached_access_token() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    remote.lock().unwrap().forbid_once = true;

    let first = run_sync(&mut syncer, &mut store, "a", now());
    assert!(matches!(
        first,
        Err(Error::Google(brief_google::Error::InsufficientPermissions))
    ));
    assert_eq!(token_requests(&fake), 1);

    // Same stored credential, but the rejected token is not reused: a new one is requested.
    run_sync(&mut syncer, &mut store, "a", now() + Duration::minutes(1)).unwrap();
    assert_eq!(token_requests(&fake), 2);
}

#[test]
fn a_journal_failure_after_the_request_was_made_is_unknown_never_failed() {
    let directory = std::env::temp_dir().join(format!("brief-send-test-{}", uuid::Uuid::new_v4()));
    let remote = seeded_remote();
    let hook_directory = directory.clone();
    remote.lock().unwrap().on_send = Some(Box::new(move || {
        // Another connection breaks the journal while the send is in flight.
        Store::open(&hook_directory).unwrap().break_send_journal();
    }));
    let fake = gmail_fake(&remote);
    let mut syncer = syncer(&fake);
    let mut store = Store::open(&directory).unwrap();
    store
        .upsert_account(&brief_google::Account {
            account_id: "a".into(),
            email: "a@example.com".into(),
            name: "a".into(),
            picture: String::new(),
        })
        .unwrap();

    let outcome = syncer.send_mail(
        &mut store,
        &request("op-journal", draft("ann@example.com"), None),
        now(),
        &refresh_token,
    );

    assert!(
        matches!(outcome, Err(SendError::Unknown)),
        "the message was posted, so the answer must be unknown: {outcome:?}"
    );
    assert_eq!(remote.lock().unwrap().sent_bodies.len(), 1);
    drop(store);
    let _ = std::fs::remove_dir_all(directory);
}

fn open_send(store: &Store, operation_id: &str, issued: bool, created_at: DateTime<Utc>) {
    store
        .begin_send(&crate::SendRecord {
            operation_id: operation_id.into(),
            account_id: "a".into(),
            rfc_message_id: format!("<{operation_id}@brief.local>"),
            thread_id: String::new(),
            state: SendState::Pending,
            message_id: String::new(),
            created_at,
            issued: false,
        })
        .unwrap();
    if issued {
        store.mark_send_issued(operation_id).unwrap();
        store
            .finish_send(operation_id, SendState::Uncertain, "", "")
            .unwrap();
    }
}

#[test]
fn a_send_that_was_never_issued_is_settled_as_not_sent_without_asking_gmail() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    // The app stopped after journaling and before the request.
    open_send(&store, "op-crash", false, now());

    let outcome = syncer.send_mail(
        &mut store,
        &request("op-crash", draft("ann@example.com"), None),
        now(),
        &refresh_token,
    );

    assert!(matches!(outcome, Err(SendError::NotApplied)));
    assert_eq!(
        store.send_record("op-crash").unwrap().unwrap().state,
        SendState::Failed
    );
    assert!(remote.lock().unwrap().sent_bodies.is_empty());
    assert!(
        gmail_requests(&fake).is_empty(),
        "nothing needed to be looked up"
    );
}

#[test]
fn an_open_send_is_unconfirmed_after_three_days_and_never_resent() {
    let remote = seeded_remote();
    let fake = gmail_fake(&remote);
    let (mut syncer, mut store) = (syncer(&fake), store(&["a"]));
    open_send(&store, "op-old", true, now());

    // Still inside the window: it stays open.
    run_sync(&mut syncer, &mut store, "a", now() + Duration::days(1)).unwrap();
    assert_eq!(
        store.send_record("op-old").unwrap().unwrap().state,
        SendState::Uncertain
    );

    // Not in Sent after three days: unconfirmed, and no longer looked for.
    run_sync(&mut syncer, &mut store, "a", now() + Duration::days(4)).unwrap();
    assert_eq!(
        store.send_record("op-old").unwrap().unwrap().state,
        SendState::Unconfirmed
    );
    assert!(store.open_sends("a").unwrap().is_empty());

    // Repeating the same operation still never sends.
    let again = syncer.send_mail(
        &mut store,
        &request("op-old", draft("ann@example.com"), None),
        now() + Duration::days(4),
        &refresh_token,
    );
    assert!(matches!(again, Err(SendError::Unknown)));
    assert!(remote.lock().unwrap().sent_bodies.is_empty());
}
