//! Which event reminders are due, and which were already shown. Pure: the worker feeds it the
//! cached events and the clock, and persists the shown set so a restart never repeats a toast.

use brief_sync::{CachedEvent, CalendarDefaultReminders};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// A reminder that was missed (the PC slept, the tray started late) still shows until this long
/// after the event started; later it would only be noise.
const LATE_GRACE: Duration = Duration::minutes(5);
/// Shown entries are kept this long past their start, then forgotten.
const KEEP_AFTER_START: Duration = Duration::days(1);

/// The instants at which `cached` should remind, with the lead in minutes that produced each: one
/// per popup reminder of the event (its own list, else its calendar's defaults, else the legacy
/// 10 minutes while neither is known). All-day events have no time of day to remind at.
fn reminder_times(
    cached: &CachedEvent,
    defaults: &CalendarDefaultReminders,
) -> Vec<(DateTime<Utc>, i64)> {
    let event = &cached.google.event;
    if event.all_day {
        return Vec::new();
    }

    defaults
        .lead_minutes(cached)
        .into_iter()
        .map(|lead| {
            (
                event.start - Duration::minutes(i64::from(lead)),
                i64::from(lead),
            )
        })
        .collect()
}

/// The events of calendars whose reminders are on in Calendar's menu; a calendar switched off
/// toasts nothing, whatever its events.
pub fn remindable_events(
    events: &[CachedEvent],
    preferences: &brief_model::CalendarPreferences,
) -> Vec<CachedEvent> {
    events
        .iter()
        .filter(|cached| {
            preferences.reminders_enabled(&cached.account_id, &cached.google.event.calendar_id)
        })
        .cloned()
        .collect()
}

/// A reminder ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueReminder {
    /// Identity of this reminder: stable across restarts and syncs.
    pub key: String,
    pub title: String,
    pub location: String,
    pub start: DateTime<Utc>,
}

/// The identity of a reminder: the event id, its start and the lead, so a rename or a resize does
/// not toast again but a move does. Not the account or calendar, so the same event invited on two
/// accounts is one reminder. The key is a hash: `reminders-shown.json` keeps no titles or ids.
fn reminder_key(cached: &CachedEvent, lead_minutes: i64) -> String {
    let event = &cached.google.event;
    let identity = format!(
        "{}|{}|{}",
        event.event_id,
        event.start.timestamp(),
        lead_minutes
    );

    format!("{:016x}", fnv1a_64(identity.as_bytes()))
}

/// FNV-1a, 64 bits: stable across Rust releases (std's hashers are not), which a key persisted on
/// disk needs. Not cryptographic; it only hides the text, and a collision at worst drops one toast.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Reminders whose time has come, are not too late and were not shown yet, in start order. When
/// the next shorter reminder of the same event is due as well (a late wake), the longer one is
/// dropped: only the closest one is worth a toast.
pub fn due_reminders(
    events: &[CachedEvent],
    defaults: &CalendarDefaultReminders,
    now: DateTime<Utc>,
    shown: &ShownReminders,
) -> Vec<DueReminder> {
    let mut due = Vec::new();
    for cached in events {
        let event = &cached.google.event;
        let times = reminder_times(cached, defaults);
        for (at, lead_minutes) in &times {
            let shorter_is_due = times
                .iter()
                .any(|(other_at, other_lead)| other_lead < lead_minutes && *other_at <= now);
            let key = reminder_key(cached, *lead_minutes);
            if *at <= now
                && now < event.start + LATE_GRACE
                && !shorter_is_due
                && !shown.contains(&key)
                && !due.iter().any(|other: &DueReminder| other.key == key)
            {
                due.push(DueReminder {
                    key,
                    title: event.title.clone(),
                    location: event.location.clone(),
                    start: event.start,
                });
            }
        }
    }
    due.sort_by_key(|reminder| reminder.start);

    due
}

/// The next reminder time after `now` that has not been shown, so the worker can sleep until it.
pub fn next_reminder_at(
    events: &[CachedEvent],
    defaults: &CalendarDefaultReminders,
    now: DateTime<Utc>,
    shown: &ShownReminders,
) -> Option<DateTime<Utc>> {
    events
        .iter()
        .flat_map(|cached| {
            reminder_times(cached, defaults)
                .into_iter()
                .map(move |(at, lead_minutes)| (at, reminder_key(cached, lead_minutes)))
        })
        .filter(|(at, key)| *at > now && !shown.contains(key))
        .map(|(at, _)| at)
        .min()
}

/// Keys of the reminders already shown, with the start of their event for pruning. Kept in
/// `reminders-shown.json` next to the cache so a restart does not repeat a toast.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShownReminders {
    shown: BTreeMap<String, i64>,
}

impl ShownReminders {
    /// A missing or unreadable file means nothing was shown yet.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes)?;

