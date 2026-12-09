//! The cache as the views see it: accounts, calendars and the events of the covered range.

use super::{
    mail::{MailAccountState, MailAccountStatus, MailFailure, MailSnapshot},
    *,
};
use brief_google::calendar_list_editable;
use brief_model::{CalendarPreferences, EventReminders, ExtraZone, ReminderOverride, event_color};
use brief_sync::{OperationKind, Reachability};
use chrono_tz::Tz;
use std::{collections::HashSet, sync::Arc};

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
    /// What Brief keeps itself besides what Google sends. Boxed so that `Update::Snapshot` stays
    /// small. Read it through the accessors below, which answer defaults for keys it lacks.
    pub extras: Box<SnapshotExtras>,
}

/// The parts of a [`Snapshot`] that come from `calendar-preferences.json` and the colour cache.
/// They sit apart from [`CalendarView`] and [`AccountView`] so those types keep their shape.
#[derive(Clone, Default)]
pub struct SnapshotExtras {
    /// Extra display zones in the order the user keeps them; the primary zone is `Snapshot::zone`
    /// (Windows).
    pub extra_zones: Vec<ExtraZone>,
    /// Per calendar view key.
    pub calendar_extras: HashMap<String, CalendarExtras>,
    /// Per account id.
    pub account_extras: HashMap<String, AccountExtras>,
    /// Event view key to Google's `colorId`, only for events that have a colour of their own.
    /// `CalendarEvent::color` already shows it; this tells which swatch is chosen.
    pub event_color_ids: HashMap<String, String>,
    /// Event view key to the event's own reminder list. Only events that have one are here; an
    /// event that follows its calendar's defaults (or whose reminders Google has not reported) is
    /// absent. Read it through [`Snapshot::event_reminders`].
    pub event_reminders: HashMap<String, EventReminders>,
    /// Calendar view key to the default reminders the account has for it. A calendar whose
    /// defaults were never read (a cache from before this was kept, until its first sync) is
    /// absent; one with none has an empty list.
    pub calendar_default_reminders: HashMap<String, Vec<ReminderOverride>>,
    /// Whether Google can be reached, apart from any account's sign-in state.
    pub connectivity: Connectivity,
    /// The calendar events lists the views asked for with `Handle::load_upcoming`, by calendar
    /// view key. Read it through [`Snapshot::upcoming_events`].
    pub upcoming: HashMap<String, UpcomingEvents>,
    /// Guests, video links, series rules and suggestions behind the event sheet.
    pub event_fields: EventFieldExtras,
}

/// What the last sync runs say about the connection to Google. This is not an account's state:
/// an account with a rejected credential or a missing permission shows its own error
/// (`AccountView::error`) while Google is `Reachable`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Connectivity {
    /// `Offline` only when every account that tried got no answer from Google at all; the cached
    /// events are then the last ones synced. `Unknown` until a sync run could tell.
    pub reachability: Reachability,
    /// When at least one account last finished a calendar sync without an error. Kept in the cache,
    /// so it is known right after a start, also when the first sync fails. `None` before any.
    pub last_successful_sync: Option<DateTime<Utc>>,
}

impl Connectivity {
    pub fn is_offline(&self) -> bool {
        self.reachability == Reachability::Offline
    }
}

/// What Brief keeps about one calendar besides what Google sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarExtras {
    /// Event reminders from this calendar toast in the tray. Default on.
    pub show_reminders: bool,
    /// New events of the account start in this calendar (the stored choice, else the primary
    /// writable calendar, else the first writable one).
    pub is_default: bool,
    /// The calendar colour as Google holds it (`0xRRGGBB`); `CalendarView::color` is the colour
    /// Brief shows, which differs while the calendar has no colour chosen in Brief.
    pub google_color: Option<u32>,
    /// `CalendarView::color` is a colour chosen in Brief (and confirmed by Google), not the
    /// account's colour.
    pub color_chosen: bool,
}

impl Default for CalendarExtras {
    fn default() -> Self {
        Self {
            show_reminders: true,
            is_default: false,
            google_color: None,
            color_chosen: false,
        }
    }
}

