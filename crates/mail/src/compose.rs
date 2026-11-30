//! Builds an outgoing message as RFC 5322 text: header encoding, recipient checks, reply
//! threading headers and a UTF-8 plain-text body. Pure; Gmail receives the result as `raw`.

use crate::{
    ComposeDraft,
    mime::{HeaderError, encode_header_text, encode_mailbox, parse_address},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};

/// Most recipients one message may carry; Gmail refuses far fewer anyway.
const MAX_RECIPIENTS: usize = 100;
/// Raw messages above this size are refused before upload.
pub const MAX_MESSAGE_BYTES: usize = 3 * 1024 * 1024;
/// How many earlier message ids `References` keeps (RFC 5322 advises trimming long chains).
const MAX_REFERENCES: usize = 20;
const FOLD_WIDTH: usize = 76;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mailbox {
    pub name: String,
    pub address: String,
}

/// The message being answered; supplies `In-Reply-To` and `References`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyTo {
    /// The original's `Message-ID` header, with angle brackets.
    pub message_id: String,
    /// The original's `References` header, if it had one.
    pub references: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub from: Mailbox,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    /// `<unique@host>`; the caller generates it so a send can be found again by id.
    pub message_id: String,
    pub date: DateTime<Utc>,
    pub reply: Option<ReplyTo>,
    /// Written as `X-Brief-Operation`, so a send whose outcome is unknown can be found again by
    /// the operation that made it even if Gmail replaces the `Message-ID`.
    pub operation_marker: Option<String>,
}

/// Why a message cannot be built. None of these carry the offending text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeError {
    NoRecipient,
    TooManyRecipients,
    InvalidAddress,
    /// A control character in the subject or a display name.
    InvalidText,
    InvalidMessageId,
    TooLarge,
}

impl From<HeaderError> for ComposeError {
    fn from(error: HeaderError) -> Self {
        match error {
            HeaderError::InvalidAddress => Self::InvalidAddress,
            HeaderError::InvalidText => Self::InvalidText,
        }
    }
}

impl OutgoingMessage {
    pub fn from_draft(
        draft: &ComposeDraft,
        from: Mailbox,
        message_id: String,
        date: DateTime<Utc>,
        reply: Option<ReplyTo>,
        operation_marker: Option<String>,
    ) -> Self {
        Self {
            from,
            to: draft.to.clone(),
            cc: draft.cc.clone(),
            bcc: draft.bcc.clone(),
            subject: draft.subject.clone(),
            body: draft.body.clone(),
            message_id,
            date,
            reply,
            operation_marker,
        }
    }

    /// The text Gmail's `raw` field carries, with CRLF line ends.
    pub fn to_rfc5322(&self) -> Result<String, ComposeError> {
        let recipients = self.to.len() + self.cc.len() + self.bcc.len();
        if recipients == 0 {
            return Err(ComposeError::NoRecipient);
        }
        if recipients > MAX_RECIPIENTS {
            return Err(ComposeError::TooManyRecipients);
        }
        if !valid_message_id(&self.message_id) {
            return Err(ComposeError::InvalidMessageId);
        }

        let mut headers = vec![
            format!(
                "From: {}",
                encode_mailbox(&self.from.name, &self.from.address)?
            ),
            fold_list("To", &mailboxes(&self.to)?),
            fold_list("Cc", &mailboxes(&self.cc)?),
            fold_list("Bcc", &mailboxes(&self.bcc)?),
            format!("Subject: {}", encode_header_text(&self.subject)?),
            format!("Date: {}", self.date.to_rfc2822()),
            format!("Message-ID: {}", self.message_id),
        ];
        if let Some(reply) = &self.reply {
            let (in_reply_to, references) = threading(reply)?;
            headers.push(format!("In-Reply-To: {in_reply_to}"));
            headers.push(fold_words("References", &references));
        }
        if let Some(marker) = &self.operation_marker {
            let valid = !marker.is_empty()
                && marker.len() <= 80
                && marker
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !valid {
                return Err(ComposeError::InvalidText);
            }
            headers.push(format!("X-Brief-Operation: {marker}"));
        }
        headers.retain(|header| !header.is_empty());
        headers.push("MIME-Version: 1.0".into());

        let body = self.body.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = body.split('\n').collect();
        let sevenbit = body.is_ascii() && lines.iter().all(|line| line.len() <= 900);
        let encoded_body = if sevenbit {
            headers.push("Content-Type: text/plain; charset=UTF-8".into());
            headers.push("Content-Transfer-Encoding: 7bit".into());
            lines.join("\r\n")
        } else {
            headers.push("Content-Type: text/plain; charset=UTF-8".into());
            headers.push("Content-Transfer-Encoding: base64".into());
            wrap_base64(&STANDARD.encode(lines.join("\r\n").as_bytes()))
        };

        let message = format!("{}\r\n\r\n{encoded_body}\r\n", headers.join("\r\n"));
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(ComposeError::TooLarge);
        }

