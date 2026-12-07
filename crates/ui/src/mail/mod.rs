//! Mail view state: which messages the list holds, the scope and search, the open message and the
//! compose form. Where messages come from is a `MailSource`: Gmail (the cached mailbox of the
//! latest snapshot plus bodies loaded on demand through the service) or the demo's sample inbox.

use crate::service::{Handle, MailAccountState, Snapshot};
use brief_mail::{ComposeDraft, MessageBody, MessageSummary, Scope, matches_query};
use chrono::{DateTime, Utc};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{prelude::*, *};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// How many opened bodies the Gmail source keeps in memory; the service cache has the rest.
const KEPT_BODIES: usize = 8;

/// What the reader has for the selected message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyState {
    Loading,
    Ready(MessageBody),
    Failed(String),
}

/// Supplies messages to the mail view.
pub trait MailSource {
    fn messages(&self, now: DateTime<Utc>) -> Vec<MessageSummary>;
    /// The reader content, or `None` when it has to be requested first.
    fn body(&self, summary: &MessageSummary) -> Option<BodyState>;
    /// Why the list is empty, when the source knows.
    fn status(&self, accounts: &[MailAccount]) -> Option<String>;
    /// Whether read, archive, trash and star may change the in-memory list. Gmail has no write path
    /// for them yet, so a local change would silently revert at the next snapshot.
    fn local_actions(&self) -> bool;
    /// A new snapshot arrived; true when the messages changed.
    fn snapshot_changed(&mut self, _snapshot: &Arc<Snapshot>) -> bool {
        false
    }
    fn body_requested(&mut self, _message_key: &str) {}
    fn body_arrived(&mut self, _message_key: &str, _result: Result<Option<MessageBody>, String>) {}
}

/// The cached Gmail mailbox. Bodies come from `Handle::load_message_body`.
#[derive(Default)]
pub struct GmailSource {
    snapshot: Option<Arc<Snapshot>>,
    bodies: VecDeque<(String, MessageBody)>,
    loading: HashSet<String>,
    failures: Vec<(String, String)>,
}

impl MailSource for GmailSource {
    fn messages(&self, _: DateTime<Utc>) -> Vec<MessageSummary> {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.mail.messages.clone())
            .unwrap_or_default()
    }

    fn body(&self, summary: &MessageSummary) -> Option<BodyState> {
        let key = &summary.message_key;
        if let Some((_, body)) = self.bodies.iter().find(|(kept, _)| kept == key) {
            return Some(BodyState::Ready(body.clone()));
        }
        if let Some((_, reason)) = self.failures.iter().find(|(failed, _)| failed == key) {
            return Some(BodyState::Failed(reason.clone()));
        }

        self.loading.contains(key).then_some(BodyState::Loading)
    }

    fn status(&self, accounts: &[MailAccount]) -> Option<String> {
        let granted = || accounts.iter().filter(|account| account.active);
        if let Some(MailAccountState::Failed(reason)) = granted()
            .map(|account| &account.state)
            .find(|state| matches!(state, MailAccountState::Failed(_)))
        {
            return Some(format!("Gmail could not be read: {reason}"));
        }
        if granted().any(|account| account.last_synced.is_none()) {
            return Some("Reading your mail for the first time. This can take a minute.".into());
        }

        None
    }

    fn local_actions(&self) -> bool {
        false
    }

    fn snapshot_changed(&mut self, snapshot: &Arc<Snapshot>) -> bool {
        let changed = self
            .snapshot
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, snapshot));
        if changed {
            self.snapshot = Some(snapshot.clone());
        }

        changed
    }

    fn body_requested(&mut self, message_key: &str) {
        self.failures.retain(|(failed, _)| failed != message_key);
        self.loading.insert(message_key.to_owned());
    }

    fn body_arrived(&mut self, message_key: &str, result: Result<Option<MessageBody>, String>) {
        self.loading.remove(message_key);
        let failure = match result {
            Ok(Some(body)) => {
                self.bodies.retain(|(kept, _)| kept != message_key);
                self.bodies.push_back((message_key.to_owned(), body));
                while self.bodies.len() > KEPT_BODIES {
                    self.bodies.pop_front();
                }
                return;
            }
            Ok(None) => "Gmail no longer has this message.".to_owned(),
            Err(reason) => reason,
        };
        self.failures.push((message_key.to_owned(), failure));
        if self.failures.len() > KEPT_BODIES {
            self.failures.remove(0);
        }
    }
}

