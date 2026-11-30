//! Gmail JSON to the mail crate's models: summaries from headers and labels, reader blocks from the
//! MIME tree. Raw HTML never leaves this module; it is reduced to blocks first.

use super::{GmailBody, GmailMessage, LabelNames};
use crate::Error;
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use brief_mail::{
    Attachment, Block, Folder, MessageSummary, blocks_from_html, blocks_from_plain,
    mime::{decode_charset, decode_header, parse_address},
};
use brief_model::mail_message_key;
use chrono::{DateTime, Utc};
use serde::Deserialize;

/// How deep a MIME tree is read; real messages nest a handful of levels.
const MAX_DEPTH: usize = 12;
/// A text part larger than this is not downloaded; the reader shows what the message inlines.
const MAX_FETCHED_TEXT_BYTES: u64 = 2 * 1024 * 1024;
/// At most this many separately stored text parts are downloaded per message.
const MAX_FETCHED_PARTS: usize = 4;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RawMessage {
    pub(super) id: String,
    #[serde(default)]
    thread_id: String,
    #[serde(default)]
    history_id: String,
    #[serde(default)]
    label_ids: Vec<String>,
    #[serde(default)]
    snippet: String,
    /// Milliseconds since the epoch, as a string.
    #[serde(default)]
    internal_date: String,
    payload: Option<RawPart>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawPart {
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    headers: Vec<RawHeader>,
    #[serde(default)]
    body: RawBody,
    #[serde(default)]
    parts: Vec<RawPart>,
}

#[derive(Deserialize)]
struct RawHeader {
    name: String,
    value: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawBody {
    #[serde(default)]
    size: u64,
    data: Option<String>,
    /// Set instead of `data` when the part is too large to be inlined.
    attachment_id: Option<String>,
}

impl RawPart {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case(name))
            .map(|header| header.value.as_str())
    }

    /// The `charset` parameter of this part's `Content-Type`.
    fn charset(&self) -> &str {
        self.header("Content-Type")
            .and_then(|value| {
                value.split(';').skip(1).find_map(|parameter| {
                    let (name, value) = parameter.split_once('=')?;
                    name.trim()
                        .eq_ignore_ascii_case("charset")
                        .then(|| value.trim().trim_matches('"'))
                })
            })
            .unwrap_or("utf-8")
    }

    fn decoded(&self) -> Option<String> {
        let data = self.body.data.as_deref()?;
        let bytes = URL_SAFE_NO_PAD
            .decode(data.trim_end_matches('='))
            .or_else(|_| URL_SAFE.decode(data))
            .ok()?;

        Some(decode_charset(&bytes, self.charset()))
    }
}

impl RawPart {
    fn is_text(&self) -> bool {
        self.filename.is_empty()
            && (self.mime_type.eq_ignore_ascii_case("text/plain")
                || self.mime_type.eq_ignore_ascii_case("text/html"))
    }

    fn missing_text(&self, depth: usize, found: &mut Vec<String>) {
        if depth >= MAX_DEPTH || found.len() >= MAX_FETCHED_PARTS {
            return;
        }
        if self.is_text()
            && self.body.data.is_none()
            && self.body.size <= MAX_FETCHED_TEXT_BYTES
            && let Some(id) = &self.body.attachment_id
        {
            found.push(id.clone());
        }
        for child in &self.parts {
            child.missing_text(depth + 1, found);
        }
    }

    fn fill_text(&mut self, depth: usize, attachment_id: &str, data: &str) {
        if depth >= MAX_DEPTH {
            return;
        }
        if self.is_text()
            && self.body.data.is_none()
            && self.body.attachment_id.as_deref() == Some(attachment_id)
        {
            self.body.data = Some(data.to_owned());
        }
        for child in &mut self.parts {
            child.fill_text(depth + 1, attachment_id, data);
        }
    }
}

impl RawMessage {
    /// Attachment ids of text/plain and text/html parts that Gmail stored apart from the message
    /// because of their size; without them the reader would show an empty body.
    pub(super) fn missing_text_parts(&self) -> Vec<String> {
        let mut found = Vec::new();
        if let Some(payload) = &self.payload {
            payload.missing_text(0, &mut found);
        }

        found
    }

    pub(super) fn set_text_part(&mut self, attachment_id: &str, data: &str) {
        if let Some(payload) = &mut self.payload {
            payload.fill_text(0, attachment_id, data);
        }
    }

