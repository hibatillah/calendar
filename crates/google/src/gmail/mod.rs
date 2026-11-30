//! Gmail REST client and the mapping from Gmail JSON to the mail crate's models.
//!
//! Reading uses `messages.list` for a first sync, `messages.get` (metadata for rows, full for the
//! reader) and `history.list` with a stored `historyId` afterwards. An expired `historyId` is
//! [`crate::Error::Gone`]: drop the cursor and sync from scratch. Sending uses `messages.send` with
//! a locally built RFC 5322 message. Every method needs the `gmail.modify` grant, otherwise Google
//! answers with `InsufficientPermissions`.

mod api;
mod mapping;

use brief_mail::{Attachment, Block};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

pub use api::{HistoryChanges, MessageFilter};

/// A message id with its conversation, as `messages.list` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageRef {
    pub message_id: String,
    pub thread_id: String,
}

/// One account's label names, so user label ids (`Label_12`) can be shown as names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelNames(HashMap<String, String>);

impl LabelNames {
    pub fn new(labels: impl IntoIterator<Item = (String, String)>) -> Self {
        Self(labels.into_iter().collect())
    }

    /// The name of a user label; system labels (`INBOX`, `UNREAD`, `CATEGORY_*`) are not chips.
    pub fn user_label(&self, label_id: &str) -> Option<String> {
        self.0.get(label_id).cloned()
    }
}

/// A Gmail label. `system` labels are built in (Inbox, Sent, ...); the rest are the user's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmailLabel {
    pub id: String,
    pub name: String,
    pub system: bool,
}

/// What `users.getProfile` says: the mailbox's current `historyId`, the baseline of a first sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxProfile {
    pub history_id: String,
}

/// Everything the list and notifications need about one message, taken from headers and labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GmailMessage {
    pub message_id: String,
    pub thread_id: String,
    pub history_id: String,
    pub label_ids: Vec<String>,
    pub snippet: String,
    pub received_at: DateTime<Utc>,
    pub from_name: String,
    pub from_address: String,
    /// Decoded `To` and `Cc` header lines, for the reader's header block.
    pub to: String,
    pub cc: String,
    pub subject: String,
    /// The RFC 5322 `Message-ID` and `References` headers, needed to answer in the same thread.
    pub rfc_message_id: String,
    pub references: String,
    /// The `X-Brief-Operation` header of a message this app sent, empty otherwise.
    pub operation_marker: String,
    /// From the MIME type of the metadata read; the full read is exact.
    pub has_attachments: bool,
}

/// The reader's content: blocks (never raw HTML) and the attachment list. Remote images are
/// reduced to [`Block::BlockedImage`] here and never fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GmailBody {
    pub blocks: Vec<Block>,
    pub attachments: Vec<Attachment>,
}

/// What Gmail returned for a sent message or a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub message_id: String,
    pub thread_id: String,
}