/// Sample inbox from `demo.rs`, kept in memory only.
pub struct DemoSource;

impl MailSource for DemoSource {
    fn messages(&self, now: DateTime<Utc>) -> Vec<MessageSummary> {
        crate::demo::messages(now)
    }

    fn body(&self, summary: &MessageSummary) -> Option<BodyState> {
        Some(BodyState::Ready(crate::demo::body(summary)))
    }

    fn status(&self, _: &[MailAccount]) -> Option<String> {
        None
    }

    fn local_actions(&self) -> bool {
        true
    }
}

/// The parts of an account Mail needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAccount {
    pub account_id: String,
    pub email: String,
    pub color: u32,
    /// Gmail is granted and turned on: the account's cached mail is listed.
    pub active: bool,
    /// Google ended the sign-in or the Gmail permission; the cached mail stays readable.
    pub needs_reconnect: bool,
    pub state: MailAccountState,
    pub last_synced: Option<DateTime<Utc>>,
}

impl MailAccount {
    /// Mail can be sent from this account.
    pub fn can_send(&self) -> bool {
        self.active && !self.needs_reconnect
    }
}

/// Compose form inputs; `ComposeDraft` is built from them on demand.
pub struct Compose {
    pub from_account_id: String,
    pub to: Entity<InputState>,
    pub cc: Entity<InputState>,
    pub subject: Entity<InputState>,
    pub body: Entity<TextareaState>,
    pub show_cc: bool,
    /// `gmail:<account_id>:<message_id>` of the message being answered, for threading.
    pub reply_to: Option<String>,
    /// Operation id of the send or draft save in flight; the form is locked until it answers.
    pub in_flight: Option<String>,
    /// A send whose outcome is unknown: the message may already be sent. The next send is a new
    /// attempt with a new operation id, never a retry of this one.
    pub unknown_send: bool,
    /// The next discard request throws the draft away (the first one only asked).
    pub confirm_discard: bool,
    /// Why the last Send, Save draft or Discard did nothing, shown inside the form.
    pub notice: Option<String>,
}

pub struct MailState {
    source: Box<dyn MailSource>,
    handle: Handle,
    pub messages: Vec<MessageSummary>,
    pub scope: Scope,
    pub search: Entity<InputState>,
    pub selected: Option<String>,
    /// The All | Unread tabs above the list.
    pub unread_only: bool,
    /// The search bar replaces the list header (Search in the sidebar, or `/`).
    pub search_open: bool,
    /// The reader's More menu is open.
    pub more_open: bool,
    pub body: Option<BodyState>,
    pub accounts: Vec<MailAccount>,
    pub compose: Option<Compose>,
    /// A message to open as soon as the cache lists it (a clicked toast).
    pub pending_open: Option<String>,
    /// The result of the last send or draft save, shown once above the list.
    pub notice: Option<String>,
}

impl MailState {
    pub fn new<T: 'static>(window: &mut Window, context: &mut Context<T>, handle: Handle) -> Self {
        let search =
            context.new(|context| InputState::new(window, context).placeholder("Search mail"));
        context
            .observe(&search, |_, _, context| context.notify())
            .detach();