/// What Brief keeps about one account besides what Google sends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountExtras {
    /// View key of the calendar new events start in; `None` when the account has no writable one.
    pub default_calendar_key: Option<String>,
    /// The stored grant lets Brief change calendar colours. False for an account connected before
    /// that scope was requested: it needs Reconnect Google first.
    pub can_edit_calendar_colors: bool,
}

impl Snapshot {
    /// The extra display zones, in order.
    pub fn extra_zones(&self) -> &[ExtraZone] {
        &self.extras.extra_zones
    }

    /// The defaults (reminders on, nothing chosen) for a calendar key the snapshot does not know.
    pub fn calendar_extras(&self, calendar_key: &str) -> CalendarExtras {
        self.extras
            .calendar_extras
            .get(calendar_key)
            .cloned()
            .unwrap_or_default()
    }

    pub fn account_extras(&self, account_id: &str) -> AccountExtras {
        self.extras
            .account_extras
            .get(account_id)
            .cloned()
            .unwrap_or_default()
    }

    /// The `colorId` of an event with a colour of its own, by view key.
    pub fn event_color_id(&self, event_id: &str) -> Option<&str> {
        self.extras
            .event_color_ids
            .get(event_id)
            .map(String::as_str)
    }

    /// The reminders of an event by view key: its own list, or `UseCalendarDefaults` when it has
    /// none of its own.
    pub fn event_reminders(&self, event_id: &str) -> EventReminders {
        self.extras
            .event_reminders
            .get(event_id)
            .cloned()
            .unwrap_or(EventReminders::UseCalendarDefaults)
    }

    /// The default reminders of a calendar by view key; `None` while they are not known.
    pub fn calendar_default_reminders(&self, calendar_key: &str) -> Option<&[ReminderOverride]> {
        self.extras
            .calendar_default_reminders
            .get(calendar_key)
            .map(Vec::as_slice)
    }

    pub fn connectivity(&self) -> Connectivity {
        self.extras.connectivity
    }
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
    brief_model::calendar_key(account_id, calendar_id)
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

/// The calendar new events start in: the stored choice while that calendar still exists and can be
/// written, otherwise the primary writable calendar, otherwise the first writable one.
fn resolved_default_calendar<'a>(
    calendars: &'a [brief_google::Calendar],
    stored: Option<&str>,
) -> Option<&'a str> {
    let writable = || calendars.iter().filter(|calendar| calendar.writable());

    stored
        .and_then(|stored| writable().find(|calendar| calendar.id == stored))
        .or_else(|| writable().find(|calendar| calendar.primary))
        .or_else(|| writable().next())
        .map(|calendar| calendar.id.as_str())
}

