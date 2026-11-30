//! Which event reminders are due, and which were already shown. Pure: the worker feeds it the
//! cached events and the clock, and persists the shown set so a restart never repeats a toast.

use brief_calendar::CalendarEvent;
use brief_sync::CachedEvent;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// Minutes before the start. Cached events do not carry their Google reminder settings yet, so
/// every timed event uses this one lead time. `reminder_times` is the only place to change when
/// the cache gains per-event reminders.
pub const DEFAULT_LEAD_MINUTES: i64 = 10;
/// A reminder that was missed (the PC slept, the tray started late) still shows until this long
/// after the event started; later it would only be noise.
const LATE_GRACE: Duration = Duration::minutes(5);
/// Shown entries are kept this long past their start, then forgotten.
const KEEP_AFTER_START: Duration = Duration::days(1);

/// The instants at which `event` should remind, with the lead in minutes that produced each.
/// All-day events have no time of day to remind at and give none.
fn reminder_times(event: &CalendarEvent) -> Vec<(DateTime<Utc>, i64)> {
    if event.all_day {
        return Vec::new();
    }

    vec![(
        event.start - Duration::minutes(DEFAULT_LEAD_MINUTES),
        DEFAULT_LEAD_MINUTES,
    )]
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

/// The identity of a reminder: what the event is and when, not which account or calendar cached it.
/// The same meeting on two connected accounts (an invitation to both addresses) is then one
/// reminder. Two different events with the same title and times collapse as well, which is the
/// lesser evil; Google's `iCalUID` is not cached yet.
fn reminder_key(cached: &CachedEvent, lead_minutes: i64) -> String {
    let event = &cached.google.event;

    format!(
        "{}|{}|{}|{}",
        event.title.trim(),
        event.start.timestamp(),
        event.end.timestamp(),
        lead_minutes
    )
}

/// Reminders whose time has come, are not too late and were not shown yet, in start order.
pub fn due_reminders(
    events: &[CachedEvent],
    now: DateTime<Utc>,
    shown: &ShownReminders,
) -> Vec<DueReminder> {
    let mut due = Vec::new();
    for cached in events {
        let event = &cached.google.event;
        for (at, lead_minutes) in reminder_times(event) {
            let key = reminder_key(cached, lead_minutes);
            if at <= now
                && now < event.start + LATE_GRACE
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
    now: DateTime<Utc>,
    shown: &ShownReminders,
) -> Option<DateTime<Utc>> {
    events
        .iter()
        .flat_map(|cached| {
            reminder_times(&cached.google.event)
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
            },
        }
    }

    #[test]
    fn a_reminder_is_due_from_its_time_until_shortly_after_the_start() {
        let events = [cached("one", at(10, 0), false)];
        let shown = ShownReminders::default();

        assert!(due_reminders(&events, at(9, 49), &shown).is_empty());
        assert_eq!(due_reminders(&events, at(9, 50), &shown).len(), 1);
        assert_eq!(due_reminders(&events, at(10, 4), &shown).len(), 1);
        assert!(due_reminders(&events, at(10, 5), &shown).is_empty());
    }

    #[test]
    fn a_shown_reminder_is_not_shown_again_after_a_restart() {
        let events = [cached("one", at(10, 0), false)];
        let mut shown = ShownReminders::default();
        let due = due_reminders(&events, at(9, 55), &shown);
        shown.insert(&due[0]);

        let directory = std::env::temp_dir().join(format!("brief-tray-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("reminders-shown.json");
        shown.save(&path).unwrap();
        let restarted = ShownReminders::load(&path);
        std::fs::remove_dir_all(&directory).unwrap();

        assert!(due_reminders(&events, at(9, 56), &restarted).is_empty());
    }

    #[test]
    fn all_day_events_and_a_moved_event_are_handled() {
        let shown = ShownReminders::default();
        assert!(due_reminders(&[cached("day", at(0, 0), true)], at(0, 0), &shown).is_empty());

        // The same event moved to a later start is a new reminder, not a repeat.
        let mut shown = ShownReminders::default();
        let first = due_reminders(&[cached("one", at(10, 0), false)], at(9, 55), &shown);
        shown.insert(&first[0]);
        let moved = [cached("one", at(11, 0), false)];
        assert!(due_reminders(&moved, at(9, 55), &shown).is_empty());
        assert_eq!(due_reminders(&moved, at(10, 55), &shown).len(), 1);
    }

    #[test]
    fn the_next_wake_is_the_earliest_unshown_reminder_time() {
        let events = [
            cached("late", at(12, 0), false),
            cached("soon", at(10, 0), false),
            cached("day", at(8, 0), true),
        ];
        let mut shown = ShownReminders::default();
        assert_eq!(next_reminder_at(&events, at(9, 0), &shown), Some(at(9, 50)));

        let due = due_reminders(&events, at(9, 50), &shown);
        shown.insert(&due[0]);
        assert_eq!(
            next_reminder_at(&events, at(9, 50), &shown),
            Some(at(11, 50))
        );
        assert_eq!(next_reminder_at(&events, at(12, 0), &shown), None);
    }

    #[test]
    fn the_same_meeting_on_two_accounts_reminds_once() {
        let mut second = cached("copy", at(10, 0), false);
        second.account_id = "other".into();
        let events = [cached("one", at(10, 0), false), second];

        assert_eq!(
            due_reminders(&events, at(9, 55), &ShownReminders::default()).len(),
            1
        );
    }

    #[test]
    fn old_entries_are_pruned() {
        let mut shown = ShownReminders::default();
        let events = [cached("one", at(10, 0), false)];
        let due = due_reminders(&events, at(9, 55), &shown);
        shown.insert(&due[0]);

        assert!(!shown.prune(at(12, 0)));
        assert!(shown.prune(at(10, 0) + Duration::days(2)));
        assert!(!shown.contains(&due[0].key));
    }
}
