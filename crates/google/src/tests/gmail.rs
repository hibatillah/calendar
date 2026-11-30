//! Gmail reads, history, send and the incremental Gmail grant against the fake endpoint.

use super::*;
use crate::{GMAIL_MODIFY_SCOPE, MessageFilter, gmail_granted};
use base64::{Engine, engine::general_purpose::URL_SAFE};

fn message(id: &str, labels: &[&str]) -> Value {
    json!({
        "id": id, "threadId": format!("thread-{id}"), "historyId": "50", "labelIds": labels,
        "snippet": "hello", "internalDate": "1790000000000",
        "payload": {"mimeType": "text/plain", "headers": [
            {"name": "From", "value": "Ann <ann@example.com>"},
            {"name": "Subject", "value": "Hi"}
        ]}
    })
}

#[test]
fn calendar_sign_in_never_asks_for_gmail_and_the_grant_is_a_separate_incremental_step() {
    let fake = serve(|_| (404, json!({})));
    let google = google(&fake);

    let calendar_only = google.begin_sign_in().unwrap();
    let calendar_scope = query_value(
        calendar_only.authorization_url().split_once('?').unwrap().1,
        "scope",
    )
    .unwrap();
    assert!(!calendar_scope.contains("gmail"));
    assert_eq!(
        query_value(
            calendar_only.authorization_url().split_once('?').unwrap().1,
            "include_granted_scopes"
        )
        .unwrap(),
        "true",
        "reconnecting Calendar keeps an earlier Gmail grant"
    );
    assert!(!gmail_granted(&calendar_scope));

    let grant = google
        .begin_mail_grant("subject-1", "a@example.com")
        .unwrap();
    let query = grant.authorization_url().split_once('?').unwrap().1;
    assert_eq!(query_value(query, "scope").unwrap(), GMAIL_MODIFY_SCOPE);
    assert_eq!(
        query_value(query, "include_granted_scopes").unwrap(),
        "true"
    );
    assert_eq!(query_value(query, "login_hint").unwrap(), "a@example.com");
    assert_eq!(query_value(query, "code_challenge_method").unwrap(), "S256");
    assert!(gmail_granted(GMAIL_MODIFY_SCOPE));
    assert!(gmail_granted("openid https://mail.google.com/"));
    assert!(!gmail_granted(
        "https://www.googleapis.com/auth/gmail.readonly"
    ));
}

/// One Gmail consent in the browser. Returns the result and the bodies of the `/revoke` requests.
fn grant_flow(
    expected_account_id: &str,
    connected: &[String],
) -> (Result<crate::SignedIn, Error>, Vec<String>) {
    let both = format!("{} {GMAIL_MODIFY_SCOPE}", sign_in_scope());
    let fake = serve(move |request| match request.path() {
        "/token" => (
            200,
            json!({"access_token": "a", "refresh_token": "r2", "expires_in": 3600, "scope": both}),
        ),
        "/userinfo" => (200, json!({"sub": "subject-1", "email": "a@example.com"})),
        _ => (404, json!({})),
    });
    let google = google(&fake);
    let sign_in = google
        .begin_mail_grant(expected_account_id, "a@example.com")
        .unwrap();
    let url = sign_in.authorization_url().to_owned();
    let redirect = query_value(url.split_once('?').unwrap().1, "redirect_uri").unwrap();
    let state = query_value(url.split_once('?').unwrap().1, "state").unwrap();
    let browser = std::thread::spawn(move || {
        let address = redirect.trim_start_matches("http://").trim_end_matches('/');
        let mut stream = TcpStream::connect(address).unwrap();
        write!(
            stream,
            "GET /?state={state}&code=code-1 HTTP/1.1\r\nHost: localhost\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
    });
    let result = google.complete_sign_in(sign_in, connected);
    browser.join().unwrap();
    let revoked = fake
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|request| request.path() == "/revoke")
        .map(|request| request.body.clone())
        .collect();

    (result, revoked)
}

#[test]
fn the_mail_grant_keeps_calendar_scopes_and_refuses_a_different_account() {
    let (signed_in, revoked) = grant_flow("subject-1", &["subject-1".into()]);
    let signed_in = signed_in.ok().unwrap();
    assert!(revoked.is_empty());
    assert!(signed_in.already_connected);
    assert!(gmail_granted(&signed_in.credentials.scope));
    assert!(signed_in.credentials.permissions().write_events);

    // The browser signs in a connected account that is not the one being updated: refused, and its
    // grant is NOT revoked, because that would also kill the stored credential of that account.
    let (mismatch, revoked) = grant_flow("someone-else", &["subject-1".into()]);
    assert_eq!(mismatch.err(), Some(Error::AccountMismatch));
    assert!(revoked.is_empty());

    // The browser signs in an account that is not connected here: its new grant is revoked.
    let (mismatch, revoked) = grant_flow("someone-else", &["unrelated".into()]);
    assert_eq!(mismatch.err(), Some(Error::AccountMismatch));
    assert_eq!(revoked.len(), 1);
    assert!(revoked[0].contains("token=r2"));
}

