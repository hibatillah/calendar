//! Shared identifiers and account types. Pure: no GUI, HTTP or storage.

use serde::{Deserialize, Serialize};

mod colors;
mod event_fields;
mod preferences;
mod reminders;

pub use colors::{
    EVENT_COLORS, EventColor, event_color, hex_color, parse_hex_color, readable_foreground,
};
pub use event_fields::{
    Attendee, AttendeeDiff, Availability, Conference, EditScope, EventDetails,
    MAX_STORED_ATTENDEES, MeetChange, ResponseStatus, SendUpdates, Visibility, diff_attendees,
    is_plausible_email, merged_attendees, series_attendees,
};
pub use preferences::{
    CalendarPreferences, ExtraZone, MAX_EXTRA_ZONES, MAX_ZONE_LABEL_CHARS, PreferenceError,
    calendar_key, default_zone_label,
};
pub use reminders::{
    EventReminders, FALLBACK_POPUP_MINUTES, MAX_REMINDER_MINUTES, MAX_REMINDER_OVERRIDES,
    ReminderMethod, ReminderOverride, popup_lead_minutes,
};

/// Where an account stands with Google. `NeedsReconnect` is set only when the refresh token is
/// rejected; network errors never change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountState {
    Connected,
    NeedsReconnect,
    Removing,
}

/// Scopes Google actually granted, derived from the stored grant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    pub calendar_list: bool,
    pub calendar_events: bool,
}

impl Grants {
    pub fn calendar_ready(self) -> bool {
        self.calendar_list && self.calendar_events
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Google `sub`. Every other identifier is prefixed with it.
    pub account_id: String,
    pub email: String,
    pub name: String,
    pub state: AccountState,
    pub grants: Grants,
    pub calendar_enabled: bool,
    /// Index into [`ACCOUNT_PALETTE`]; events of the account use it.
    pub color_index: usize,
}

impl Account {
    pub fn calendar_active(&self) -> bool {
        self.calendar_enabled
            && self.grants.calendar_ready()
            && self.state == AccountState::Connected
    }

    pub fn color(&self) -> u32 {
        account_color(self.color_index)
    }

    /// One or two capital letters for avatar tiles.
    pub fn initials(&self) -> String {
        initials(if self.name.trim().is_empty() {
            &self.email
        } else {
            &self.name
        })
    }
}

/// Fixed Monochrome-compatible palette (dark-theme event colours); the canvas mixes these into the
/// background for event blocks. Assigned at account creation, editable in Settings.
pub const ACCOUNT_PALETTE: [u32; 8] = [
    0x51a2ff, // blue
    0x4ade80, // green
    0xfb923c, // orange
    0xc084fc, // purple
    0x2dd4bf, // teal
    0xf472b6, // pink
    0xfbbf24, // amber
    0x94a3b8, // gray
];

pub fn account_color(index: usize) -> u32 {
    ACCOUNT_PALETTE[index % ACCOUNT_PALETTE.len()]
}

/// The first free palette slot, so a new account never repeats a colour until all are used.
pub fn next_color_index(accounts: &[Account]) -> usize {
    (0..ACCOUNT_PALETTE.len())
        .find(|index| {
            accounts
                .iter()
                .all(|account| account.color_index % ACCOUNT_PALETTE.len() != *index)
        })
        .unwrap_or(accounts.len() % ACCOUNT_PALETTE.len())
}

pub fn initials(text: &str) -> String {
    let mut letters: Vec<char> = text
        .split(|character: char| !character.is_alphanumeric())
        .filter_map(|part| part.chars().next())
        .take(2)
        .collect();
    if letters.is_empty() {
        letters.push('?');
    }

    letters.into_iter().flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(account_id: &str, color_index: usize) -> Account {
        Account {
            account_id: account_id.into(),
            email: format!("{account_id}@example.com"),
            name: String::new(),
            state: AccountState::Connected,
            grants: Grants {
                calendar_list: true,
                calendar_events: true,
            },
            calendar_enabled: true,
            color_index,
        }
    }

    #[test]
    fn a_new_account_takes_the_first_unused_colour() {
        let accounts = [account("a", 0), account("b", 2)];

        assert_eq!(next_color_index(&accounts), 1);
    }

    #[test]
    fn initials_use_the_name_or_the_email_local_part() {
        assert_eq!(initials("Habib Hibatillah"), "HH");
        assert_eq!(initials("work@example.com"), "WE");
        assert_eq!(initials(""), "?");
    }
}