    pub(super) fn into_message(self) -> Result<GmailMessage, Error> {
        let payload = self.payload.as_ref();
        let header = |name: &str| {
            payload
                .and_then(|part| part.header(name))
                .map(decode_header)
                .unwrap_or_default()
        };
        let (from_name, from_address) = parse_address(
            payload
                .and_then(|part| part.header("From"))
                .unwrap_or_default(),
        );
        let milliseconds: i64 = self
            .internal_date
            .parse()
            .map_err(|_| Error::InvalidResponse)?;
        let received_at =
            DateTime::<Utc>::from_timestamp_millis(milliseconds).ok_or(Error::InvalidResponse)?;
        // The metadata read has no part list, so only the top-level type can hint at attachments.
        let has_attachments = payload.is_some_and(|part| {
            part.mime_type.eq_ignore_ascii_case("multipart/mixed") || has_attachment_part(part, 0)
        });

        Ok(GmailMessage {
            to: header("To"),
            cc: header("Cc"),
            subject: header("Subject"),
            rfc_message_id: payload
                .and_then(|part| part.header("Message-ID"))
                .unwrap_or_default()
                .trim()
                .to_owned(),
            references: payload
                .and_then(|part| part.header("References"))
                .unwrap_or_default()
                .replace(['\r', '\n'], " "),
            operation_marker: header("X-Brief-Operation").trim().to_owned(),
            message_id: self.id,
            thread_id: self.thread_id,
            history_id: self.history_id,
            label_ids: self.label_ids,
            snippet: decode_snippet(&self.snippet),
            received_at,
            from_name,
            from_address,
            has_attachments,
        })
    }

    pub(super) fn body(&self) -> GmailBody {
        let Some(payload) = self.payload.as_ref() else {
            return GmailBody::default();
        };
        let (mut html, mut plain) = (Vec::new(), Vec::new());
        let mut attachments = Vec::new();
        collect(payload, 0, &mut html, &mut plain, &mut attachments);

        let blocks = if !html.is_empty() {
            blocks_from_html(&html.join("\n"))
        } else {
            blocks_from_plain(&plain.join("\n\n"))
        };

        GmailBody {
            blocks,
            attachments,
        }
    }
}

/// Gmail's snippet carries HTML entities (`&#39;`, `&amp;`).
fn decode_snippet(snippet: &str) -> String {
    match blocks_from_html(snippet).into_iter().next() {
        Some(Block::Paragraph(spans)) => spans
            .into_iter()
            .map(|span| match span {
                brief_mail::Span::Text(text)
                | brief_mail::Span::Bold(text)
                | brief_mail::Span::Italic(text) => text,
                brief_mail::Span::Link { text, .. } => text,
            })
            .collect(),
        _ => String::new(),
    }
}

fn has_attachment_part(part: &RawPart, depth: usize) -> bool {
    depth < MAX_DEPTH
        && (!part.filename.is_empty()
            || part
                .parts
                .iter()
                .any(|child| has_attachment_part(child, depth + 1)))
}

fn collect(
    part: &RawPart,
    depth: usize,
    html: &mut Vec<String>,
    plain: &mut Vec<String>,
    attachments: &mut Vec<Attachment>,
) {
    if depth >= MAX_DEPTH {
        return;
    }
    if !part.filename.is_empty() {
        attachments.push(Attachment {
            name: decode_header(&part.filename),
            kind: attachment_kind(&part.filename, &part.mime_type),
            size_bytes: part.body.size,
            downloaded: false,
        });
        return;
    }
    let mime = part.mime_type.to_ascii_lowercase();
    if mime == "text/html" {
        html.extend(part.decoded());
    } else if mime == "text/plain" {
        plain.extend(part.decoded());
    }
    for child in &part.parts {
        collect(child, depth + 1, html, plain, attachments);
    }
}

/// A short label for the attachment chip, from the extension first and the media type second.
fn attachment_kind(filename: &str, mime_type: &str) -> String {
    let extension = filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_uppercase())
        .filter(|extension| (1..=4).contains(&extension.len()));
    if let Some(extension) = extension {
        return extension;
    }

    mime_type
        .split_once('/')
        .map_or("FILE", |(_, subtype)| subtype)
        .to_ascii_uppercase()
}

impl GmailMessage {
    /// The list row. `label_names` turns user label ids into the names shown as chips.
    pub fn to_summary(&self, account_id: &str, label_names: &LabelNames) -> MessageSummary {
        let has = |label: &str| self.label_ids.iter().any(|id| id == label);
        let mut labels: Vec<String> = self
            .label_ids
            .iter()
            .filter_map(|id| label_names.user_label(id))
            .collect();
        labels.sort();

        MessageSummary {
            message_key: mail_message_key(account_id, &self.message_id),
            account_id: account_id.to_owned(),
            thread_id: self.thread_id.clone(),
            from_name: self.from_name.clone(),
            from_address: self.from_address.clone(),
            subject: self.subject.clone(),
            snippet: self.snippet.clone(),
            received_at: self.received_at,
            unread: has("UNREAD"),
            starred: has("STARRED"),
            has_attachments: self.has_attachments,
            labels,
            folder: self.folder(),
        }
    }