#[test]
fn list_follows_pages_up_to_the_limit_and_a_failed_page_is_an_error() {
    let fake = serve(
        |request| match (request.path(), request.query("pageToken").as_deref()) {
            ("/gmail/v1/users/me/messages", None) => (
                200,
                json!({"messages": [{"id": "m1", "threadId": "t1"}, {"id": "m2", "threadId": "t2"}], "nextPageToken": "p2"}),
            ),
            ("/gmail/v1/users/me/messages", Some("p2")) => {
                (200, json!({"messages": [{"id": "m3", "threadId": "t3"}]}))
            }
            ("/gmail/v1/users/me/labels", _) => (
                200,
                json!({"labels": [{"id": "INBOX", "name": "INBOX", "type": "system"}, {"id": "Label_1", "name": "Receipts", "type": "user"}]}),
            ),
            _ => (503, json!({})),
        },
    );
    let google = google(&fake);
    let filter = MessageFilter {
        label_id: Some("INBOX".into()),
        query: Some("newer_than:90d".into()),
        include_spam_trash: false,
    };

    let all = google.gmail_list("token", &filter, 10).unwrap();
    assert_eq!(
        all.iter()
            .map(|found| found.message_id.as_str())
            .collect::<Vec<_>>(),
        ["m1", "m2", "m3"]
    );
    let capped = google.gmail_list("token", &filter, 2).unwrap();
    assert_eq!(capped.len(), 2);
    let request = fake.requests.lock().unwrap();
    assert_eq!(request[0].query("labelIds").unwrap(), "INBOX");
    assert_eq!(request[0].query("q").unwrap(), "newer_than:90d");
    assert_eq!(request[0].header("authorization"), Some("Bearer token"));
    drop(request);

    let labels = google.gmail_labels("token").unwrap();
    assert_eq!(
        labels
            .iter()
            .map(|label| (label.name.as_str(), label.system))
            .collect::<Vec<_>>(),
        [("INBOX", true), ("Receipts", false)]
    );

    let failing = serve(|_| (503, json!({})));
    assert_eq!(
        super::google(&failing).gmail_list("token", &filter, 10),
        Err(Error::ServerUnavailable)
    );
}

#[test]
fn messages_read_as_metadata_and_a_missing_one_is_none_not_an_error() {
    let fake = serve(|request| match request.path() {
        "/gmail/v1/users/me/messages/m1" => (200, message("m1", &["INBOX", "UNREAD"])),
        "/gmail/v1/users/me/messages/gone" => (404, json!({"error": {"code": 404}})),
        "/gmail/v1/users/me/messages/broken" => (200, json!({"id": "broken"})),
        _ => (500, json!({})),
    });
    let google = google(&fake);

    let found = google.gmail_message("token", "m1").unwrap().unwrap();
    assert_eq!(found.thread_id, "thread-m1");
    assert_eq!(found.from_address, "ann@example.com");
    assert_eq!(found.subject, "Hi");
    assert_eq!(google.gmail_message("token", "gone"), Ok(None));
    assert_eq!(
        google.gmail_message("token", "broken"),
        Err(Error::InvalidResponse)
    );
    assert_eq!(
        google.gmail_message("token", "other"),
        Err(Error::ServerUnavailable)
    );

    let request = &fake.requests.lock().unwrap()[0];
    assert_eq!(request.query("format").unwrap(), "metadata");
    assert!(request.target.matches("metadataHeaders=").count() >= 5);
}

#[test]
fn history_keeps_the_last_state_per_message_and_an_expired_id_is_gone() {
    let fake = serve(|request| {
        if request.path() != "/gmail/v1/users/me/history" {
            return (500, json!({}));
        }
        match (
            request.query("startHistoryId").as_deref(),
            request.query("pageToken").as_deref(),
        ) {
            (Some("100"), None) => (
                200,
                json!({"history": [
                    {"id": "101", "messagesAdded": [{"message": {"id": "new"}}]},
                    {"id": "102", "labelsAdded": [{"message": {"id": "read"}, "labelIds": ["STARRED"]}]}
                ], "nextPageToken": "next", "historyId": "110"}),
            ),
            (Some("100"), Some("next")) => (
                200,
                json!({"history": [
                    {"id": "103", "messagesDeleted": [{"message": {"id": "new"}}]},
                    {"id": "104", "messagesDeleted": [{"message": {"id": "old"}}]},
                    {"id": "105", "messagesAdded": [{"message": {"id": "old"}}]}
                ], "historyId": "120"}),
            ),
            (Some("5"), _) => (404, json!({"error": {"code": 404}})),
            (Some("120"), _) => (200, json!({"historyId": "120"})),
            _ => (500, json!({})),
        }
    });
    let google = google(&fake);

    let changes = google.gmail_history("token", "100").unwrap();
    assert_eq!(changes.history_id, "120");
    assert_eq!(
        changes.touched,
        ["old", "read"],
        "re-added after delete counts as touched"
    );
    assert_eq!(changes.deleted, ["new"]);
    assert_eq!(google.gmail_history("token", "5"), Err(Error::Gone));
    let empty = google.gmail_history("token", "120").unwrap();
    assert!(empty.touched.is_empty() && empty.deleted.is_empty());
    assert_eq!(
        google.gmail_history("token", "7"),
        Err(Error::ServerUnavailable),
        "a failed walk is never an empty one"
    );
}

