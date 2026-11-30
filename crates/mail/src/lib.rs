//! Pure mail domain: message summaries, render models, folders and list rules. No GUI, HTTP or
//! storage. Bodies reach the reader as a small block model, never as raw HTML, so remote content
//! cannot load by construction.

mod body;
mod compose;
mod display;
mod filter;
pub mod mime;

pub use body::{blocks_from_html, blocks_from_plain};
pub use compose::{ComposeError, MAX_MESSAGE_BYTES, Mailbox, OutgoingMessage, ReplyTo};
pub use display::{SenderTile, received_label, sender_tile};
pub use filter::{Scope, matches_query};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// What the list needs per message: metadata only, so thousands of rows stay cheap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSummary {
    /// `gmail:<account_id>:<message_id>`, see `brief_model::mail_message_key`.
    pub message_key: String,
    pub account_id: String,
    pub thread_id: String,
    pub from_name: String,
    pub from_address: String,
    pub subject: String,
    pub snippet: String,
    pub received_at: DateTime<Utc>,
    pub unread: bool,
    pub starred: bool,
    pub has_attachments: bool,
    /// User labels shown as chips; system labels (Inbox, Sent, Trash) are not repeated here.
    pub labels: Vec<String>,
    pub folder: Folder,
}

/// Where a message currently lives. Delete is Trash only; there is no permanent delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Folder {
    Inbox,
    Archive,
    Sent,
    Drafts,
    Spam,
    Trash,
}

impl Folder {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Archive => "Archive",
            Self::Sent => "Sent",
            Self::Drafts => "Drafts",
            Self::Spam => "Spam",
            Self::Trash => "Trash",
        }
    }
}

/// Inline run inside a paragraph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    Text(String),
    Bold(String),
    Italic(String),
    /// Shown with its real destination on hover; never fetched.
    Link {
        text: String,
        destination: String,
    },
}

/// The reader's render model, produced by the sanitizer from the message body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    Paragraph(Vec<Span>),
    Bullets(Vec<String>),
    Quote(String),
    /// A remote image that was removed; the reader shows a note instead of loading it.
    BlockedImage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub kind: String,
    pub size_bytes: u64,
    pub downloaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageBody {
    pub message_key: String,
    pub to: String,
    pub cc: String,
    pub blocks: Vec<Block>,
    pub attachments: Vec<Attachment>,
}

impl MessageBody {
    pub fn has_blocked_images(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| matches!(block, Block::BlockedImage))
    }
}

/// The compose form. Autosaved locally every few seconds so a crash never loses text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeDraft {
    pub from_account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
}

impl ComposeDraft {
    /// Send needs at least one recipient and either a subject or a body.
    pub fn can_send(&self) -> bool {
        !self.to.is_empty() && (!self.subject.trim().is_empty() || !self.body.trim().is_empty())
    }

    pub fn reply(to_address: &str, subject: &str, from_account_id: &str) -> Self {
        let subject = if subject.to_lowercase().starts_with("re:") {
            subject.to_owned()
        } else {
            format!("Re: {subject}")
        };

        Self {
            from_account_id: from_account_id.to_owned(),
            to: vec![to_address.to_owned()],
            subject,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_keeps_one_re_prefix() {
        assert_eq!(
            ComposeDraft::reply("a@x.com", "Hello", "acc").subject,
            "Re: Hello"
        );
        assert_eq!(
            ComposeDraft::reply("a@x.com", "Re: Hello", "acc").subject,
            "Re: Hello"
        );
    }

    #[test]
    fn send_needs_a_recipient_and_some_content() {
        let mut draft = ComposeDraft::default();
        assert!(!draft.can_send());

        draft.to.push("a@x.com".into());
        assert!(!draft.can_send());

        draft.subject = "Hi".into();
        assert!(draft.can_send());
    }
}
