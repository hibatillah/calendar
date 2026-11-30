//! Gmail rows of the cache: labels, one history cursor per account, message summaries, fetched
//! bodies and the journal of sent messages. Everything is keyed by `account_id`, so two accounts
//! never mix, and removing an account removes all of it.

use super::Store;
use crate::Error;
use brief_google::{GmailBody, GmailLabel, GmailMessage, LabelNames};
use brief_mail::{Attachment, Block, Folder, MessageBody, MessageSummary};
use brief_model::mail_message_key;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, Row, params};
use std::collections::HashSet;

/// Where the next history read starts. `None` means the next sync is a full one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailCursor {
    pub history_id: Option<String>,
    pub synced_at: Option<DateTime<Utc>>,
}

/// A message row as cached: the list summary plus what answering needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedMail {
    pub summary: MessageSummary,
    pub to: String,
    pub cc: String,
    pub rfc_message_id: String,
    pub references: String,
}

impl CachedMail {
    pub fn from_gmail(message: &GmailMessage, account_id: &str, labels: &LabelNames) -> Self {
        Self {
            summary: message.to_summary(account_id, labels),
            to: message.to.clone(),
            cc: message.cc.clone(),
            rfc_message_id: message.rfc_message_id.clone(),
            references: message.references.clone(),
        }
    }

    /// The provider id inside `gmail:<account_id>:<message_id>`.
    pub fn message_id(&self) -> &str {
        self.summary
            .message_key
            .rsplit_once(':')
            .map_or(self.summary.message_key.as_str(), |parts| parts.1)
    }
}

/// Where a send stands. Like a write, a send whose outcome is not known is never replayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendState {
    /// Recorded before the request. If `issued` is still false, nothing was ever sent.
    Pending,
    /// Gmail accepted it.
    Applied,
    /// Certain: Gmail rejected it or it never left.
    Failed,
    /// The request was made and the outcome is unknown; the next sync looks in Sent for it.
    Uncertain,
    /// Still not found in Sent after the lookup window: it may or may not have been sent. Never
    /// resent, never looked for again.
    Unconfirmed,
}

impl SendState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Failed => "failed",
            Self::Uncertain => "uncertain",
            Self::Unconfirmed => "unconfirmed",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "applied" => Self::Applied,
            "failed" => Self::Failed,
            "uncertain" => Self::Uncertain,
            "unconfirmed" => Self::Unconfirmed,
            _ => Self::Pending,
        }
    }
}

/// One sent message in the journal. Like the event journal it holds no content: it can tell what
/// happened, never redo it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRecord {
    pub operation_id: String,
    pub account_id: String,
    /// The `Message-ID` the message was built with; how an unknown outcome is found again.
    pub rfc_message_id: String,
    pub thread_id: String,
    pub state: SendState,
    /// Gmail's id once the send is known to have happened.
    pub message_id: String,
    pub created_at: DateTime<Utc>,
    /// Set just before the HTTP request is made. A `Pending` row that never got here can be
    /// settled as not sent without asking Gmail.
    pub issued: bool,
}

fn folder_name(folder: Folder) -> &'static str {
    match folder {
        Folder::Inbox => "inbox",
        Folder::Archive => "archive",
        Folder::Sent => "sent",
        Folder::Drafts => "drafts",
        Folder::Spam => "spam",
        Folder::Trash => "trash",
    }
}

fn parse_folder(name: &str) -> Folder {
    match name {
        "inbox" => Folder::Inbox,
        "sent" => Folder::Sent,
        "drafts" => Folder::Drafts,
        "spam" => Folder::Spam,
        "trash" => Folder::Trash,
        _ => Folder::Archive,
    }
}

const MESSAGE_COLUMNS: &str = "account_id, message_id, thread_id, from_name, from_address, subject, snippet, received_at, unread, starred, has_attachments, folder, labels, to_line, cc_line, rfc_message_id, references_header";

