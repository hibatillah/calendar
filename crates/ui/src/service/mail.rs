//! Mail on the sync thread: what the UI sees of Gmail (account states, cached messages), the events
//! it receives (a body loaded, a send finished, new Inbox mail) and the jobs the sync thread runs
//! for it. The sync thread owns the HTTP client and the access tokens, so every Gmail call, a body
//! fetch and a send included, runs there and never on the UI thread.

use super::{Inner, Update, refresh_token};
use brief_google::gmail_granted;
use brief_mail::{MessageBody, MessageSummary};
use brief_platform::vault::Vault;
use brief_sync::{Error, SendError, SendReceipt, SendRequest, Store, Syncer};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

/// How many new messages a notification lists; `NewMail::count` has the full number.
const NOTIFIED_MESSAGES: usize = 3;

/// Where one account stands with Gmail. Calendar state is separate: a calendar-only account is
/// `NotGranted` and keeps working.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MailAccountState {
    /// The stored grant has no Gmail scope: offer "Add Gmail access" (`Handle::connect_mail`).
    #[default]
    NotGranted,
    /// Gmail access works. `MailAccountStatus::last_synced` says how fresh the cache is.
    Ready,
    /// Google rejected the token or the Gmail permission (revoked, expired, scope missing): the
    /// cached mail stays visible and the account must be reconnected.
    NeedsReconnect,
    /// The last sync failed for another reason (offline, Google unavailable). Cached mail stays.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAccountStatus {
    pub account_id: String,
    pub state: MailAccountState,
    /// When Gmail was last read successfully for this account.
    pub last_synced: Option<DateTime<Utc>>,
}

/// The cached mailbox as the views see it, rebuilt with every snapshot.
#[derive(Clone, Default)]
pub struct MailSnapshot {
    pub accounts: Vec<MailAccountStatus>,
    /// Messages of accounts that have the Gmail grant, newest first, within the 90-day window.
    pub messages: Vec<MessageSummary>,
}

impl MailSnapshot {
    pub fn status(&self, account_id: &str) -> Option<&MailAccountStatus> {
        self.accounts
            .iter()
            .find(|status| status.account_id == account_id)
    }
}

/// Why an account's last mail sync failed, kept until its next success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MailFailure {
    NeedsReconnect,
    Message(String),
}

impl MailFailure {
    fn from_error(error: &Error) -> Self {
        use brief_google::Error as Google;

        match error {
            Error::Google(
                Google::Unauthorized
                | Google::TokenRejected
                | Google::InsufficientPermissions
                | Google::MissingRefreshToken,
            )
            | Error::Vault => Self::NeedsReconnect,
            other => Self::Message(other.to_string()),
        }
    }
}

/// One line of a new-mail notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMailItem {
    pub message_key: String,
    /// The sender's name, or the address when there is no name.
    pub from: String,
    pub subject: String,
    pub snippet: String,
}

/// Unread Inbox mail that arrived since the previous sync of one account. Never sent for the first
/// sync of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMail {
    pub account_id: String,
    pub account_email: String,
    /// How many messages arrived.
    pub count: usize,
    /// The newest few, for the notification text.
    pub messages: Vec<NewMailItem>,
}

pub struct SendOutcome {
    pub operation_id: String,
    pub outcome: Result<SendReceipt, SendError>,
}

/// What the views take from `Model::mail_events`.
pub enum MailEvent {
    /// Answer to `Handle::load_message_body`. `Ok(None)`: Gmail no longer has the message.
    Body {
        message_key: String,
        result: Result<Option<MessageBody>, String>,
    },
    /// Answer to `Handle::send_mail`, matched by `operation_id`. `SendError::Unknown` means the
    /// message may have been sent: do not send again with the same id.
    Sent(SendOutcome),
    /// Answer to `Handle::save_mail_draft`: the Gmail draft id.
    DraftSaved {
        operation_id: String,
        result: Result<String, String>,
    },
    /// New Inbox mail: show a toast and update the unread dot.
    NewInbox(NewMail),
}

