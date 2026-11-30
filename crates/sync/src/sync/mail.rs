//! Gmail sync: labels, a bounded first sync, then `history.list` from the stored `historyId`.
//!
//! A first sync (and every resync) lists a bounded recent slice of each folder and reads each
//! message's headers. The mailbox `historyId` is read before anything is listed, so what changes
//! during the sync is replayed by the first history read. An expired `historyId` (`404`) clears the
//! cursor and runs a full sync; the cached messages stay visible meanwhile. A failed read keeps
//! the cache and the cursor as they were and is returned as an error, never as an empty mailbox.
//! Bodies are not downloaded here: the reader fetches one on demand (`Syncer::mail_body`).

use super::Syncer;
use crate::{CachedMail, Error, Store};
use brief_google::{GmailMessage, LabelNames, MessageFilter, MessageRef};
use brief_mail::{Folder, MessageBody, MessageSummary};
use chrono::{DateTime, Duration, Utc};
use std::collections::HashSet;

mod send;

pub use send::{SendError, SendReceipt, SendRequest};

/// How far back mail is kept and synced.
pub const MAIL_WINDOW: Duration = Duration::days(90);
/// More changed messages than this in one history read are not worth reading one by one; a full
/// sync of the bounded window is cheaper.
const HISTORY_REFETCH_LIMIT: usize = 150;
/// A message counts as new mail when it arrived after the previous sync, with this much clock slack.
const ARRIVAL_SLACK: Duration = Duration::minutes(10);
const SEARCH_WINDOW: &str = "newer_than:90d";
/// Finished sends stay in the journal this long.
const FINISHED_SENDS: Duration = Duration::days(7);

/// One slice of the first sync. The limits keep it to roughly 180 header reads.
struct Slice {
    label_id: Option<&'static str>,
    query: &'static str,
    include_spam_trash: bool,
    limit: usize,
}

const FIRST_SYNC: [Slice; 6] = [
    Slice {
        label_id: Some("INBOX"),
        query: SEARCH_WINDOW,
        include_spam_trash: false,
        limit: 100,
    },
    Slice {
        label_id: Some("SENT"),
        query: SEARCH_WINDOW,
        include_spam_trash: false,
        limit: 25,
    },
    Slice {
        label_id: Some("DRAFT"),
        query: SEARCH_WINDOW,
        include_spam_trash: false,
        limit: 10,
    },
    Slice {
        label_id: Some("SPAM"),
        query: SEARCH_WINDOW,
        include_spam_trash: true,
        limit: 10,
    },
    Slice {
        label_id: Some("TRASH"),
        query: SEARCH_WINDOW,
        include_spam_trash: true,
        limit: 10,
    },
    Slice {
        label_id: None,
        query: "newer_than:90d -in:inbox -in:sent -in:drafts -in:spam -in:trash",
        include_spam_trash: false,
        limit: 25,
    },
];

/// What one account's mail sync changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailReport {
    /// Unread Inbox messages that arrived since the previous sync, newest first. Empty on the
    /// first sync of an account, so connecting never announces the whole mailbox.
    pub new_inbox: Vec<MessageSummary>,
    /// A full sync ran (first sync, expired history id or too many changes).
    pub full_sync: bool,
}

/// One account's result. An `Err` means the fetch failed and its cache was kept as it was.
pub struct MailOutcome {
    pub account_id: String,
    pub result: Result<MailReport, Error>,
}