        Self {
            source: Box::<GmailSource>::default(),
            handle,
            messages: Vec::new(),
            scope: Scope::AllInboxes,
            search,
            selected: None,
            unread_only: false,
            search_open: false,
            more_open: false,
            body: None,
            accounts: Vec::new(),
            compose: None,
            pending_open: None,
            notice: None,
        }
    }

    pub fn use_demo(&mut self, now: DateTime<Utc>) {
        self.source = Box::new(DemoSource);
        self.messages = self.source.messages(now);
        self.selected = None;
        self.body = None;
    }

    pub fn status(&self) -> Option<String> {
        self.source.status(&self.accounts)
    }

    pub fn local_actions(&self) -> bool {
        self.source.local_actions()
    }

    /// The loaded reader content of the open message.
    pub fn ready_body(&self) -> Option<&MessageBody> {
        match &self.body {
            Some(BodyState::Ready(body)) => Some(body),
            _ => None,
        }
    }

    /// A new snapshot: keep the sidebar accounts in step, drop a scope whose account is gone and
    /// take the new message list, keeping the open message when it is still cached.
    pub fn snapshot_changed(&mut self, snapshot: &Arc<Snapshot>) {
        self.accounts_changed(snapshot);
        if self.source.snapshot_changed(snapshot) {
            self.messages = self.source.messages(Utc::now());
            if let Some(key) = &self.selected
                && !self
                    .messages
                    .iter()
                    .any(|message| &message.message_key == key)
            {
                self.deselect();
            }
            self.open_pending();
        }
    }

    /// Opens the message a clicked toast asked for, once the cache lists it. The request is given
    /// up when the accounts have all synced and the message is still not there (it was deleted or
    /// belongs to an account that is gone), and when the user opens another message first.
    pub fn open_pending(&mut self) {
        let Some(key) = self.pending_open.clone() else {
            return;
        };
        if self
            .messages
            .iter()
            .any(|message| message.message_key == key)
        {
            self.scope = Scope::AllInboxes;
            self.select(&key, false);
            self.pending_open = None;
            return;
        }
        let mut granted = self.accounts.iter().filter(|account| account.active);
        let settled = granted.clone().next().is_some()
            && granted.all(|account| account.last_synced.is_some());
        if settled {
            self.pending_open = None;
        }
    }

    fn accounts_changed(&mut self, snapshot: &Snapshot) {
        let accounts: Vec<MailAccount> = snapshot
            .accounts
            .iter()
            .map(|account| {
                let status = snapshot.mail.status(&account.account_id);
                let state = status.map_or_else(
                    || {
                        if account.gmail_modify {
                            MailAccountState::Ready
                        } else {
                            MailAccountState::NotGranted
                        }
                    },
                    |status| status.state.clone(),
                );
                MailAccount {
                    account_id: account.account_id.clone(),
                    email: account.email.clone(),
                    color: account.color(),
                    active: account.gmail_modify && account.mail_enabled,
                    needs_reconnect: account.needs_reconnect()
                        || state == MailAccountState::NeedsReconnect,
                    state,
                    last_synced: status.and_then(|status| status.last_synced),
                }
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

    /// The answer to `Handle::load_message_body`.
    pub fn body_arrived(&mut self, message_key: &str, result: Result<Option<MessageBody>, String>) {
        self.source.body_arrived(message_key, result);
        if self.selected.as_deref() == Some(message_key)
            && let Some(summary) = self.selected_message().cloned()
        {
            self.body = self.source.body(&summary);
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

    /// The distinct user labels on the cached messages, sorted; the sidebar's Labels section.
    pub fn labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self
            .live()
            .flat_map(|message| message.labels.iter().cloned())
            .collect();
        labels.sort();
        labels.dedup();

        labels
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
            .filter(|message| !self.unread_only || message.unread)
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

    /// Opens a message: loads its body and, when asked and the source can keep it, marks it read.
    pub fn select(&mut self, message_key: &str, mark_read: bool) {
        let Some(index) = self
            .messages
            .iter()
            .position(|message| message.message_key == message_key)
        else {
            return;
        };
        if mark_read && self.source.local_actions() {
            self.messages[index].unread = false;
        }
        if self.pending_open.as_deref() != Some(message_key) {
            self.pending_open = None;
        }
        self.selected = Some(message_key.to_owned());
        self.body = Some(self.body_or_request(index));
    }

    fn body_or_request(&mut self, index: usize) -> BodyState {
        if let Some(state) = self.source.body(&self.messages[index]) {
            return state;
        }
        let key = self.messages[index].message_key.clone();
        self.source.body_requested(&key);
        self.handle.load_message_body(&key);

        BodyState::Loading
    }

    /// Asks again for a body that failed to load.
    pub fn reload_body(&mut self) {
        let Some(key) = self.selected.clone() else {
            return;
        };
        if self
            .messages
            .iter()
            .any(|message| message.message_key == key)
        {
            self.source.body_requested(&key);
            self.handle.load_message_body(&key);
            self.body = Some(BodyState::Loading);
        }
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.body = None;
        self.more_open = false;
    }

    /// The open message's place in the visible list and the list's length: "3 of 10".
    pub fn position(&self, query: &str) -> (Option<usize>, usize) {
        let rows = self.visible(query);
        let place = self
            .selected
            .as_ref()
            .and_then(|key| rows.iter().position(|message| &message.message_key == key));

        (place.map(|index| index + 1), rows.len())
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
    /// Only for sources that keep local changes (the demo).
    pub fn update_selected(
        &mut self,
        query: &str,
        mark_read: bool,
        change: impl FnOnce(&mut MessageSummary),
    ) {
        if !self.source.local_actions() {
            return;
        }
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