/// Mail work queued for the sync thread.
pub(super) enum MailJob {
    Body {
        account_id: String,
        message_id: String,
    },
    Send(SendRequest),
    Draft(SendRequest),
}

impl Inner {
    /// Reads Gmail for every account with the grant and announces new Inbox mail.
    pub(super) fn sync_mail(
        &self,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
        now: DateTime<Utc>,
    ) {
        let granted = |account_id: &str| {
            vault
                .load(account_id)
                .ok()
                .flatten()
                .is_some_and(|secret| gmail_granted(&secret.scope))
        };
        let outcomes = match syncer.sync_mail_all(store, now, granted, refresh_token(vault)) {
            Ok(outcomes) => outcomes,
            Err(error) => return self.send(Update::Error(error.to_string())),
        };
        let emails: HashMap<String, String> = store
            .accounts()
            .unwrap_or_default()
            .into_iter()
            .map(|account| (account.account_id, account.email))
            .collect();

        let mut announcements = Vec::new();
        {
            let mut failures = self.mail_errors.lock().unwrap();
            failures.retain(|account_id, _| outcomes.iter().any(|o| &o.account_id == account_id));
            for outcome in outcomes {
                match outcome.result {
                    Ok(report) => {
                        failures.remove(&outcome.account_id);
                        if !report.new_inbox.is_empty() {
                            announcements.push(new_mail(
                                &outcome.account_id,
                                emails.get(&outcome.account_id).cloned().unwrap_or_default(),
                                &report.new_inbox,
                            ));
                        }
                    }
                    Err(error) => {
                        failures.insert(outcome.account_id, MailFailure::from_error(&error));
                    }
                }
            }
        }
        for announcement in announcements {
            self.send(Update::Mail(MailEvent::NewInbox(announcement)));
        }
    }

    /// Runs one queued mail job and reports its result as a [`MailEvent`].
    pub(super) fn run_mail_job(
        &self,
        job: MailJob,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
    ) {
        let token = refresh_token(vault);
        let event = match job {
            MailJob::Body {
                account_id,
                message_id,
            } => MailEvent::Body {
                message_key: brief_model::mail_message_key(&account_id, &message_id),
                result: syncer
                    .mail_body(store, &account_id, &message_id, &token)
                    .map_err(|error| error.to_string()),
            },
            MailJob::Send(request) => MailEvent::Sent(SendOutcome {
                outcome: syncer.send_mail(store, &request, Utc::now(), &token),
                operation_id: request.operation_id,
            }),
            MailJob::Draft(request) => MailEvent::DraftSaved {
                result: syncer
                    .save_mail_draft(store, &request, Utc::now(), &token)
                    .map_err(|error| error.to_string()),
                operation_id: request.operation_id,
            },
        };
        self.send(Update::Mail(event));
    }

    /// No OAuth client is saved, so no Gmail call can run: answer the job instead of leaving it
    /// pending.
    pub(super) fn reject_mail_job(&self, job: MailJob) {
        let message = Error::Vault.to_string();
        let event = match job {
            MailJob::Body {
                account_id,
                message_id,
            } => MailEvent::Body {
                message_key: brief_model::mail_message_key(&account_id, &message_id),
                result: Err(message),
            },
            MailJob::Send(request) => MailEvent::Sent(SendOutcome {
                operation_id: request.operation_id,
                outcome: Err(SendError::Failed(Error::Vault)),
            }),
            MailJob::Draft(request) => MailEvent::DraftSaved {
                operation_id: request.operation_id,
                result: Err(message),
            },
        };
        self.send(Update::Mail(event));
    }
}

fn new_mail(account_id: &str, account_email: String, arrived: &[MessageSummary]) -> NewMail {
    NewMail {
        account_id: account_id.to_owned(),
        account_email,
        count: arrived.len(),
        messages: arrived
            .iter()
            .take(NOTIFIED_MESSAGES)
            .map(|message| NewMailItem {
                message_key: message.message_key.clone(),
                from: if message.from_name.trim().is_empty() {
                    message.from_address.clone()
                } else {
                    message.from_name.clone()
                },
                subject: message.subject.clone(),
                snippet: message.snippet.clone(),
            })
            .collect(),
    }
}