        Ok(message)
    }
}

fn mailboxes(addresses: &[String]) -> Result<Vec<String>, ComposeError> {
    addresses
        .iter()
        .map(|entry| {
            let (name, address) = parse_address(entry);
            encode_mailbox(&name, &address).map_err(ComposeError::from)
        })
        .collect()
}

fn valid_message_id(value: &str) -> bool {
    value.len() > 4
        && value.starts_with('<')
        && value.ends_with('>')
        && value.contains('@')
        && !value.contains(|character: char| character.is_whitespace() || character.is_control())
}

/// `In-Reply-To` and the `References` ids for an answer: the original's chain plus the original.
fn threading(reply: &ReplyTo) -> Result<(String, Vec<String>), ComposeError> {
    let message_id = reply.message_id.trim();
    if !valid_message_id(message_id) {
        return Err(ComposeError::InvalidMessageId);
    }
    let mut references: Vec<String> = reply
        .references
        .split_whitespace()
        .filter(|candidate| valid_message_id(candidate))
        .map(str::to_owned)
        .collect();
    if !references.iter().any(|existing| existing == message_id) {
        references.push(message_id.to_owned());
    }
    let excess = references.len().saturating_sub(MAX_REFERENCES);
    references.drain(..excess);

    Ok((message_id.to_owned(), references))
}

/// `Name: a, b, c` folded before 76 columns; empty when there is nothing to list.
fn fold_list(name: &str, items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut output = format!("{name}:");
    let mut line_length = output.len();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            output.push(',');
            line_length += 1;
        }
        let first_line = item.split("\r\n").next().map_or(0, str::len);
        if index > 0 && line_length + 1 + first_line > FOLD_WIDTH {
            output.push_str("\r\n ");
            line_length = 1;
        } else {
            output.push(' ');
            line_length += 1;
        }
        output.push_str(item);
        line_length = match item.rsplit_once("\r\n") {
            Some((_, last)) => last.len(),
            None => line_length + item.len(),
        };
    }

    output
}

fn fold_words(name: &str, words: &[String]) -> String {
    let mut output = format!("{name}:");
    let mut line_length = output.len();
    for word in words {
        if line_length + 1 + word.len() > FOLD_WIDTH {
            output.push_str("\r\n ");
            line_length = 1;
        } else {
            output.push(' ');
            line_length += 1;
        }
        output.push_str(word);
        line_length += word.len();
    }

    output
}