        std::fs::rename(temporary, path)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.shown.contains_key(key)
    }

    pub fn insert(&mut self, reminder: &DueReminder) {
        self.shown
            .insert(reminder.key.clone(), reminder.start.timestamp());
    }

    /// Forgets everything (the last account was disconnected); returns whether anything was removed.
    pub fn clear(&mut self) -> bool {
        let had_entries = !self.shown.is_empty();
        self.shown.clear();

        had_entries
    }

    /// Forgets events that started long ago; returns whether anything was removed.
    pub fn prune(&mut self, now: DateTime<Utc>) -> bool {
        let before = self.shown.len();
        let cutoff = (now - KEEP_AFTER_START).timestamp();
        self.shown.retain(|_, start| *start >= cutoff);

        self.shown.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brief_calendar::CalendarEvent;
    use brief_model::{EventReminders, ReminderMethod, ReminderOverride};

    fn due_now(
        events: &[CachedEvent],
        now: DateTime<Utc>,
        shown: &ShownReminders,
    ) -> Vec<DueReminder> {
        due_reminders(events, &CalendarDefaultReminders::default(), now, shown)
    }

    fn next_at(
        events: &[CachedEvent],
        now: DateTime<Utc>,
        shown: &ShownReminders,
    ) -> Option<DateTime<Utc>> {
        next_reminder_at(events, &CalendarDefaultReminders::default(), now, shown)
    }

    fn own(event: &mut CachedEvent, minutes: &[u32]) {
        event.google.reminders = Some(EventReminders::Custom(
            minutes
                .iter()
                .map(|minutes_before_start| ReminderOverride {
                    method: ReminderMethod::Popup,
                    minutes_before_start: *minutes_before_start,
                })
                .collect(),
        ));
    }

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("2026-12-01T{hour:02}:{minute:02}:00Z"))
            .unwrap()
            .with_timezone(&Utc)
    }

    fn cached(event_id: &str, start: DateTime<Utc>, all_day: bool) -> CachedEvent {
        CachedEvent {
            account_id: "account".into(),
            google: brief_google::GoogleEvent {
                event: CalendarEvent {
                    event_id: event_id.into(),
                    calendar_id: "primary".into(),
                    title: "Planning".into(),
                    start,
                    end: start + Duration::hours(1),
                    timezone: "UTC".into(),
                    all_day,
                    description: String::new(),
                    location: "Room 4".into(),
                    color: 0,
                    revision: 0,
                    read_only: false,
                },
                etag: String::new(),
                recurring_event_id: None,
                operation_id: None,
                color_id: None,
                reminders: None,
                details: Default::default(),
            },
        }
    }

    #[test]
    fn a_reminder_is_due_from_its_time_until_shortly_after_the_start() {
        let events = [cached("one", at(10, 0), false)];
        let shown = ShownReminders::default();

        assert!(due_now(&events, at(9, 49), &shown).is_empty());
        assert_eq!(due_now(&events, at(9, 50), &shown).len(), 1);
        assert_eq!(due_now(&events, at(10, 4), &shown).len(), 1);
        assert!(due_now(&events, at(10, 5), &shown).is_empty());
    }

    #[test]
    fn a_calendar_with_reminders_off_toasts_nothing() {
        let mut events = [cached("one", at(10, 0), false)];
        events[0].account_id = "account".into();
        let mut preferences = brief_model::CalendarPreferences::default();
        assert_eq!(remindable_events(&events, &preferences).len(), 1);

        preferences
            .set_reminders_enabled("account", "primary", false)
            .unwrap();
        let remindable = remindable_events(&events, &preferences);
        assert!(remindable.is_empty());
        assert!(due_now(&remindable, at(9, 55), &ShownReminders::default()).is_empty());

        // Another account's calendar of the same id is a different calendar.
        events[0].account_id = "other".into();
        assert_eq!(remindable_events(&events, &preferences).len(), 1);
    }

    #[test]
    fn a_shown_reminder_is_not_shown_again_after_a_restart() {
        let events = [cached("one", at(10, 0), false)];
        let mut shown = ShownReminders::default();
        let due = due_now(&events, at(9, 55), &shown);
        shown.insert(&due[0]);

        let directory = std::env::temp_dir().join(format!("brief-tray-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("reminders-shown.json");
        shown.save(&path).unwrap();
        let restarted = ShownReminders::load(&path);
        std::fs::remove_dir_all(&directory).unwrap();

        assert!(due_now(&events, at(9, 56), &restarted).is_empty());
    }

    #[test]
    fn all_day_events_and_a_moved_event_are_handled() {
        let shown = ShownReminders::default();
        assert!(due_now(&[cached("day", at(0, 0), true)], at(0, 0), &shown).is_empty());

        // The same event moved to a later start is a new reminder, not a repeat.
        let mut shown = ShownReminders::default();
        let first = due_now(&[cached("one", at(10, 0), false)], at(9, 55), &shown);
        shown.insert(&first[0]);
        let moved = [cached("one", at(11, 0), false)];
        assert!(due_now(&moved, at(9, 55), &shown).is_empty());
        assert_eq!(due_now(&moved, at(10, 55), &shown).len(), 1);
    }

    #[test]
    fn the_next_wake_is_the_earliest_unshown_reminder_time() {
        let events = [
            cached("late", at(12, 0), false),
            cached("soon", at(10, 0), false),
            cached("day", at(8, 0), true),
        ];
        let mut shown = ShownReminders::default();
        assert_eq!(next_at(&events, at(9, 0), &shown), Some(at(9, 50)));

        let due = due_now(&events, at(9, 50), &shown);
        shown.insert(&due[0]);
        assert_eq!(next_at(&events, at(9, 50), &shown), Some(at(11, 50)));
        assert_eq!(next_at(&events, at(12, 0), &shown), None);
    }

    #[test]
    fn the_same_meeting_on_two_accounts_reminds_once() {
        let mut second = cached("one", at(10, 0), false);
        second.account_id = "other".into();
        let events = [cached("one", at(10, 0), false), second];

        assert_eq!(
            due_now(&events, at(9, 55), &ShownReminders::default()).len(),
            1
        );
    }

    #[test]
    fn a_rename_or_resize_does_not_toast_again_and_the_stored_key_holds_no_title() {
        let mut shown = ShownReminders::default();
        let mut event = cached("one", at(10, 0), false);
        let due = due_now(std::slice::from_ref(&event), at(9, 55), &shown);
        shown.insert(&due[0]);

        event.google.event.title = "Renamed".into();
        event.google.event.end = at(11, 30);
        assert!(due_now(std::slice::from_ref(&event), at(9, 56), &shown).is_empty());

        let stored = serde_json::to_string(&shown).unwrap();
        assert!(!stored.contains("Planning") && !stored.contains("one"));
        assert_eq!(due[0].key.len(), 16);
    }

    #[test]
    fn clearing_forgets_every_shown_reminder() {
        let mut shown = ShownReminders::default();
        let due = due_now(&[cached("one", at(10, 0), false)], at(9, 55), &shown);
        shown.insert(&due[0]);

        assert!(shown.clear());
        assert!(!shown.clear());
        assert!(!shown.contains(&due[0].key));
    }

    #[test]
    fn the_key_is_stable() {
        let event = cached("one", at(10, 0), false);
        assert_eq!(reminder_key(&event, 10), reminder_key(&event, 10));
        assert_ne!(reminder_key(&event, 10), reminder_key(&event, 5));
        // Fixed value: a changed hash would re-toast everything after an update.
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn old_entries_are_pruned() {
        let mut shown = ShownReminders::default();
        let events = [cached("one", at(10, 0), false)];
        let due = due_now(&events, at(9, 55), &shown);
        shown.insert(&due[0]);

        assert!(!shown.prune(at(12, 0)));
        assert!(shown.prune(at(10, 0) + Duration::days(2)));
        assert!(!shown.contains(&due[0].key));
    }

    #[test]
    fn each_popup_reminder_of_an_event_toasts_and_a_closer_one_drops_the_earlier() {
        let mut event = cached("one", at(10, 0), false);
        own(&mut event, &[30, 5]);
        let events = [event];
        let mut shown = ShownReminders::default();

        assert_eq!(next_at(&events, at(9, 0), &shown), Some(at(9, 30)));
        let first = due_now(&events, at(9, 30), &shown);
        assert_eq!(first.len(), 1);
        shown.insert(&first[0]);
        assert!(due_now(&events, at(9, 40), &shown).is_empty());
        assert_eq!(next_at(&events, at(9, 40), &shown), Some(at(9, 55)));
        assert_eq!(due_now(&events, at(9, 55), &shown).len(), 1);

        // Woken late, with both due: only the 5 minute one shows.
        let late = due_now(&events, at(9, 56), &ShownReminders::default());
        assert_eq!(late.len(), 1);
        assert_eq!(late[0].key, reminder_key(&events[0], 5));
    }

    #[test]
    fn an_event_with_no_reminders_and_all_day_events_toast_nothing() {
        let mut silent = cached("one", at(10, 0), false);
        own(&mut silent, &[]);
        assert!(due_now(&[silent], at(9, 55), &ShownReminders::default()).is_empty());
        let mut all_day = cached("day", at(0, 0), true);
        own(&mut all_day, &[10]);
        assert!(due_now(&[all_day], at(0, 0), &ShownReminders::default()).is_empty());
    }
}