    /// Drafts, Trash and Spam win over Inbox; a sent message that is also in the Inbox (to
    /// yourself) counts as Inbox; mail with none of these labels is archived.
    pub fn folder(&self) -> Folder {
        let has = |label: &str| self.label_ids.iter().any(|id| id == label);

        if has("DRAFT") {
            Folder::Drafts
        } else if has("TRASH") {
            Folder::Trash
        } else if has("SPAM") {
            Folder::Spam
        } else if has("INBOX") {
            Folder::Inbox
        } else if has("SENT") {
            Folder::Sent
        } else {
            Folder::Archive
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(value: serde_json::Value) -> RawMessage {
        serde_json::from_value(value).unwrap()
    }

    fn encode(text: &str) -> String {
        URL_SAFE_NO_PAD.encode(text.as_bytes())
    }

    #[test]
    fn headers_decode_and_labels_choose_the_folder() {
        let names = LabelNames::new([("Label_1".to_owned(), "Receipts".to_owned())]);
        let raw = message(json!({
            "id": "m1", "threadId": "t1", "historyId": "77",
            "labelIds": ["INBOX", "UNREAD", "STARRED", "Label_1", "CATEGORY_UPDATES"],
            "snippet": "It&#39;s here &amp; now",
            "internalDate": "1790000000000",
            "payload": {"mimeType": "multipart/mixed", "headers": [
                {"name": "From", "value": "=?UTF-8?Q?Andr=C3=A9?= <andre@example.com>"},
                {"name": "To", "value": "me@example.com"},
                {"name": "Subject", "value": "=?UTF-8?B?UmFwYXQ=?= besok"},
                {"name": "Message-ID", "value": "<abc@mail.example.com>"},
                {"name": "References", "value": "<a@x>\r\n <b@x>"}
            ]}
        }));
        let message = raw.into_message().unwrap();
        let summary = message.to_summary("acct", &names);

        assert_eq!(summary.message_key, "gmail:acct:m1");
        assert_eq!(summary.from_name, "André");
        assert_eq!(summary.from_address, "andre@example.com");
        assert_eq!(summary.subject, "Rapat besok");
        assert_eq!(summary.snippet, "It's here & now");
        assert_eq!(summary.labels, vec!["Receipts".to_owned()]);
        assert!(summary.unread && summary.starred && summary.has_attachments);
        assert_eq!(summary.folder, Folder::Inbox);
        assert_eq!(
            message.references.split_whitespace().collect::<Vec<_>>(),
            ["<a@x>", "<b@x>"]
        );
        assert_eq!(summary.received_at.timestamp(), 1_790_000_000);
    }

    #[test]
    fn folder_priority_is_draft_trash_spam_inbox_sent_then_archive() {
        let folder = |labels: &[&str]| {
            message(json!({"id": "m", "internalDate": "1000", "labelIds": labels}))
                .into_message()
                .unwrap()
                .folder()
        };

        assert_eq!(folder(&["DRAFT", "INBOX"]), Folder::Drafts);
        assert_eq!(folder(&["TRASH", "INBOX"]), Folder::Trash);
        assert_eq!(folder(&["SPAM"]), Folder::Spam);
        assert_eq!(folder(&["SENT", "INBOX"]), Folder::Inbox);
        assert_eq!(folder(&["SENT"]), Folder::Sent);
        assert_eq!(folder(&["IMPORTANT"]), Folder::Archive);
        assert_eq!(folder(&[]), Folder::Archive);
    }

    #[test]
    fn html_is_preferred_decoded_by_charset_and_never_kept_raw() {
        let raw = message(json!({
            "id": "m", "internalDate": "1000",
            "payload": {"mimeType": "multipart/alternative", "parts": [
                {"mimeType": "text/plain", "body": {"data": encode("plain version")}},
                {"mimeType": "text/html",
                 "headers": [{"name": "Content-Type", "value": "text/html; charset=\"iso-8859-1\""}],
                 "body": {"data": URL_SAFE_NO_PAD.encode([b"<p>J".as_slice(), &[0xf6], b"rg <b>wrote</b></p><img src=\"https://t.example/p.gif\"><script>x()</script>".as_slice()].concat())}}
            ]}
        }));
        let body = raw.body();

        assert_eq!(
            body.blocks,
            vec![
                Block::Paragraph(vec![
                    brief_mail::Span::Text("Jörg ".into()),
                    brief_mail::Span::Bold("wrote".into())
                ]),
                Block::BlockedImage,
            ]
        );
    }

    #[test]
    fn plain_only_messages_and_attachments_are_listed() {
        let raw = message(json!({
            "id": "m", "internalDate": "1000",
            "payload": {"mimeType": "multipart/mixed", "parts": [
                {"mimeType": "text/plain", "body": {"data": encode("Hello\n\n> quoted")}},
                {"mimeType": "application/pdf", "filename": "Invoice.pdf", "body": {"size": 2048, "attachmentId": "x"}},
                {"mimeType": "image/png", "filename": "", "body": {"size": 10}}
            ]}
        }));
        let body = raw.body();

        assert_eq!(
            body.blocks,
            vec![
                Block::Paragraph(vec![brief_mail::Span::Text("Hello".into())]),
                Block::Quote("quoted".into()),
            ]
        );
        assert_eq!(
            body.attachments,
            vec![Attachment {
                name: "Invoice.pdf".into(),
                kind: "PDF".into(),
                size_bytes: 2048,
                downloaded: false
            }]
        );
    }

    #[test]
    fn a_message_without_a_readable_date_is_an_invalid_response() {
        assert_eq!(
            message(json!({"id": "m"})).into_message().err(),
            Some(Error::InvalidResponse)
        );
    }
}