fn read_message(row: &Row) -> rusqlite::Result<CachedMail> {
    let account_id: String = row.get(0)?;
    let message_id: String = row.get(1)?;
    let received: i64 = row.get(7)?;
    let labels: String = row.get(12)?;

    Ok(CachedMail {
        summary: MessageSummary {
            message_key: mail_message_key(&account_id, &message_id),
            account_id,
            thread_id: row.get(2)?,
            from_name: row.get(3)?,
            from_address: row.get(4)?,
            subject: row.get(5)?,
            snippet: row.get(6)?,
            received_at: DateTime::from_timestamp(received, 0)
                .ok_or(rusqlite::Error::IntegralValueOutOfRange(7, received))?,
            unread: row.get(8)?,
            starred: row.get(9)?,
            has_attachments: row.get(10)?,
            folder: parse_folder(&row.get::<_, String>(11)?),
            labels: serde_json::from_str(&labels).unwrap_or_default(),
        },
        to: row.get(13)?,
        cc: row.get(14)?,
        rfc_message_id: row.get(15)?,
        references: row.get(16)?,
    })
}

fn upsert_message(
    transaction: &rusqlite::Transaction,
    account_id: &str,
    mail: &CachedMail,
) -> Result<(), Error> {
    let summary = &mail.summary;
    transaction.execute(
        &format!(
            "INSERT INTO mail_messages ({MESSAGE_COLUMNS})
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(account_id, message_id) DO UPDATE SET
               thread_id = ?3, from_name = ?4, from_address = ?5, subject = ?6, snippet = ?7,
               received_at = ?8, unread = ?9, starred = ?10, has_attachments = ?11, folder = ?12,
               labels = ?13, to_line = ?14, cc_line = ?15, rfc_message_id = ?16,
               references_header = ?17"
        ),
        params![
            account_id,
            mail.message_id(),
            summary.thread_id,
            summary.from_name,
            summary.from_address,
            summary.subject,
            summary.snippet,
            summary.received_at.timestamp(),
            summary.unread,
            summary.starred,
            summary.has_attachments,
            folder_name(summary.folder),
            serde_json::to_string(&summary.labels).unwrap_or_else(|_| "[]".into()),
            mail.to,
            mail.cc,
            mail.rfc_message_id,
            mail.references,
        ],
    )?;

    Ok(())
}

fn record_cursor(
    transaction: &rusqlite::Transaction,
    account_id: &str,
    history_id: &str,
    synced_at: DateTime<Utc>,
) -> Result<(), Error> {
    transaction.execute(
        "INSERT INTO mail_state (account_id, history_id, synced_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(account_id) DO UPDATE SET history_id = ?2, synced_at = ?3",
        params![account_id, history_id, synced_at.timestamp()],
    )?;

    Ok(())
}

impl Store {
    pub fn mail_cursor(&self, account_id: &str) -> Result<MailCursor, Error> {
        let cursor = self
            .connection
            .query_row(
                "SELECT history_id, synced_at FROM mail_state WHERE account_id = ?1",
                [account_id],
                |row| {
                    let synced: Option<i64> = row.get(1)?;
                    Ok(MailCursor {
                        history_id: row.get(0)?,
                        synced_at: synced.and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
                    })
                },
            )
            .optional()?;

        Ok(cursor.unwrap_or_default())
    }

    /// After an expired history id: the cached messages stay visible until the full sync replaces
    /// them.
    pub fn clear_mail_cursor(&self, account_id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE mail_state SET history_id = NULL WHERE account_id = ?1",
            [account_id],
        )?;