impl Syncer {
    /// Syncs Gmail for every cached account `has_mail_grant` accepts; the others are skipped, so a
    /// calendar-only account never touches Gmail. One account failing never stops the others.
    pub fn sync_mail_all(
        &mut self,
        store: &mut Store,
        now: DateTime<Utc>,
        has_mail_grant: impl Fn(&str) -> bool,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Vec<MailOutcome>, Error> {
        let mut outcomes = Vec::new();
        for account in store.accounts()? {
            if !has_mail_grant(&account.account_id) {
                continue;
            }
            let result = self.sync_mail(store, now, &account.account_id, &refresh_token);
            tracing::info!(
                action = "sync_mail_account",
                account_id = %account.account_id,
                outcome = result.as_ref().map_or_else(|error| error.to_string(), |_| "ok".into())
            );
            outcomes.push(MailOutcome {
                account_id: account.account_id,
                result,
            });
        }
        store.prune_mail_before(now - MAIL_WINDOW)?;
        store.prune_sends_before(now - FINISHED_SENDS)?;

        Ok(outcomes)
    }

    /// One account: settles unknown sends, then reads history (or runs a full sync). A token that
    /// Google rejected or found lacking a permission is not kept for the next call.
    pub fn sync_mail(
        &mut self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<MailReport, Error> {
        let result = self.sync_mail_unchecked(store, now, account_id, refresh_token);
        if let Err(error) = &result {
            self.forget_token_after(account_id, error);
        }

        result
    }

    fn sync_mail_unchecked(
        &mut self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<MailReport, Error> {
        // Best effort: settling needs the network, and a failure here must not hide the sync.
        let _ = self.settle_sends(store, account_id, now, refresh_token);
        let access_token = self.access_token(account_id, refresh_token)?;
        let labels = self.google.gmail_labels(&access_token)?;
        store.replace_labels(account_id, &labels)?;
        let names = store.label_names(account_id)?;
        let cursor = store.mail_cursor(account_id)?;
        let known = store.mail_message_ids(account_id)?;
        let announce_after = cursor.synced_at.map(|at| at - ARRIVAL_SLACK);

        if let Some(history_id) = cursor.history_id.as_deref()
            && let Some(report) = self.sync_history(
                store,
                now,
                account_id,
                &access_token,
                history_id,
                &names,
                &known,
                announce_after,
            )?
        {
            return Ok(report);
        }

        self.sync_full(
            store,
            now,
            account_id,
            &access_token,
            &names,
            &known,
            announce_after,
        )
    }

    /// `Ok(None)` when a full sync is needed instead (expired id, too many changes).
    #[allow(clippy::too_many_arguments)]
    fn sync_history(
        &self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        access_token: &str,
        history_id: &str,
        names: &LabelNames,
        known: &HashSet<String>,
        announce_after: Option<DateTime<Utc>>,
    ) -> Result<Option<MailReport>, Error> {
        let changes = match self.google.gmail_history(access_token, history_id) {
            Ok(changes) => changes,
            Err(brief_google::Error::Gone) => {
                store.clear_mail_cursor(account_id)?;
                tracing::info!(action = "mail_history_expired");

                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        if changes.touched.len() > HISTORY_REFETCH_LIMIT {
            tracing::info!(action = "mail_history_too_large");

            return Ok(None);
        }

        let mut upserts = Vec::new();
        let mut deleted = changes.deleted;
        for message_id in &changes.touched {
            // A message that is gone by now (deleted after the label change) is a deletion.
            match self.google.gmail_message(access_token, message_id)? {
                Some(message) => upserts.push(CachedMail::from_gmail(&message, account_id, names)),
                None => deleted.push(message_id.clone()),
            }
        }
        store.store_mail_history(account_id, &upserts, &deleted, &changes.history_id, now)?;

        Ok(Some(MailReport {
            new_inbox: arrivals(&upserts, known, announce_after),
            full_sync: false,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_full(
        &self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        access_token: &str,
        names: &LabelNames,
        known: &HashSet<String>,
        announce_after: Option<DateTime<Utc>>,
    ) -> Result<MailReport, Error> {
        // Before listing anything, so changes made during this sync are replayed next time.
        let baseline = self.google.gmail_profile(access_token)?;

        let mut references: Vec<MessageRef> = Vec::new();
        let mut seen = HashSet::new();
        for slice in &FIRST_SYNC {
            let filter = MessageFilter {
                label_id: slice.label_id.map(str::to_owned),
                query: Some(slice.query.to_owned()),
                include_spam_trash: slice.include_spam_trash,
            };
            for reference in self.google.gmail_list(access_token, &filter, slice.limit)? {
                if seen.insert(reference.message_id.clone()) {
                    references.push(reference);
                }
            }
        }

        let mut messages: Vec<GmailMessage> = Vec::new();
        for reference in &references {
            messages.extend(
                self.google
                    .gmail_message(access_token, &reference.message_id)?,
            );
        }
        let cached: Vec<CachedMail> = messages
            .iter()
            .map(|message| CachedMail::from_gmail(message, account_id, names))
            .collect();
        store.store_mail_full_sync(account_id, &cached, &baseline.history_id, now)?;

        Ok(MailReport {
            new_inbox: arrivals(&cached, known, announce_after),
            full_sync: true,
        })
    }

    /// The reader content of a message: from the cache when it was fetched before, otherwise one
    /// `messages.get` (full format) which is then cached. `Ok(None)` when Gmail no longer has it.
    pub fn mail_body(
        &mut self,
        store: &mut Store,
        account_id: &str,
        message_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<Option<MessageBody>, Error> {
        if let Some(body) = store.mail_body(account_id, message_id)? {
            return Ok(Some(body));
        }
        let access_token = self.access_token(account_id, refresh_token)?;
        let fetched = self
            .google
            .gmail_full_message(&access_token, message_id)
            .map_err(Error::from);
        if let Err(error) = &fetched {
            self.forget_token_after(account_id, error);
        }
        let Some((_, body)) = fetched? else {
            return Ok(None);
        };
        store.store_mail_body(account_id, message_id, &body)?;

        store.mail_body(account_id, message_id)
    }
}

/// Unread Inbox messages that were not cached before and arrived after the previous sync.
fn arrivals(
    stored: &[CachedMail],
    known: &HashSet<String>,
    announce_after: Option<DateTime<Utc>>,
) -> Vec<MessageSummary> {
    let Some(after) = announce_after else {
        return Vec::new();
    };
    let mut fresh: Vec<MessageSummary> = stored
        .iter()
        .filter(|mail| {
            !known.contains(mail.message_id())
                && mail.summary.folder == Folder::Inbox
                && mail.summary.unread
                && mail.summary.received_at > after
        })
        .map(|mail| mail.summary.clone())
        .collect();
    fresh.sort_by_key(|summary| std::cmp::Reverse(summary.received_at));

    fresh
}

#[cfg(test)]
mod tests;
