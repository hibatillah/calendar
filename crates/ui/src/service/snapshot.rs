//! The cache as the views see it: accounts, calendars and the events of the covered range.

use super::{
    mail::{MailAccountState, MailAccountStatus, MailFailure, MailSnapshot},
    *,
};
use brief_sync::OperationKind;
use chrono_tz::Tz;
use std::collections::HashSet;

/// What the views need from the cache; rebuilt after every sync and every account change.
///
/// Event and calendar identifiers in here are view keys, `account/calendar[/event]`, so a calendar
/// shared between two accounts stays two separate calendars with separate toggles. Step 6 writes
/// must carry the account and calendar identifiers separately instead of splitting these.
#[derive(Clone, Default)]
pub struct Snapshot {
    /// False when this build has no Google OAuth client; nothing can be connected or refreshed.
    pub configured: bool,
    /// The zone the cached events were built in (the system zone at the last sync). `None` until
    /// the cache records one; views then keep the zone they have. Every day boundary uses it.
    pub zone: Option<Tz>,
    pub accounts: Vec<AccountView>,
    pub events: Vec<CalendarEvent>,
    /// The range the events above cover. Outside it the cache is silent, not empty.
    pub covered: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Writes whose outcome is not known yet. Keep the optimistic placement of these events until
    /// they leave this list; `events` holds only what Google has confirmed.
    pub pending: Vec<PendingWrite>,
    /// View keys of events that are one occurrence of a recurring series.
    pub recurring: HashSet<String>,
    /// Gmail: one status per account and the cached messages of accounts that granted it.
    pub mail: MailSnapshot,
    /// The cache file is encrypted on disk (SQLCipher with a DPAPI-protected key). False in a
    /// build without the `sqlcipher` feature; the Privacy page should say which.
    pub cache_encrypted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingWrite {
    pub operation_id: String,
    /// View key, like the event ids in `Snapshot::events`; for a create, the key the event will have.
    pub event_id: String,
    pub kind: OperationKind,
}

#[derive(Clone, Default)]
pub struct AccountView {
    pub account_id: String,
    pub email: String,
    pub name: String,
    /// Calendar discovery, event reading and event writing are tracked apart. `None`: the
    /// credential is missing or unreadable and the account must reconnect.
    pub permissions: Option<Permissions>,
    /// The last refresh failed; the events below are still the saved ones.
    pub error: Option<String>,
    pub calendars: Vec<CalendarView>,
    /// Index into `brief_model::ACCOUNT_PALETTE`: events, checkboxes and inbox marks use it.
    pub color_index: usize,
    /// Google granted `gmail.modify` for this account.
    pub gmail_modify: bool,
    /// The user turned Mail on for this account (Settings → Accounts).
    pub mail_enabled: bool,
}

impl AccountView {
    pub fn color(&self) -> u32 {
        brief_model::account_color(self.color_index)
    }

    /// The needs-reconnect state: the credential is gone or its refresh failed.
    pub fn needs_reconnect(&self) -> bool {
        self.permissions.is_none() || self.error.is_some()
    }