#[test]
fn send_uploads_url_safe_raw_with_the_thread_and_names_uncertain_failures() {
    let fake = serve(|request| match request.path() {
        "/gmail/v1/users/me/messages/send" => {
            let body: Value = serde_json::from_str(&request.body).unwrap();
            if body["raw"].as_str() == Some(&URL_SAFE.encode(b"fail")) {
                return (503, json!({}));
            }
            (
                200,
                json!({"id": "sent-1", "threadId": body["threadId"].clone()}),
            )
        }
        "/gmail/v1/users/me/drafts" => (200, json!({"id": "draft-1", "message": {"id": "m"}})),
        "/gmail/v1/users/me/messages" => {
            assert_eq!(request.query("labelIds").as_deref(), Some("SENT"));
            if request.query("q").as_deref() == Some("after:1790000000") {
                (
                    200,
                    json!({"messages": [{"id": "sent9", "threadId": "t9"}]}),
                )
            } else {
                (200, json!({"resultSizeEstimate": 0}))
            }
        }
        "/gmail/v1/users/me/messages/sent9" => (
            200,
            json!({"id": "sent9", "threadId": "t9", "labelIds": ["SENT"], "internalDate": "1790000100000",
                "payload": {"headers": [{"name": "X-Brief-Operation", "value": "op-1"}]}}),
        ),
        _ => (500, json!({})),
    });
    let google = google(&fake);

    let sent = google
        .gmail_send("token", "Subject: \u{e9}\r\n\r\nbody", Some("thread-7"))
        .unwrap();
    assert_eq!(
        (sent.message_id.as_str(), sent.thread_id.as_str()),
        ("sent-1", "thread-7")
    );
    let request = fake.last();
    assert_eq!(request.method, "POST");
    assert_eq!(request.header("authorization"), Some("Bearer token"));
    let body: Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(
        URL_SAFE.decode(body["raw"].as_str().unwrap()).unwrap(),
        "Subject: \u{e9}\r\n\r\nbody".as_bytes()
    );
    assert_eq!(body["threadId"], "thread-7");

    assert_eq!(
        google.gmail_send("token", "fail", None),
        Err(Error::ServerUnavailable)
    );
    assert_eq!(
        google.gmail_create_draft("token", "draft body", None),
        Ok("draft-1".into())
    );
    let after = chrono::DateTime::from_timestamp(1_790_000_000, 0).unwrap();
    let recent = google.gmail_recent_sent("token", after).unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].operation_marker, "op-1");
    let none = google
        .gmail_recent_sent("token", after + chrono::Duration::days(1))
        .unwrap();
    assert!(none.is_empty());
}

#[test]
fn a_missing_gmail_grant_or_disabled_api_is_named_not_hidden() {
    let fake = serve(|request| match request.path() {
        "/gmail/v1/users/me/profile" => (
            403,
            json!({"error": {"code": 403, "errors": [{"reason": "insufficientPermissions"}]}}),
        ),
        "/gmail/v1/users/me/labels" => (
            403,
            json!({"error": {"code": 403, "details": [{"reason": "SERVICE_DISABLED"}]}}),
        ),
        _ => (401, json!({})),
    });
    let google = google(&fake);

    assert_eq!(
        google.gmail_profile("token"),
        Err(Error::InsufficientPermissions)
    );
    assert_eq!(google.gmail_labels("token"), Err(Error::ApiDisabled));
    assert_eq!(google.gmail_message("token", "x"), Err(Error::Unauthorized));
}

#[test]
fn a_text_part_stored_as_an_attachment_is_fetched_and_a_failed_fetch_is_an_error() {
    let fake = serve(|request| match request.path() {
        "/gmail/v1/users/me/messages/m1" | "/gmail/v1/users/me/messages/m2" => (
            200,
            json!({"id": "m1", "internalDate": "1000", "payload": {
                "mimeType": "text/html", "headers": [],
                "body": {"size": 120, "attachmentId": if request.path().ends_with("m1") { "att1" } else { "att2" }}
            }}),
        ),
        "/gmail/v1/users/me/messages/m1/attachments/att1" => (
            200,
            json!({"size": 10, "data": URL_SAFE.encode("<p>Big <b>body</b></p>")}),
        ),
        _ => (503, json!({})),
    });
    let google = google(&fake);

    let (_, body) = google.gmail_full_message("token", "m1").unwrap().unwrap();
    assert_eq!(
        body.blocks,
        vec![brief_mail::Block::Paragraph(vec![
            brief_mail::Span::Text("Big ".into()),
            brief_mail::Span::Bold("body".into())
        ])]
    );
    assert_eq!(
        google.gmail_full_message("token", "m2"),
        Err(Error::ServerUnavailable),
        "a body that cannot be fetched is an error, not an empty message"
    );
}
