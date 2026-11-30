//! Sending and drafts. A send is journaled by `operation_id` before it is attempted, so a repeated
//! id answers from the journal instead of sending again. When the outcome is unknown (timeout,
//! `5xx`, unreadable answer, crash) the message may have been sent: the journal stays open, the
//! next sync (or a repeat of the same id) looks for it in Sent by its `X-Brief-Operation` marker,
//! and nothing is ever resent automatically. A deliberate second attempt is a new `operation_id`.

use crate::{Error, SendRecord, SendState, Store, sync::Syncer};
use brief_google::GmailMessage;
use brief_mail::{ComposeDraft, ComposeError, Mailbox, OutgoingMessage, ReplyTo};
use brief_model::mail_message_key;
use chrono::{DateTime, Duration, Utc};
use std::fmt;

/// How early the Sent lookup starts relative to the journaled send, for clock differences.
const LOOKUP_SLACK: Duration = Duration::minutes(5);
/// An open send that is still not in Sent after this long is `Unconfirmed`.
const UNCONFIRMED_AFTER: Duration = Duration::days(3);

pub struct SendRequest {
    pub account_id: String,
    /// Chosen by the caller and kept for retries of the same attempt.
    pub operation_id: String,
    pub draft: ComposeDraft,
    /// `gmail:<account_id>:<message_id>` of the cached message being answered, for threading.
    pub reply_to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendReceipt {
    /// `gmail:<account_id>:<message_id>` of the sent message; it appears in the cache at the next sync.
    pub message_key: String,
    pub thread_id: String,
}

/// Why a send did not complete. Messages never contain addresses or message text.
#[derive(Debug)]
pub enum SendError {
    /// No recipient, or neither a subject nor a body.
    Empty,
    /// The message cannot be built (bad address, header injection attempt, too large). Nothing was
    /// recorded and nothing was sent.
    Invalid(ComposeError),
    /// The message being answered is not in the cache of this account.
    ReplyTargetMissing,
    /// Certain failure: Google rejected it or it never left. Nothing was sent.
    Failed(Error),
    /// The message may have been sent. Do not retry with the same id; check Sent.
    Unknown,
    /// A repeat of an operation that already failed. Start a new attempt with a new id.
    NotApplied,
}

impl fmt::Display for SendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("Add a recipient and a subject or a message."),
            Self::Invalid(error) => formatter.write_str(match error {
                ComposeError::NoRecipient => "Add at least one recipient.",
                ComposeError::TooManyRecipients => "Too many recipients.",
                ComposeError::InvalidAddress => "One of the addresses is not valid.",
                ComposeError::InvalidText => "The subject or a name contains a line break.",
                ComposeError::InvalidMessageId => "The message identifier is not valid.",
                ComposeError::TooLarge => "The message is too large to send.",
            }),
            Self::ReplyTargetMissing => {
                formatter.write_str("The message you are answering is no longer available.")
            }
            Self::Failed(error) => error.fmt(formatter),
            Self::Unknown => formatter.write_str(
                "The message may have been sent. Check your Sent folder before sending again.",
            ),
            Self::NotApplied => {
                formatter.write_str("That send already failed. Send again to retry.")
            }
        }
    }
}

impl std::error::Error for SendError {}

