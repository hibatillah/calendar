//! The Gmail calls themselves. Every method fails as a whole: a failed page, a missing field or an
//! unreadable answer is an `Err`, never an empty list.

use super::{
    GmailBody, GmailLabel, GmailMessage, MailboxProfile, MessageRef, Sent, mapping::RawMessage,
};
use crate::{
    Error, Google,
    api::{bearer, segment},
    parse,
};
use base64::{Engine, engine::general_purpose::URL_SAFE};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

/// Only what a list row and a notification need; the body is read separately with the full format.
const METADATA_FIELDS: &str =
    "id,threadId,labelIds,snippet,historyId,internalDate,payload(mimeType,headers)";
const METADATA_HEADERS: [&str; 8] = [
    "From",
    "To",
    "Cc",
    "Subject",
    "Date",
    "Message-ID",
    "References",
    "X-Brief-Operation",
];
/// How many recently sent messages are read to find one send again.
const SENT_LOOKBACK: usize = 20;
const LIST_PAGE_SIZE: usize = 100;
const HISTORY_PAGE_SIZE: &str = "500";

/// Which messages `messages.list` returns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MessageFilter {
    pub label_id: Option<String>,
    /// Gmail search syntax, for example `newer_than:90d`.
    pub query: Option<String>,
    /// Spam and Trash are left out of a list unless this is set.
    pub include_spam_trash: bool,
}

/// Message ids a history walk touched, newest state last-write-wins per id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryChanges {
    /// Added or relabelled: read them again.
    pub touched: Vec<String>,
    pub deleted: Vec<String>,
    /// The mailbox's current history id: the cursor for the next call.
    pub history_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileResponse {
    history_id: String,
}

#[derive(Deserialize)]
struct LabelsResponse {
    #[serde(default)]
    labels: Vec<RawLabel>,
}