    pub fn mail_active(&self) -> bool {
        self.mail_enabled && self.gmail_modify && !self.needs_reconnect()
    }
}

#[derive(Clone)]
pub struct CalendarView {
    pub key: String,
    pub summary: String,
    pub color: u32,
    /// The calendar role allows creating and changing events.
    pub writable: bool,
}

pub fn calendar_key(account_id: &str, calendar_id: &str) -> String {
    format!("{account_id}/{calendar_id}")
}

/// Inverse of [`calendar_key`]. Google account ids contain no `/`.
pub fn split_calendar_key(key: &str) -> Option<(&str, &str)> {
    key.split_once('/')
}

/// Splits an event id from `Snapshot::events` into `(account_id, calendar_id, event_id)`, the
/// separate identifiers a write needs. Cached event ids never contain `/`.
pub fn split_event_key(key: &str) -> Option<(&str, &str, &str)> {
    let (calendar_key, event_id) = key.rsplit_once('/')?;
    let (account_id, calendar_id) = split_calendar_key(calendar_key)?;

    Some((account_id, calendar_id, event_id))
}

pub(super) fn build_snapshot(
    store: &Store,
    vault: &Vault,
    errors: &HashMap<String, String>,
    mail_errors: &HashMap<String, MailFailure>,
    configured: bool,
    now: DateTime<Utc>,
) -> Result<Snapshot, Error> {
    let mut snapshot = Snapshot {
        configured,
        zone: store.zone()?,
        cache_encrypted: store.encryption() == brief_sync::Encryption::Encrypted,
        ..Snapshot::default()
    };
    let mut covered: Option<(DateTime<Utc>, DateTime<Utc>)> = None;

    for (color_index, account) in store.accounts()?.into_iter().enumerate() {
        let calendars = store.calendars(&account.account_id)?;
        let granted = vault.load(&account.account_id).ok().flatten();
        let gmail_modify = granted
            .as_ref()
            .is_some_and(|secret| gmail_granted(&secret.scope));
        snapshot.mail.accounts.push(MailAccountStatus {
            account_id: account.account_id.clone(),
            state: match (gmail_modify, mail_errors.get(&account.account_id)) {
                (false, _) => MailAccountState::NotGranted,
                (true, Some(MailFailure::NeedsReconnect)) => MailAccountState::NeedsReconnect,
                (true, Some(MailFailure::Message(message))) => {
                    MailAccountState::Failed(message.clone())
                }
                (true, None) => MailAccountState::Ready,
            },
            last_synced: store.mail_cursor(&account.account_id)?.synced_at,
        });
        for calendar in &calendars {
            if let Some(state) = store.sync_state(&account.account_id, &calendar.id)? {
                covered = Some(
                    covered.map_or((state.window_start, state.window_end), |(start, end)| {
                        (start.max(state.window_start), end.min(state.window_end))
                    }),
                );
            }
        }

        snapshot.accounts.push(AccountView {
            permissions: granted.map(|secret| Permissions::from_scope(&secret.scope)),
            color_index,
            gmail_modify,
            mail_enabled: gmail_modify,
            error: errors.get(&account.account_id).cloned(),
            calendars: calendars
                .iter()
                .map(|calendar| CalendarView {
                    key: calendar_key(&account.account_id, &calendar.id),
                    summary: calendar.summary.clone(),
                    // Events are colour-coded by account, not by Google's calendar colour.
                    color: brief_model::account_color(color_index),
                    writable: calendar.writable(),
                })
                .collect(),
            account_id: account.account_id,
            email: account.email,
            name: account.name,
        });
    }

    snapshot.mail.messages = store
        .mail_messages()?
        .into_iter()
        .filter(|message| {
            snapshot
                .accounts
                .iter()
                .any(|account| account.account_id == message.account_id && account.gmail_modify)
        })
        .collect();

    // Past events are pruned at sync time, so the past edge moves with the clock.
    snapshot.covered = covered.map(|(start, end)| (start.max(now - CACHE_PAST), end));
    if let Some((start, end)) = snapshot.covered {
        snapshot.events = store
            .events_between(start, end)?
            .into_iter()
            .map(|cached| {
                let key = calendar_key(&cached.account_id, &cached.google.event.calendar_id);
                let event_id = format!("{key}/{}", cached.google.event.event_id);
                if cached.google.recurring_event_id.is_some() {
                    snapshot.recurring.insert(event_id.clone());
                }
                let color_index = snapshot
                    .accounts
                    .iter()
                    .find(|account| account.account_id == cached.account_id)
                    .map_or(0, |account| account.color_index);
                CalendarEvent {
                    event_id,
                    calendar_id: key,
                    color: brief_model::account_color(color_index),
                    ..cached.google.event
                }
            })
            .collect();
    }

    snapshot.pending = store
        .pending_operations()?
        .into_iter()
        .map(|operation| PendingWrite {
            event_id: format!(
                "{}/{}",
                calendar_key(&operation.account_id, &operation.calendar_id),
                operation.event_id
            ),
            operation_id: operation.operation_id,
            kind: operation.kind,
        })
        .collect();

    Ok(snapshot)
}