fn wrap_base64(encoded: &str) -> String {
    encoded
        .as_bytes()
        .chunks(76)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::decode_header;
    use chrono::TimeZone;

    fn message() -> OutgoingMessage {
        OutgoingMessage {
            from: Mailbox {
                name: "Sam Example".into(),
                address: "sam@example.com".into(),
            },
            to: vec!["ann@example.com".into()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hello".into(),
            body: "Line one\nLine two".into(),
            message_id: "<abc123@brief.local>".into(),
            date: Utc.with_ymd_and_hms(2026, 11, 30, 9, 15, 0).unwrap(),
            reply: None,
            operation_marker: None,
        }
    }

    #[test]
    fn a_plain_message_has_crlf_headers_a_blank_line_and_a_7bit_body() {
        let raw = message().to_rfc5322().unwrap();

        assert_eq!(
            raw,
            "From: Sam Example <sam@example.com>\r\nTo: ann@example.com\r\nSubject: Hello\r\n\
             Date: Mon, 30 Nov 2026 09:15:00 +0000\r\nMessage-ID: <abc123@brief.local>\r\n\
             MIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\n\
             Content-Transfer-Encoding: 7bit\r\n\r\nLine one\r\nLine two\r\n"
        );
    }

    #[test]
    fn non_ascii_subject_name_and_body_are_encoded_and_round_trip() {
        let mut outgoing = message();
        outgoing.subject = "Rapat Jumat \u{2013} jadwal baru \u{1f4c5}".into();
        outgoing.from.name = "Andr\u{e9} Example".into();
        outgoing.body = "Halo \u{4e16}\u{754c}".into();
        let raw = outgoing.to_rfc5322().unwrap();

        assert!(raw.is_ascii(), "every header and body byte is ASCII");
        assert!(raw.contains("Content-Transfer-Encoding: base64\r\n"));
        let subject = raw
            .split("\r\nSubject: ")
            .nth(1)
            .and_then(|rest| rest.split("\r\nDate:").next())
            .unwrap();
        assert_eq!(decode_header(subject), outgoing.subject);
        let body = raw.split("\r\n\r\n").nth(1).unwrap().replace("\r\n", "");
        assert_eq!(
            String::from_utf8(STANDARD.decode(body).unwrap()).unwrap(),
            outgoing.body
        );
    }

    #[test]
    fn a_reply_carries_in_reply_to_and_the_trimmed_reference_chain() {
        let mut outgoing = message();
        let chain: Vec<String> = (0..25).map(|index| format!("<m{index}@x.com>")).collect();
        outgoing.reply = Some(ReplyTo {
            message_id: "<m24@x.com>".into(),
            references: chain.join("\r\n\t"),
        });
        let raw = outgoing.to_rfc5322().unwrap();

        assert!(raw.contains("In-Reply-To: <m24@x.com>\r\n"));
        let references = raw
            .split("\r\nReferences:")
            .nth(1)
            .and_then(|rest| rest.split("\r\nMIME-Version").next())
            .unwrap()
            .replace("\r\n ", " ");
        let ids: Vec<&str> = references.split_whitespace().collect();
        assert_eq!(ids.len(), MAX_REFERENCES);
        assert_eq!(ids.last(), Some(&"<m24@x.com>"));
        assert_eq!(ids.first(), Some(&"<m5@x.com>"));
        assert!(raw.lines().all(|line| line.len() <= 78));

        // The original's id is added when the chain lacks it.
        outgoing.reply = Some(ReplyTo {
            message_id: "<orig@x.com>".into(),
            references: String::new(),
        });
        let raw = outgoing.to_rfc5322().unwrap();
        assert!(raw.contains("References: <orig@x.com>\r\n"));
    }

    #[test]
    fn recipients_are_required_checked_and_cannot_inject_headers() {
        let mut outgoing = message();
        outgoing.to.clear();
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::NoRecipient));

        outgoing.to = vec!["ann@example.com\r\nBcc: spy@example.com".into()];
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::InvalidAddress));

        outgoing.to = vec!["not-an-address".into()];
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::InvalidAddress));

        outgoing.to = vec!["ann@example.com".into()];
        outgoing.subject = "Hi\r\nBcc: spy@example.com".into();
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::InvalidText));

        outgoing.subject = "Hi".into();
        outgoing.message_id = "<bad id@x>".into();
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::InvalidMessageId));

        outgoing.message_id = "<ok@x.com>".into();
        outgoing.to = (0..101).map(|index| format!("u{index}@x.com")).collect();
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::TooManyRecipients));
    }

    #[test]
    fn cc_and_bcc_headers_fold_and_oversize_messages_are_refused() {
        let mut outgoing = message();
        outgoing.cc = (0..8)
            .map(|index| format!("person{index}@example.com"))
            .collect();
        outgoing.bcc = vec!["hidden@example.com".into()];
        let raw = outgoing.to_rfc5322().unwrap();

        assert!(raw.contains("Bcc: hidden@example.com\r\n"));
        assert!(raw.contains("Cc: person0@example.com, person1@example.com"));
        assert!(raw.lines().all(|line| line.len() <= 78));

        outgoing.body = "x".repeat(MAX_MESSAGE_BYTES);
        assert_eq!(outgoing.to_rfc5322(), Err(ComposeError::TooLarge));
    }

    /// Every line break in the message is CRLF: no bare LF and no bare CR anywhere.
    fn assert_only_crlf(raw: &str) {
        let bytes = raw.as_bytes();
        for (index, byte) in bytes.iter().enumerate() {
            match byte {
                b'\n' => assert!(index > 0 && bytes[index - 1] == b'\r', "bare LF at {index}"),
                b'\r' => assert_eq!(bytes.get(index + 1), Some(&b'\n'), "bare CR at {index}"),
                _ => {}
            }
        }
    }

    #[test]
    fn folded_headers_and_bodies_use_crlf_only() {
        let mut outgoing = message();
        outgoing.from.name = "Andr\u{e9} \u{4e16}\u{754c}".repeat(8);
        outgoing.subject = "Rapat Jumat \u{2013} jadwal baru ".repeat(6);
        outgoing.to = (0..12)
            .map(|index| format!("recipient{index}@example.com"))
            .collect();
        outgoing.cc = (0..12)
            .map(|index| format!("Sam \u{e9} {index} <copy{index}@example.com>"))
            .collect();
        outgoing.bcc = vec!["hidden@example.com".into()];
        outgoing.reply = Some(ReplyTo {
            message_id: "<m9@x.com>".into(),
            references: (0..15)
                .map(|index| format!("<ref{index}@example.com>"))
                .collect::<Vec<_>>()
                .join("\n\t"),
        });
        outgoing.body = "one\rtwo\nthree\r\nfour \u{e9}".repeat(40);

        let raw = outgoing.to_rfc5322().unwrap();

        assert_only_crlf(&raw);
        assert!(raw.contains("\r\n "), "long headers were folded");
        // RFC 5322's hard limit; encoded words are at most 75 characters (see mime tests).
        assert!(raw.lines().all(|line| line.len() <= 998));

        outgoing.body = "plain ascii\nbody".into();
        assert_only_crlf(&outgoing.to_rfc5322().unwrap());
    }

    #[test]
    fn a_draft_converts_without_changing_its_recipients() {
        let draft = ComposeDraft {
            from_account_id: "acc".into(),
            to: vec!["a@x.com".into()],
            cc: vec!["b@x.com".into()],
            bcc: vec!["c@x.com".into()],
            subject: "S".into(),
            body: "B".into(),
        };
        let outgoing = OutgoingMessage::from_draft(
            &draft,
            message().from,
            "<id@x.com>".into(),
            message().date,
            None,
            Some("op-1".into()),
        );

        assert_eq!(
            (
                outgoing.to.clone(),
                outgoing.cc.clone(),
                outgoing.bcc.clone()
            ),
            (draft.to, draft.cc, draft.bcc)
        );
        assert!(
            outgoing
                .to_rfc5322()
                .unwrap()
                .contains("\r\nX-Brief-Operation: op-1\r\n")
        );

        let mut injected = outgoing;
        injected.operation_marker = Some("op\r\nBcc: x@y.com".into());
        assert_eq!(injected.to_rfc5322(), Err(ComposeError::InvalidText));
    }
}