#[derive(Deserialize)]
struct RawLabel {
    id: String,
    name: String,
    #[serde(default, rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListResponse {
    #[serde(default)]
    messages: Vec<RawRef>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRef {
    id: String,
    #[serde(default)]
    thread_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryResponse {
    #[serde(default)]
    history: Vec<HistoryRecord>,
    next_page_token: Option<String>,
    history_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryRecord {
    #[serde(default)]
    messages_added: Vec<HistoryEntry>,
    #[serde(default)]
    messages_deleted: Vec<HistoryEntry>,
    #[serde(default)]
    labels_added: Vec<HistoryEntry>,
    #[serde(default)]
    labels_removed: Vec<HistoryEntry>,
}

#[derive(Deserialize)]
struct HistoryEntry {
    message: RawRef,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendResponse {
    id: String,
    #[serde(default)]
    thread_id: String,
}

#[derive(Deserialize)]
struct AttachmentResponse {
    #[serde(default)]
    data: String,
}

#[derive(Deserialize)]
struct DraftResponse {
    id: String,
}

impl Google {
    fn gmail_url(&self, path: &str) -> String {
        format!("{}/users/me/{path}", self.endpoints.gmail)
    }

    fn gmail_get<T: serde::de::DeserializeOwned>(
        &self,
        access_token: &str,
        path: &str,
        query: Vec<(&str, &str)>,
    ) -> Result<T, Error> {
        parse(
            self.agent
                .get(&self.gmail_url(path))
                .header("Authorization", bearer(access_token))
                .query_pairs(query)
                .call(),
        )
    }

    /// The mailbox's current `historyId`. Read it before a first sync lists anything, so changes
    /// that happen during the sync are replayed by the first history walk instead of lost.
    pub fn gmail_profile(&self, access_token: &str) -> Result<MailboxProfile, Error> {
        let profile: ProfileResponse = self.gmail_get(access_token, "profile", Vec::new())?;

        Ok(MailboxProfile {
            history_id: profile.history_id,
        })
    }

    pub fn gmail_labels(&self, access_token: &str) -> Result<Vec<GmailLabel>, Error> {
        let response: LabelsResponse = self.gmail_get(access_token, "labels", Vec::new())?;

        Ok(response
            .labels
            .into_iter()
            .map(|label| GmailLabel {
                system: label.kind == "system",
                id: label.id,
                name: label.name,
            })
            .collect())
    }

    /// Up to `limit` message ids, newest first, following `nextPageToken`.
    pub fn gmail_list(
        &self,
        access_token: &str,
        filter: &MessageFilter,
        limit: usize,
    ) -> Result<Vec<MessageRef>, Error> {
        let mut found = Vec::new();
        let mut page_token: Option<String> = None;

        while found.len() < limit {
            let page_size = (limit - found.len()).min(LIST_PAGE_SIZE).to_string();
            let mut query = vec![("maxResults", page_size.as_str())];
            if let Some(label_id) = &filter.label_id {
                query.push(("labelIds", label_id));
            }
            if let Some(text) = &filter.query {
                query.push(("q", text));
            }
            if filter.include_spam_trash {
                query.push(("includeSpamTrash", "true"));
            }
            if let Some(token) = &page_token {
                query.push(("pageToken", token));
            }
            let page: ListResponse = self.gmail_get(access_token, "messages", query)?;
            found.extend(page.messages.into_iter().map(|reference| MessageRef {
                message_id: reference.id,
                thread_id: reference.thread_id,
            }));

            match page.next_page_token {
                Some(next) if page_token.as_ref() != Some(&next) => page_token = Some(next),
                Some(_) => return Err(Error::InvalidResponse),
                None => break,
            }
        }
        found.truncate(limit);

        Ok(found)
    }

    /// Headers, labels and snippet of one message. `None` when Gmail no longer has it.
    pub fn gmail_message(
        &self,
        access_token: &str,
        message_id: &str,
    ) -> Result<Option<GmailMessage>, Error> {
        let mut query = vec![("format", "metadata"), ("fields", METADATA_FIELDS)];
        query.extend(METADATA_HEADERS.map(|header| ("metadataHeaders", header)));
        let raw = self.gmail_get::<RawMessage>(
            access_token,
            &format!("messages/{}", segment(message_id)),
            query,
        );

        match raw {
            Err(Error::NotFound) => Ok(None),
            other => other?.into_message().map(Some),
        }
    }

    /// The summary and the reader content of one message. `None` when Gmail no longer has it.
    pub fn gmail_full_message(
        &self,
        access_token: &str,
        message_id: &str,
    ) -> Result<Option<(GmailMessage, GmailBody)>, Error> {
        let raw = self.gmail_get::<RawMessage>(
            access_token,
            &format!("messages/{}", segment(message_id)),
            vec![("format", "full")],
        );

        let mut raw = match raw {
            Err(Error::NotFound) => return Ok(None),
            other => other?,
        };
        // A large text part comes as an attachment id with no inline data: fetch it, because an
        // empty reader is not the message. A failed fetch fails the whole read.
        for attachment_id in raw.missing_text_parts() {
            let part: AttachmentResponse = self.gmail_get(
                access_token,
                &format!(
                    "messages/{}/attachments/{}",
                    segment(message_id),
                    segment(&attachment_id)
                ),
                Vec::new(),
            )?;
            raw.set_text_part(&attachment_id, &part.data);
        }
        let body = raw.body();

        raw.into_message().map(|message| Some((message, body)))
    }

    /// Changes since `start_history_id`. A `404` means the id is too old (Gmail keeps about a
    /// week): that is [`Error::Gone`], and the caller starts over with a full sync.
    pub fn gmail_history(
        &self,
        access_token: &str,
        start_history_id: &str,
    ) -> Result<HistoryChanges, Error> {
        let mut states: BTreeMap<String, bool> = BTreeMap::new();
        let mut latest = start_history_id.to_owned();
        let mut page_token: Option<String> = None;

        loop {
            let mut query = vec![
                ("startHistoryId", start_history_id),
                ("maxResults", HISTORY_PAGE_SIZE),
                ("historyTypes", "messageAdded"),
                ("historyTypes", "messageDeleted"),
                ("historyTypes", "labelAdded"),
                ("historyTypes", "labelRemoved"),
            ];
            if let Some(token) = &page_token {
                query.push(("pageToken", token));
            }
            let page = match self.gmail_get::<HistoryResponse>(access_token, "history", query) {
                Err(Error::NotFound) => return Err(Error::Gone),
                other => other?,
            };

            // Records come oldest first, so the last entry for an id is its current state.
            for record in page.history {
                for entry in record.messages_added.into_iter().chain(record.labels_added) {
                    states.insert(entry.message.id, false);
                }
                for entry in record.labels_removed {
                    states.insert(entry.message.id, false);
                }
                for entry in record.messages_deleted {
                    states.insert(entry.message.id, true);
                }
            }
            if let Some(history_id) = page.history_id {
                latest = history_id;
            }

            match page.next_page_token {
                Some(next) if page_token.as_ref() != Some(&next) => page_token = Some(next),
                Some(_) => return Err(Error::InvalidResponse),
                None => break,
            }
        }

        let (deleted, touched): (Vec<_>, Vec<_>) =
            states.into_iter().partition(|(_, is_deleted)| *is_deleted);

        Ok(HistoryChanges {
            touched: touched.into_iter().map(|(id, _)| id).collect(),
            deleted: deleted.into_iter().map(|(id, _)| id).collect(),
            history_id: latest,
        })
    }

    /// Sends an RFC 5322 message. `thread_id` keeps an answer in its conversation; Gmail also needs
    /// matching `References` and `Subject` headers, which the message builder provides. An error
    /// of `Unreachable`, `ServerUnavailable` or `InvalidResponse` leaves the outcome unknown.
    pub fn gmail_send(
        &self,
        access_token: &str,
        raw_message: &str,
        thread_id: Option<&str>,
    ) -> Result<Sent, Error> {
        let mut body = json!({"raw": URL_SAFE.encode(raw_message.as_bytes())});
        if let Some(thread_id) = thread_id.filter(|id| !id.is_empty()) {
            body["threadId"] = json!(thread_id);
        }
        let sent: SendResponse = parse(
            self.agent
                .post(&self.gmail_url("messages/send"))
                .header("Authorization", bearer(access_token))
                .send_json(&body),
        )?;

        Ok(Sent {
            message_id: sent.id,
            thread_id: sent.thread_id,
        })
    }

    /// Saves an RFC 5322 message as a Gmail draft and returns the draft id.
    pub fn gmail_create_draft(
        &self,
        access_token: &str,
        raw_message: &str,
        thread_id: Option<&str>,
    ) -> Result<String, Error> {
        let mut message = json!({"raw": URL_SAFE.encode(raw_message.as_bytes())});
        if let Some(thread_id) = thread_id.filter(|id| !id.is_empty()) {
            message["threadId"] = json!(thread_id);
        }
        let draft: DraftResponse = parse(
            self.agent
                .post(&self.gmail_url("drafts"))
                .header("Authorization", bearer(access_token))
                .send_json(json!({"message": message})),
        )?;

        Ok(draft.id)
    }

    /// The messages in Sent since `after` (newest first, at most [`SENT_LOOKBACK`]), as headers
    /// and labels. An unknown send is settled by finding its `X-Brief-Operation` marker or its
    /// `Message-ID` here; Gmail may replace the `Message-ID` of an API send, so the marker is the
    /// reliable key.
    pub fn gmail_recent_sent(
        &self,
        access_token: &str,
        after: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<GmailMessage>, Error> {
        let filter = MessageFilter {
            label_id: Some("SENT".into()),
            query: Some(format!("after:{}", after.timestamp())),
            include_spam_trash: false,
        };
        let mut found = Vec::new();
        for reference in self.gmail_list(access_token, &filter, SENT_LOOKBACK)? {
            found.extend(self.gmail_message(access_token, &reference.message_id)?);
        }

        Ok(found)
    }
}
