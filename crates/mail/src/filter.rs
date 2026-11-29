//! Which messages a list shows: the selected scope plus the local search over cached metadata.

use crate::{Folder, MessageSummary};

/// What the sidebar selected. `AllInboxes` merges every account that has mail turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    AllInboxes,
    Inbox { account_id: String },
    Starred,
    Folder(Folder),
}

impl Scope {
    pub fn includes(&self, message: &MessageSummary) -> bool {
        match self {
            Self::AllInboxes => message.folder == Folder::Inbox,
            Self::Inbox { account_id } => {
                message.folder == Folder::Inbox && &message.account_id == account_id
            }
            Self::Starred => message.starred && message.folder != Folder::Trash,
            Self::Folder(folder) => message.folder == *folder,
        }
    }
}

/// Offline search over subject, sender and snippet. Every word must match somewhere, in any order.
pub fn matches_query(message: &MessageSummary, query: &str) -> bool {
    let haystack = format!(
        "{} {} {} {}",
        message.subject, message.from_name, message.from_address, message.snippet
    )
    .to_lowercase();

    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn message(account_id: &str, folder: Folder, subject: &str) -> MessageSummary {
        MessageSummary {
            message_key: format!("gmail:{account_id}:1"),
            account_id: account_id.into(),
            thread_id: "t".into(),
            from_name: "Rina Putri".into(),
            from_address: "rina@example.com".into(),
            subject: subject.into(),
            snippet: "see section 3".into(),
            received_at: Utc::now(),
            unread: true,
            starred: false,
            has_attachments: false,
            labels: Vec::new(),
            folder,
        }
    }

    #[test]
    fn all_inboxes_merges_accounts_but_one_inbox_does_not() {
        let work = message("work", Folder::Inbox, "Roadmap");
        let personal = message("personal", Folder::Inbox, "Futsal");
        let archived = message("work", Folder::Archive, "Old");
        let inbox = Scope::Inbox {
            account_id: "work".into(),
        };

        assert!(Scope::AllInboxes.includes(&work) && Scope::AllInboxes.includes(&personal));
        assert!(!Scope::AllInboxes.includes(&archived));
        assert!(inbox.includes(&work) && !inbox.includes(&personal));
    }

    #[test]
    fn search_needs_every_word_in_any_order() {
        let message = message("work", Folder::Inbox, "Q4 roadmap review");

        assert!(matches_query(&message, "roadmap rina"));
        assert!(matches_query(&message, "SECTION"));
        assert!(!matches_query(&message, "roadmap invoice"));
    }
}