impl From<Error> for SendError {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

fn is_unknown_outcome(error: &brief_google::Error) -> bool {
    matches!(
        error,
        brief_google::Error::Unreachable
            | brief_google::Error::ServerUnavailable
            | brief_google::Error::InvalidResponse
    )
}

impl Syncer {
    /// Builds, journals and sends one message for the account.
    pub fn send_mail(
        &mut self,
        store: &mut Store,
        request: &SendRequest,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<SendReceipt, SendError> {
        if let Some(record) = store.send_record(&request.operation_id)? {
            return self.resume_send(store, &record, now, refresh_token);
        }
        if !request.draft.can_send() {
            return Err(SendError::Empty);
        }

        let (outgoing, thread_id) = build_message(store, request, now)?;
        let raw = outgoing.to_rfc5322().map_err(SendError::Invalid)?;
        let record = store.begin_send(&SendRecord {
            operation_id: request.operation_id.clone(),
            account_id: request.account_id.clone(),
            rfc_message_id: outgoing.message_id.clone(),
            thread_id: thread_id.clone().unwrap_or_default(),
            state: SendState::Pending,
            message_id: String::new(),
            created_at: now,
            issued: false,
        })?;

        // Until the request is made, a failure is certain: nothing was sent.
        let access_token = match self.access_token(&request.account_id, refresh_token) {
            Ok(token) => token,
            Err(error) => {
                store.finish_send(&record.operation_id, SendState::Failed, "", "")?;

                return Err(error.into());
            }
        };
        if let Err(error) = store.mark_send_issued(&record.operation_id) {
            // Not recorded as issued, so it is not issued: nothing was sent.
            let _ = store.finish_send(&record.operation_id, SendState::Failed, "", "");

            return Err(error.into());
        }

        let sent = self
            .google
            .gmail_send(&access_token, &raw, thread_id.as_deref());

        // From here the request was made. Whatever the answer, a failure to write it down leaves
        // the journal behind the truth, so the caller is told "unknown", never "failed": a message
        // that may have been sent must not be offered for a fresh send as if it had not been.
        let finished = match &sent {
            Ok(accepted) => store.finish_send(
                &record.operation_id,
                SendState::Applied,
                &accepted.message_id,
                &accepted.thread_id,
            ),
            Err(error) if is_unknown_outcome(error) => {
                store.finish_send(&record.operation_id, SendState::Uncertain, "", "")
            }
            Err(_) => store.finish_send(&record.operation_id, SendState::Failed, "", ""),
        };
        if finished.is_err() {
            tracing::warn!(action = "mail_send_journal_failed", operation_id = %record.operation_id);

            return Err(SendError::Unknown);
        }

        match sent {
            Ok(accepted) => {
                tracing::info!(action = "mail_sent", operation_id = %record.operation_id);

                Ok(SendReceipt {
                    message_key: mail_message_key(&request.account_id, &accepted.message_id),
                    thread_id: accepted.thread_id,
                })
            }
            Err(error) if is_unknown_outcome(&error) => {
                tracing::warn!(action = "mail_send_uncertain", operation_id = %record.operation_id);

                Err(SendError::Unknown)
            }
            Err(error) => {
                let error = Error::Google(error);
                self.forget_token_after(&request.account_id, &error);

                Err(error.into())
            }
        }
    }

    /// Saves the message as a Gmail draft and returns the draft id. A retry after an unknown
    /// outcome can leave two drafts; a draft is never sent.
    pub fn save_mail_draft(
        &mut self,
        store: &mut Store,
        request: &SendRequest,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<String, SendError> {
        let (outgoing, thread_id) = build_message(store, request, now)?;
        let raw = outgoing.to_rfc5322().map_err(SendError::Invalid)?;
        let access_token = self.access_token(&request.account_id, refresh_token)?;

        self.google
            .gmail_create_draft(&access_token, &raw, thread_id.as_deref())
            .map_err(|error| Error::Google(error).into())
    }

    /// A repeated `operation_id`: answer from the journal and settle what is still open.
    fn resume_send(
        &mut self,
        store: &mut Store,
        record: &SendRecord,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<SendReceipt, SendError> {
        let state = match record.state {
            SendState::Pending | SendState::Uncertain => {
                self.settle_send(store, record, now, refresh_token)?
            }
            settled => settled,
        };
        let settled = store
            .send_record(&record.operation_id)?
            .unwrap_or_else(|| record.clone());

        match state {
            SendState::Applied => Ok(SendReceipt {
                message_key: mail_message_key(&settled.account_id, &settled.message_id),
                thread_id: settled.thread_id,
            }),
            SendState::Failed => Err(SendError::NotApplied),
            _ => Err(SendError::Unknown),
        }
    }

    /// Settles every open send of `account_id`; one that cannot be settled now stays open.
    pub(super) fn settle_sends(
        &mut self,
        store: &mut Store,
        account_id: &str,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<(), Error> {
        for record in store.open_sends(account_id)? {
            let _ = self.settle_send(store, &record, now, refresh_token);
        }

        Ok(())
    }

    /// Decides what an open send turned into.
    ///
    /// - Never issued (the app stopped before the request): it was not sent; `Failed`, no lookup.
    /// - Found in Sent by its marker or `Message-ID`: `Applied`.
    /// - Not found: it stays open until `UNCONFIRMED_AFTER` has passed, then `Unconfirmed`: the
    ///   lookup stops and the message is still never resent.
    fn settle_send(
        &mut self,
        store: &mut Store,
        record: &SendRecord,
        now: DateTime<Utc>,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<SendState, SendError> {
        if !record.issued && record.state == SendState::Pending {
            store.finish_send(&record.operation_id, SendState::Failed, "", "")?;

            return Ok(SendState::Failed);
        }
        let access_token = self
            .access_token(&record.account_id, refresh_token)
            .map_err(|_| SendError::Unknown)?;
        let recent = self
            .google
            .gmail_recent_sent(&access_token, record.created_at - LOOKUP_SLACK)
            .map_err(|_| SendError::Unknown)?;
        let found: Option<&GmailMessage> = recent.iter().find(|message| {
            message.operation_marker == record.operation_id
                || (!record.rfc_message_id.is_empty()
                    && message.rfc_message_id == record.rfc_message_id)
        });

        if let Some(message) = found {
            store.finish_send(
                &record.operation_id,
                SendState::Applied,
                &message.message_id,
                &message.thread_id,
            )?;

            return Ok(SendState::Applied);
        }
        if now - record.created_at > UNCONFIRMED_AFTER {
            store.finish_send(&record.operation_id, SendState::Unconfirmed, "", "")?;

            return Ok(SendState::Unconfirmed);
        }

        Ok(SendState::Uncertain)
    }
}

/// The message to send and the thread it belongs to, from the cached original when answering.
fn build_message(
    store: &Store,
    request: &SendRequest,
    now: DateTime<Utc>,
) -> Result<(OutgoingMessage, Option<String>), SendError> {
    let account = store
        .accounts()?
        .into_iter()
        .find(|account| account.account_id == request.account_id)
        .ok_or(SendError::Failed(Error::Vault))?;
    let (reply, thread_id) = match &request.reply_to {
        Some(message_key) => {
            let prefix = format!("gmail:{}:", request.account_id);
            let message_id = message_key
                .strip_prefix(&prefix)
                .ok_or(SendError::ReplyTargetMissing)?;
            let original = store
                .mail_message(&request.account_id, message_id)?
                .ok_or(SendError::ReplyTargetMissing)?;

            (
                Some(ReplyTo {
                    message_id: original.rfc_message_id,
                    references: original.references,
                }),
                Some(original.summary.thread_id).filter(|id| !id.is_empty()),
            )
        }
        None => (None, None),
    };
    let message_id = format!("<{}@brief.local>", uuid::Uuid::new_v4().simple());
    let outgoing = OutgoingMessage::from_draft(
        &request.draft,
        Mailbox {
            name: account.name,
            address: account.email,
        },
        message_id,
        now,
        reply,
        Some(request.operation_id.clone()),
    );

    Ok((outgoing, thread_id))
}