        Ok(())
    }

    /// Replaces the account's label list.
    pub fn replace_labels(&mut self, account_id: &str, labels: &[GmailLabel]) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM mail_labels WHERE account_id = ?1",
            [account_id],
        )?;
        for label in labels {
            transaction.execute(
                "INSERT OR REPLACE INTO mail_labels (account_id, label_id, name, is_system)
                 VALUES (?1, ?2, ?3, ?4)",
                params![account_id, label.id, label.name, label.system],
            )?;
        }
        transaction.commit()?;

        Ok(())
    }

    /// User labels only; system labels are not shown as chips.
    pub fn label_names(&self, account_id: &str) -> Result<LabelNames, Error> {
        let mut statement = self.connection.prepare(
            "SELECT label_id, name FROM mail_labels WHERE account_id = ?1 AND is_system = 0",
        )?;
        let names: Vec<(String, String)> = statement
            .query_map([account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;

        Ok(LabelNames::new(names))
    }

    pub fn mail_message_ids(&self, account_id: &str) -> Result<HashSet<String>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT message_id FROM mail_messages WHERE account_id = ?1")?;
        let ids = statement
            .query_map([account_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;

        Ok(ids)
    }

    /// A first or repeated full sync: the account's cached messages become exactly `messages`
    /// (bodies of messages that stay are kept) and the cursor is recorded, in one transaction.
    pub fn store_mail_full_sync(
        &mut self,
        account_id: &str,
        messages: &[CachedMail],
        history_id: &str,
        synced_at: DateTime<Utc>,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        let keep: HashSet<&str> = messages.iter().map(CachedMail::message_id).collect();
        let cached: Vec<String> = transaction
            .prepare("SELECT message_id FROM mail_messages WHERE account_id = ?1")?
            .query_map([account_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for gone in cached.iter().filter(|id| !keep.contains(id.as_str())) {
            transaction.execute(
                "DELETE FROM mail_messages WHERE account_id = ?1 AND message_id = ?2",
                [account_id, gone],
            )?;
        }
        for message in messages {
            upsert_message(&transaction, account_id, message)?;
        }
        record_cursor(&transaction, account_id, history_id, synced_at)?;
        transaction.commit()?;

        Ok(())
    }

    /// An incremental sync: upserts and deletions in one transaction with the new cursor.
    pub fn store_mail_history(
        &mut self,
        account_id: &str,
        upserts: &[CachedMail],
        deleted: &[String],
        history_id: &str,
        synced_at: DateTime<Utc>,
    ) -> Result<(), Error> {
        let transaction = self.connection.transaction()?;
        for message in upserts {
            upsert_message(&transaction, account_id, message)?;
        }
        for id in deleted {
            transaction.execute(
                "DELETE FROM mail_messages WHERE account_id = ?1 AND message_id = ?2",
                [account_id, id],
            )?;
        }
        record_cursor(&transaction, account_id, history_id, synced_at)?;
        transaction.commit()?;

        Ok(())
    }

    /// Every cached message of every account, newest first.
    pub fn mail_messages(&self) -> Result<Vec<MessageSummary>, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM mail_messages ORDER BY received_at DESC, message_id"
        ))?;
        let messages = statement
            .query_map([], read_message)?
            .map(|row| row.map(|mail| mail.summary))
            .collect::<Result<_, _>>()?;

        Ok(messages)
    }

    pub fn mail_message(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<Option<CachedMail>, Error> {
        let mail = self
            .connection
            .query_row(
                &format!(
                    "SELECT {MESSAGE_COLUMNS} FROM mail_messages
                     WHERE account_id = ?1 AND message_id = ?2"
                ),
                [account_id, message_id],
                read_message,
            )
            .optional()?;

        Ok(mail)
    }

    /// Keeps a fetched body next to its message. A body for a message that is not cached is
    /// dropped, so a body never outlives its row.
    pub fn store_mail_body(
        &self,
        account_id: &str,
        message_id: &str,
        body: &GmailBody,
    ) -> Result<(), Error> {
        let blocks = serde_json::to_string(&body.blocks).unwrap_or_else(|_| "[]".into());
        let attachments = serde_json::to_string(&body.attachments).unwrap_or_else(|_| "[]".into());
        self.connection.execute(
            "INSERT INTO mail_bodies (account_id, message_id, blocks, attachments)
             SELECT ?1, ?2, ?3, ?4
             WHERE EXISTS (SELECT 1 FROM mail_messages WHERE account_id = ?1 AND message_id = ?2)
             ON CONFLICT(account_id, message_id) DO UPDATE SET blocks = ?3, attachments = ?4",
            params![account_id, message_id, blocks, attachments],
        )?;
        self.connection.execute(
            "UPDATE mail_messages SET has_attachments = ?3 WHERE account_id = ?1 AND message_id = ?2",
            params![account_id, message_id, !body.attachments.is_empty()],
        )?;

        Ok(())
    }

    /// The reader content of a cached message, `None` until it was fetched once.
    pub fn mail_body(
        &self,
        account_id: &str,
        message_id: &str,
    ) -> Result<Option<MessageBody>, Error> {
        let stored = self
            .connection
            .query_row(
                "SELECT b.blocks, b.attachments, m.to_line, m.cc_line
                 FROM mail_bodies b JOIN mail_messages m
                   ON m.account_id = b.account_id AND m.message_id = b.message_id
                 WHERE b.account_id = ?1 AND b.message_id = ?2",
                [account_id, message_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;

        Ok(stored.map(|(blocks, attachments, to, cc)| MessageBody {
            message_key: mail_message_key(account_id, message_id),
            to,
            cc,
            blocks: serde_json::from_str::<Vec<Block>>(&blocks).unwrap_or_default(),
            attachments: serde_json::from_str::<Vec<Attachment>>(&attachments).unwrap_or_default(),
        }))
    }

    /// Drops messages received before `cutoff` (bodies go with them) so the cache keeps a window.
    pub fn prune_mail_before(&self, cutoff: DateTime<Utc>) -> Result<(), Error> {
        self.connection.execute(
            "DELETE FROM mail_messages WHERE received_at < ?1",
            [cutoff.timestamp()],
        )?;

        Ok(())
    }

    /// Records a send before it is attempted. A repeated `operation_id` returns the stored row
    /// untouched, so a retry never sends a second message on its own.
    pub fn begin_send(&self, record: &SendRecord) -> Result<SendRecord, Error> {
        self.connection.execute(
            "INSERT OR IGNORE INTO mail_sends (operation_id, account_id, rfc_message_id, thread_id, state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                record.operation_id,
                record.account_id,
                record.rfc_message_id,
                record.thread_id,
                record.state.as_str(),
                record.created_at.timestamp()
            ],
        )?;

        self.send_record(&record.operation_id)?
            .ok_or(Error::Storage(rusqlite::Error::QueryReturnedNoRows))
    }

    pub fn send_record(&self, operation_id: &str) -> Result<Option<SendRecord>, Error> {
        let record = self
            .connection
            .query_row(
                "SELECT operation_id, account_id, rfc_message_id, thread_id, state, message_id, created_at, issued
                 FROM mail_sends WHERE operation_id = ?1",
                [operation_id],
                |row| {
                    let created: i64 = row.get(6)?;
                    Ok(SendRecord {
                        created_at: DateTime::from_timestamp(created, 0)
                            .ok_or(rusqlite::Error::IntegralValueOutOfRange(6, created))?,
                        operation_id: row.get(0)?,
                        account_id: row.get(1)?,
                        rfc_message_id: row.get(2)?,
                        thread_id: row.get(3)?,
                        state: SendState::parse(&row.get::<_, String>(4)?),
                        message_id: row.get(5)?,
                        issued: row.get(7)?,
                    })
                },
            )
            .optional()?;

        Ok(record)
    }

    /// Marks that the request is about to be made. Call it right before the HTTP call.
    pub fn mark_send_issued(&self, operation_id: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE mail_sends SET issued = 1 WHERE operation_id = ?1",
            [operation_id],
        )?;

        Ok(())
    }

    pub fn finish_send(
        &self,
        operation_id: &str,
        state: SendState,
        message_id: &str,
        thread_id: &str,
    ) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE mail_sends SET state = ?2, message_id = ?3,
               thread_id = CASE WHEN ?4 = '' THEN thread_id ELSE ?4 END
             WHERE operation_id = ?1",
            params![operation_id, state.as_str(), message_id, thread_id],
        )?;

        Ok(())
    }

    /// Sends whose outcome is not known yet, for the account.
    pub fn open_sends(&self, account_id: &str) -> Result<Vec<SendRecord>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT operation_id FROM mail_sends
             WHERE account_id = ?1 AND state IN ('pending', 'uncertain') ORDER BY created_at",
        )?;
        let ids: Vec<String> = statement
            .query_map([account_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;

        let mut records = Vec::new();
        for id in ids {
            records.extend(self.send_record(&id)?);
        }

        Ok(records)
    }

    /// Finished sends older than `cutoff` leave the journal; open ones never do.
    pub fn prune_sends_before(&self, cutoff: DateTime<Utc>) -> Result<(), Error> {
        self.connection.execute(
            "DELETE FROM mail_sends
             WHERE created_at < ?1 AND state IN ('applied', 'failed', 'unconfirmed')",
            [cutoff.timestamp()],
        )?;

        Ok(())
    }
}
