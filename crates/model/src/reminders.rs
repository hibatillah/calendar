//! Event reminders the way Google models them: an event either follows its calendar's default
//! reminders or lists its own. Pure rules shared by the cache, the window and the tray.

use serde::{Deserialize, Serialize};

/// Google accepts at most this many reminders of its own on one event.
pub const MAX_REMINDER_OVERRIDES: usize = 5;
/// Google accepts 0 to 40320 minutes (four weeks) before the start.
pub const MAX_REMINDER_MINUTES: u32 = 40_320;
/// Lead time of a toast for an event whose reminders are not known (a cache that never read its
/// calendar's defaults). Once the defaults are cached the real ones apply.
pub const FALLBACK_POPUP_MINUTES: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReminderMethod {
    /// Shown on screen; the only method Brief toasts and edits.
    Popup,
    /// Sent by Google by email; kept so editing popups never drops it.
    Email,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReminderOverride {
    pub method: ReminderMethod,
    pub minutes_before_start: u32,
}

/// What Google reports in an event's `reminders`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventReminders {
    /// `useDefault: true`: the calendar's default reminders apply.
    UseCalendarDefaults,
    /// `useDefault: false` with the event's own list; an empty list means no reminders at all.
    Custom(Vec<ReminderOverride>),
}

impl EventReminders {
    /// The limits Google enforces, as a message the form can show.
    pub fn validate(&self) -> Result<(), String> {
        let Self::Custom(overrides) = self else {
            return Ok(());
        };
        if overrides.len() > MAX_REMINDER_OVERRIDES {
            return Err(format!(
                "An event can have at most {MAX_REMINDER_OVERRIDES} reminders."
            ));
        }
        if overrides
            .iter()
            .any(|reminder| reminder.minutes_before_start > MAX_REMINDER_MINUTES)
        {
            return Err("A reminder can be at most four weeks before the start.".into());
        }

        Ok(())
    }

    /// The event's own popup lead times in minutes, longest first, without repeats. Empty while the
    /// event follows the calendar's defaults.
    pub fn popup_minutes(&self) -> Vec<u32> {
        match self {
            Self::UseCalendarDefaults => Vec::new(),
            Self::Custom(overrides) => popup_minutes_of(overrides),
        }
    }

    /// These reminders with the popup entries replaced by `popup_minutes`. Email entries are kept
    /// (Brief does not edit them); an event that followed the defaults starts from
    /// `calendar_defaults`, so switching to its own list does not drop a default email reminder.
    pub fn with_popup_minutes(
        &self,
        popup_minutes: &[u32],
        calendar_defaults: &[ReminderOverride],
    ) -> Self {
        let base = match self {
            Self::UseCalendarDefaults => calendar_defaults,
            Self::Custom(overrides) => overrides,
        };
        let mut overrides: Vec<ReminderOverride> = base
            .iter()
            .filter(|reminder| reminder.method == ReminderMethod::Email)
            .copied()
            .collect();
        for minutes_before_start in popup_minutes {
            let popup = ReminderOverride {
                method: ReminderMethod::Popup,
                minutes_before_start: *minutes_before_start,
            };
            if !overrides.contains(&popup) {
                overrides.push(popup);
            }
        }

        Self::Custom(overrides)
    }
}

fn popup_minutes_of(overrides: &[ReminderOverride]) -> Vec<u32> {
    let mut minutes: Vec<u32> = overrides
        .iter()
        .filter(|reminder| reminder.method == ReminderMethod::Popup)
        .map(|reminder| reminder.minutes_before_start)
        .collect();
    minutes.sort_unstable_by(|first, second| second.cmp(first));
    minutes.dedup();

    minutes
}

/// Popup lead times in minutes that apply to an event, longest first.
///
/// - The event's own list when it has one (empty: no reminder at all).
/// - Otherwise the calendar's default popups.
/// - Otherwise, when nothing is known (an event or calendar cached before reminders were read),
///   [`FALLBACK_POPUP_MINUTES`], so an old cache keeps toasting until its next sync fills them in.
pub fn popup_lead_minutes(
    own: Option<&EventReminders>,
    calendar_defaults: Option<&[ReminderOverride]>,
) -> Vec<u32> {
    if let Some(EventReminders::Custom(overrides)) = own {
        return popup_minutes_of(overrides);
    }

    calendar_defaults.map_or_else(|| vec![FALLBACK_POPUP_MINUTES], popup_minutes_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup(minutes_before_start: u32) -> ReminderOverride {
        ReminderOverride {
            method: ReminderMethod::Popup,
            minutes_before_start,
        }
    }

    fn email(minutes_before_start: u32) -> ReminderOverride {
        ReminderOverride {
            method: ReminderMethod::Email,
            minutes_before_start,
        }
    }

    #[test]
    fn google_limits_are_enforced() {
        assert!(EventReminders::UseCalendarDefaults.validate().is_ok());
        assert!(EventReminders::Custom(Vec::new()).validate().is_ok());
        assert!(
            EventReminders::Custom(vec![popup(0), popup(MAX_REMINDER_MINUTES)])
                .validate()
                .is_ok()
        );
        assert!(
            EventReminders::Custom(vec![popup(MAX_REMINDER_MINUTES + 1)])
                .validate()
                .is_err()
        );
        let six: Vec<_> = (0..6).map(popup).collect();
        assert!(EventReminders::Custom(six[..5].to_vec()).validate().is_ok());
        assert!(EventReminders::Custom(six).validate().is_err());
    }

    #[test]
    fn editing_popups_keeps_email_reminders() {
        let own = EventReminders::Custom(vec![popup(10), email(60)]);
        assert_eq!(
            own.with_popup_minutes(&[30, 5], &[]),
            EventReminders::Custom(vec![email(60), popup(30), popup(5)])
        );

        let following = EventReminders::UseCalendarDefaults;
        assert_eq!(
            following.with_popup_minutes(&[15], &[popup(10), email(1440)]),
            EventReminders::Custom(vec![email(1440), popup(15)]),
            "a default email reminder is carried over, the default popup is replaced"
        );
        assert_eq!(
            own.with_popup_minutes(&[], &[]),
            EventReminders::Custom(vec![email(60)])
        );
    }

    #[test]
    fn lead_minutes_follow_own_list_then_calendar_defaults_then_the_fallback() {
        let custom = EventReminders::Custom(vec![popup(10), popup(60), email(5), popup(10)]);
        let defaults = [popup(30)];

        assert_eq!(
            popup_lead_minutes(Some(&custom), Some(&defaults)),
            vec![60, 10]
        );
        assert!(
            popup_lead_minutes(Some(&EventReminders::Custom(Vec::new())), Some(&defaults))
                .is_empty(),
            "an event with no reminders stays silent although its calendar has defaults"
        );
        assert_eq!(
            popup_lead_minutes(Some(&EventReminders::UseCalendarDefaults), Some(&defaults)),
            vec![30]
        );
        assert_eq!(popup_lead_minutes(None, Some(&defaults)), vec![30]);
        assert!(popup_lead_minutes(None, Some(&[email(30)])).is_empty());
        assert_eq!(popup_lead_minutes(None, None), vec![FALLBACK_POPUP_MINUTES]);
    }

    #[test]
    fn reminders_round_trip_through_json() {
        let reminders = EventReminders::Custom(vec![popup(10), email(60)]);
        let text = serde_json::to_string(&reminders).unwrap();

        assert_eq!(
            serde_json::from_str::<EventReminders>(&text).unwrap(),
            reminders
        );
    }
}
