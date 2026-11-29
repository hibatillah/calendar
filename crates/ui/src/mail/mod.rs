//! Mail view state: which messages the list holds, the scope and search, the open message and the
//! compose form. Where messages come from is a `MailSource`; this build ships an empty source and
//! the demo source, because Gmail sync is a later milestone.

use crate::service::Snapshot;
use brief_mail::{ComposeDraft, Folder, MessageBody, MessageSummary, Scope, matches_query};
use chrono::{DateTime, Utc};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{prelude::*, *};

/// Supplies messages to the mail view. A Gmail-backed source replaces these without any change to
/// the screens.
pub trait MailSource {
    fn messages(&self, now: DateTime<Utc>) -> Vec<MessageSummary>;
    fn body(&self, summary: &MessageSummary) -> MessageBody;
    /// Shown in the list area when there is nothing to list and the source says why.
    fn status(&self) -> Option<&'static str>;
}

/// Mail is not wired to Gmail in this build: no messages and an honest status line.
pub struct EmptySource;

impl MailSource for EmptySource {
    fn messages(&self, _: DateTime<Utc>) -> Vec<MessageSummary> {
        Vec::new()
    }

    fn body(&self, summary: &MessageSummary) -> MessageBody {
        MessageBody {
            message_key: summary.message_key.clone(),
            to: String::new(),
            cc: String::new(),
            blocks: Vec::new(),
            attachments: Vec::new(),
        }
    }

    fn status(&self) -> Option<&'static str> {
        Some(
            "Gmail sync is not part of this build yet. Start with --demo to look at the Mail screens with sample data.",
        )
    }
}

/// Sample inbox from `demo.rs`, kept in memory only.
pub struct DemoSource;

impl MailSource for DemoSource {
    fn messages(&self, now: DateTime<Utc>) -> Vec<MessageSummary> {
        crate::demo::messages(now)
    }

    fn body(&self, summary: &MessageSummary) -> MessageBody {
        crate::demo::body(summary)
    }

    fn status(&self) -> Option<&'static str> {
        None
    }
}

/// The parts of an account Mail needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAccount {
    pub account_id: String,
    pub email: String,
    pub color: u32,
    /// Gmail is allowed and turned on for this account.
    pub active: bool,
    pub needs_reconnect: bool,
}

/// Compose form inputs; `ComposeDraft` is built from them on demand.
pub struct Compose {
    pub from_account_id: String,
    pub to: Entity<InputState>,
    pub cc: Entity<InputState>,
    pub subject: Entity<InputState>,
    pub body: Entity<TextareaState>,
    pub show_cc: bool,
    /// Why the last Send or Discard did nothing, shown inside the form.
    pub notice: Option<String>,
}

pub struct MailState {
    source: Box<dyn MailSource>,
    pub messages: Vec<MessageSummary>,
    pub scope: Scope,
    pub search: Entity<InputState>,
    pub selected: Option<String>,
    pub body: Option<MessageBody>,
    pub accounts: Vec<MailAccount>,
    pub compose: Option<Compose>,
}

impl MailState {
    pub fn new<T: 'static>(window: &mut Window, context: &mut Context<T>) -> Self {
        let search =
            context.new(|context| InputState::new(window, context).placeholder("Search mail"));
        context
            .observe(&search, |_, _, context| context.notify())
            .detach();