pub(super) fn build_snapshot(
    store: &Store,
    vault: &Vault,
    errors: &HashMap<String, String>,
    mail_errors: &HashMap<String, MailFailure>,
    preferences: &CalendarPreferences,
    configured: bool,
    now: DateTime<Utc>,
) -> Result<Snapshot, Error> {
    let mut snapshot = Snapshot {
        configured,
        zone: store.zone()?,
        cache_encrypted: store.encryption() == brief_sync::Encryption::Encrypted,
        ..Snapshot::default()
    };
    snapshot.extras.extra_zones = preferences.extra_zones.clone();
    snapshot.extras.connectivity.last_successful_sync = store.last_successful_sync()?;
    let default_reminders = store.default_reminders()?;
    // Series rules by `calendar view key/series id`, the key an occurrence builds for itself.
    let series_records: HashMap<String, _> = store
        .series()?
        .into_iter()
        .map(|((account_id, calendar_id, series_id), record)| {
            (
                format!("{}/{series_id}", calendar_key(&account_id, &calendar_id)),
                record,
            )
        })
        .collect();
    // What each calendar is drawn in, by view key: a colour chosen in Brief, else the account's.
    let mut calendar_colors: HashMap<String, u32> = HashMap::new();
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
            // The window, not the token: a calendar whose token was dropped still shows its events.
            if let Some((window_start, window_end)) =
                store.cached_window(&account.account_id, &calendar.id)?
            {
                covered = Some(covered.map_or((window_start, window_end), |(start, end)| {
                    (start.max(window_start), end.min(window_end))
                }));
            }
        }

        let default_calendar_id = resolved_default_calendar(
            &calendars,
            preferences.default_calendar_id(&account.account_id),
        );
        snapshot.extras.account_extras.insert(
            account.account_id.clone(),
            AccountExtras {
                default_calendar_key: default_calendar_id
                    .map(|calendar_id| calendar_key(&account.account_id, calendar_id)),
                can_edit_calendar_colors: granted
                    .as_ref()
                    .is_some_and(|secret| calendar_list_editable(&secret.scope)),
            },
        );
        for calendar in &calendars {
            let key = calendar_key(&account.account_id, &calendar.id);
            if let Some(reminders) =
                default_reminders.of_calendar(&account.account_id, &calendar.id)
            {
                snapshot
                    .extras
                    .calendar_default_reminders
                    .insert(key.clone(), reminders.to_vec());
            }
            let chosen = preferences.chosen_calendar_color(&account.account_id, &calendar.id);
            calendar_colors.insert(
                key.clone(),
                chosen.unwrap_or_else(|| brief_model::account_color(color_index)),
            );
            snapshot.extras.calendar_extras.insert(
                key,
                CalendarExtras {
                    show_reminders: preferences
                        .reminders_enabled(&account.account_id, &calendar.id),
                    is_default: default_calendar_id == Some(calendar.id.as_str()),
                    google_color: brief_model::parse_hex_color(&calendar.background_color),
                    color_chosen: chosen.is_some(),
                },
            );
        }

        snapshot.accounts.push(AccountView {
            permissions: granted.map(|secret| Permissions::from_scope(&secret.scope)),
            color_index,
            gmail_modify,
            mail_enabled: gmail_modify,
            error: errors.get(&account.account_id).cloned(),
            calendars: calendars
                .iter()
                .map(|calendar| {
                    let key = calendar_key(&account.account_id, &calendar.id);

                    CalendarView {
                        color: calendar_colors[&key],
                        key,
                        summary: calendar.summary.clone(),
                        writable: calendar.writable(),
                    }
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
                if let Some(series_id) = &cached.google.recurring_event_id {
                    snapshot.recurring.insert(event_id.clone());
                    let series_key = format!("{key}/{series_id}");
                    if let Some(record) = series_records.get(&series_key) {
                        let series_key: Arc<str> = series_key.into();
                        snapshot
                            .extras
                            .event_fields
                            .series
                            .entry(series_key.clone())
                            .or_insert_with(|| SeriesRepeat::from_record(record));
                        snapshot
                            .extras
                            .event_fields
                            .event_series
                            .insert(event_id.clone(), series_key);
                    }
                }
                if !cached.google.details.is_default() {
                    snapshot
                        .extras
                        .event_fields
                        .details
                        .insert(event_id.clone(), Arc::new(cached.google.details));
                }
                let color_index = snapshot
                    .accounts
                    .iter()
                    .find(|account| account.account_id == cached.account_id)
                    .map_or(0, |account| account.color_index);
                // The event's own Google colour wins, then the calendar's chosen colour, then the
                // account's colour.
                if let Some(reminders @ EventReminders::Custom(_)) = &cached.google.reminders {
                    snapshot
                        .extras
                        .event_reminders
                        .insert(event_id.clone(), reminders.clone());
                }
                let own_color = cached.google.color_id.as_deref().and_then(event_color);
                if let (Some(color_id), Some(_)) = (&cached.google.color_id, own_color) {
                    snapshot
                        .extras
                        .event_color_ids
                        .insert(event_id.clone(), color_id.clone());
                }
                CalendarEvent {
                    event_id,
                    color: own_color.map_or_else(
                        || {
                            calendar_colors
                                .get(&key)
                                .copied()
                                .unwrap_or_else(|| brief_model::account_color(color_index))
                        },
                        |color| color.rgb,
                    ),
                    calendar_id: key,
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