        Self {
            source: Box::new(EmptySource),
            messages: Vec::new(),
            scope: Scope::AllInboxes,
            search,
            selected: None,
            body: None,
            accounts: Vec::new(),
            compose: None,
        }
    }

    pub fn use_demo(&mut self, now: DateTime<Utc>) {
        self.source = Box::new(DemoSource);
        self.messages = self.source.messages(now);
        self.selected = None;
        self.body = None;
    }

    pub fn status(&self) -> Option<&'static str> {
        self.source.status()
    }

    /// Accounts changed in the snapshot: keep the sidebar list in step and drop a scope whose
    /// account no longer exists.
    pub fn accounts_changed(&mut self, snapshot: &Snapshot) {
        let accounts: Vec<MailAccount> = snapshot
            .accounts
            .iter()
            .map(|account| MailAccount {
                account_id: account.account_id.clone(),
                email: account.email.clone(),
                color: account.color(),
                active: account.mail_active(),
                needs_reconnect: account.needs_reconnect(),
            })
            .collect();
        if accounts == self.accounts {
            return;
        }
        self.accounts = accounts;
        if let Scope::Inbox { account_id } = &self.scope
            && !self
                .accounts
                .iter()
                .any(|account| &account.account_id == account_id)
        {
            self.scope = Scope::AllInboxes;
        }
    }

    pub fn composing(&self) -> bool {
        self.compose.is_some()
    }

    fn account_has_mail(&self, account_id: &str) -> bool {
        self.accounts
            .iter()
            .any(|account| account.account_id == account_id && account.active)
    }

    /// Messages of accounts whose Mail is on, so a turned-off account never leaks into a list.
    fn live(&self) -> impl Iterator<Item = &MessageSummary> {
        self.messages
            .iter()
            .filter(|message| self.account_has_mail(&message.account_id))
    }

    /// Unread Inbox messages across accounts: the dot on the Mail tab.
    pub fn unread_total(&self) -> usize {
        self.live()
            .filter(|message| message.folder == Folder::Inbox && message.unread)
            .count()
    }

    pub fn unread_in(&self, scope: &Scope) -> usize {
        self.live()
            .filter(|message| scope.includes(message) && message.unread)
            .count()
    }

    /// The list for the current scope and search, newest first.
    pub fn visible(&self, query: &str) -> Vec<&MessageSummary> {
        let mut rows: Vec<&MessageSummary> = self
            .live()
            .filter(|message| self.scope.includes(message))
            .filter(|message| query.trim().is_empty() || matches_query(message, query))
            .collect();
        rows.sort_by_key(|message| std::cmp::Reverse(message.received_at));

        rows
    }

    pub fn account(&self, account_id: &str) -> Option<&MailAccount> {
        self.accounts
            .iter()
            .find(|account| account.account_id == account_id)
    }

    pub fn selected_message(&self) -> Option<&MessageSummary> {
        let key = self.selected.as_ref()?;

        self.messages
            .iter()
            .find(|message| &message.message_key == key)
    }

    /// Opens a message: loads its body and, when asked, marks it read.
    pub fn select(&mut self, message_key: &str, mark_read: bool) {
        let Some(index) = self
            .messages
            .iter()
            .position(|message| message.message_key == message_key)
        else {
            return;
        };
        if mark_read {
            self.messages[index].unread = false;
        }
        self.body = Some(self.source.body(&self.messages[index]));
        self.selected = Some(message_key.to_owned());
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.body = None;
    }

    /// Moves the selection by `step` rows in the visible list (j and k).
    pub fn step(&mut self, step: isize, query: &str, mark_read: bool) {
        let keys: Vec<String> = self
            .visible(query)
            .iter()
            .map(|message| message.message_key.clone())
            .collect();
        if keys.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|key| keys.iter().position(|candidate| candidate == key));
        let next = match current {
            Some(index) => (index as isize + step).clamp(0, keys.len() as isize - 1) as usize,
            None => 0,
        };
        self.select(&keys[next], mark_read);
    }

    /// Applies a change to the open message, then moves to its neighbour if it left the list.
    pub fn update_selected(
        &mut self,
        query: &str,
        mark_read: bool,
        change: impl FnOnce(&mut MessageSummary),
    ) {
        let Some(key) = self.selected.clone() else {
            return;
        };
        let before: Vec<String> = self
            .visible(query)
            .iter()
            .map(|message| message.message_key.clone())
            .collect();
        if let Some(message) = self
            .messages
            .iter_mut()
            .find(|message| message.message_key == key)
        {
            change(message);
        }
        let still_listed = self
            .visible(query)
            .iter()
            .any(|message| message.message_key == key);
        if still_listed {
            return;
        }
        let position = before
            .iter()
            .position(|candidate| candidate == &key)
            .unwrap_or(0);
        let after: Vec<String> = self
            .visible(query)
            .iter()
            .map(|message| message.message_key.clone())
            .collect();
        match after.get(position.min(after.len().saturating_sub(1))) {
            Some(next) => self.select(&next.clone(), mark_read),
            None => self.deselect(),
        }
    }

    /// The draft the form holds right now.
    pub fn draft(&self, context: &App) -> Option<ComposeDraft> {
        let compose = self.compose.as_ref()?;
        let list = |input: &Entity<InputState>| {
            input
                .read(context)
                .value()
                .split([',', ';', ' '])
                .filter(|part| !part.trim().is_empty())
                .map(|part| part.trim().to_owned())
                .collect::<Vec<_>>()
        };

        Some(ComposeDraft {
            from_account_id: compose.from_account_id.clone(),
            to: list(&compose.to),
            cc: list(&compose.cc),
            bcc: Vec::new(),
            subject: compose.subject.read(context).value().to_string(),
            body: compose.body.read(context).value().to_string(),
        })
    }
}
