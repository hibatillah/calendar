//! Calendar choices the user made in Brief that Google does not hold: extra display zones, the
//! default calendar of each account, which calendars show reminders in the tray, and calendar
//! colours chosen here. Pure data and rules; `brief-platform` stores it in its own file.

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// How many extra time zones the gutter and the menu can show next to the Windows zone.
pub const MAX_EXTRA_ZONES: usize = 5;
pub const MAX_ZONE_LABEL_CHARS: usize = 32;

/// `account_id/calendar_id`: how views, snapshots and these preferences name a calendar, so a
/// calendar shared between two accounts stays two calendars.
pub fn calendar_key(account_id: &str, calendar_id: &str) -> String {
    format!("{account_id}/{calendar_id}")
}

/// One extra display zone. The primary zone is always the Windows zone and is never in this list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraZone {
    /// IANA name such as `Asia/Tokyo`.
    pub zone_id: String,
    /// What the user calls it; the city part of the id until renamed.
    pub label: String,
}

/// The label a zone gets before the user renames it: `America/New_York` is `New York`.
pub fn default_zone_label(zone_id: &str) -> String {
    zone_id
        .rsplit('/')
        .next()
        .unwrap_or(zone_id)
        .replace('_', " ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferenceError {
    /// A required identifier was empty.
    MissingId,
    UnknownZone,
    ZoneAlreadyListed,
    ZoneNotListed,
    TooManyZones,
    LabelTooLong,
}

impl fmt::Display for PreferenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MissingId => "Choose a calendar first.",
            Self::UnknownZone => "That is not a known time zone.",
            Self::ZoneAlreadyListed => "That time zone is already in the list.",
            Self::ZoneNotListed => "That time zone is not in the list.",
            Self::TooManyZones => "Remove a time zone before adding another.",
            Self::LabelTooLong => "Use a shorter label.",
        })
    }
}

impl std::error::Error for PreferenceError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarPreferences {
    /// Ordered as shown. The primary zone (the Windows zone) is not part of it.
    pub extra_zones: Vec<ExtraZone>,
    /// Per `account_id`: the `calendar_id` new events start in. Ignored when that calendar is
    /// gone or read-only; see the snapshot for the resolved choice.
    pub default_calendar_ids: BTreeMap<String, String>,
    /// [`calendar_key`]s whose events do not toast a reminder. Absent means on.
    pub reminders_off_calendar_keys: BTreeSet<String>,
    /// [`calendar_key`] to the `0xRRGGBB` colour Google confirmed for a calendar chosen in Brief.
    /// Calendars without an entry use their account's colour.
    pub chosen_calendar_colors: BTreeMap<String, u32>,
}

impl CalendarPreferences {
    /// Repairs a hand-edited or damaged file: unique zones, at most [`MAX_EXTRA_ZONES`], labels
    /// within their limit, no empty identifiers.
    pub fn sanitized(mut self) -> Self {
        let mut seen = BTreeSet::new();
        self.extra_zones.retain(|zone| {
            !zone.zone_id.trim().is_empty() && seen.insert(zone.zone_id.trim().to_owned())
        });
        self.extra_zones.truncate(MAX_EXTRA_ZONES);
        for zone in &mut self.extra_zones {
            zone.zone_id = zone.zone_id.trim().to_owned();
            zone.label = zone
                .label
                .trim()
                .chars()
                .take(MAX_ZONE_LABEL_CHARS)
                .collect();
            if zone.label.is_empty() {
                zone.label = default_zone_label(&zone.zone_id);
            }
        }
        self.default_calendar_ids
            .retain(|account_id, calendar_id| !account_id.is_empty() && !calendar_id.is_empty());

        self
    }

    /// Adds a zone at the end. `canonical_zone` turns what the user typed into the IANA name or
    /// says it is not one. An empty `label` takes the default label.
    pub fn add_zone(
        &mut self,
        zone_id: &str,
        label: &str,
        canonical_zone: impl Fn(&str) -> Option<String>,
    ) -> Result<(), PreferenceError> {
        let zone_id = canonical_zone(zone_id.trim()).ok_or(PreferenceError::UnknownZone)?;
        if self.zone_position(&zone_id).is_some() {
            return Err(PreferenceError::ZoneAlreadyListed);
        }
        if self.extra_zones.len() >= MAX_EXTRA_ZONES {
            return Err(PreferenceError::TooManyZones);
        }
        let label = checked_label(label, &zone_id)?;
        self.extra_zones.push(ExtraZone { zone_id, label });

        Ok(())
    }

    /// Gives a listed zone another label; an empty `label` restores the default one.
    pub fn rename_zone(&mut self, zone_id: &str, label: &str) -> Result<(), PreferenceError> {
        let position = self
            .zone_position(zone_id)
            .ok_or(PreferenceError::ZoneNotListed)?;
        self.extra_zones[position].label = checked_label(label, zone_id)?;

        Ok(())
    }

    pub fn remove_zone(&mut self, zone_id: &str) -> Result<(), PreferenceError> {
        let position = self
            .zone_position(zone_id)
            .ok_or(PreferenceError::ZoneNotListed)?;
        self.extra_zones.remove(position);

        Ok(())
    }

    /// Points a listed zone at another IANA zone and keeps its place in the list. The label stays
    /// unless it was the default label of the old zone, which then becomes the new zone's.
    pub fn change_zone(
        &mut self,
        old_zone_id: &str,
        new_zone_id: &str,
        canonical_zone: impl Fn(&str) -> Option<String>,
    ) -> Result<(), PreferenceError> {
        let position = self
            .zone_position(old_zone_id)
            .ok_or(PreferenceError::ZoneNotListed)?;
        let new_zone_id = canonical_zone(new_zone_id.trim()).ok_or(PreferenceError::UnknownZone)?;
        if new_zone_id != old_zone_id && self.zone_position(&new_zone_id).is_some() {
            return Err(PreferenceError::ZoneAlreadyListed);
        }
        let zone = &mut self.extra_zones[position];
        if zone.label == default_zone_label(&zone.zone_id) {
            zone.label = default_zone_label(&new_zone_id);
        }
        zone.zone_id = new_zone_id;

        Ok(())
    }

    fn zone_position(&self, zone_id: &str) -> Option<usize> {
        self.extra_zones
            .iter()
            .position(|zone| zone.zone_id == zone_id)
    }

    /// The stored default, which may name a calendar that no longer exists.
    pub fn default_calendar_id(&self, account_id: &str) -> Option<&str> {
        self.default_calendar_ids
            .get(account_id)
            .map(String::as_str)
    }

    pub fn set_default_calendar(
        &mut self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<(), PreferenceError> {
        if account_id.is_empty() || calendar_id.is_empty() {
            return Err(PreferenceError::MissingId);
        }
        self.default_calendar_ids
            .insert(account_id.to_owned(), calendar_id.to_owned());

        Ok(())
    }

    /// Back to Brief's own pick (the primary writable calendar).
    pub fn clear_default_calendar(&mut self, account_id: &str) {
        self.default_calendar_ids.remove(account_id);
    }

    /// Reminders default to on; only an explicit off is stored.
    pub fn reminders_enabled(&self, account_id: &str, calendar_id: &str) -> bool {
        !self
            .reminders_off_calendar_keys
            .contains(&calendar_key(account_id, calendar_id))
    }

    pub fn set_reminders_enabled(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        enabled: bool,
    ) -> Result<(), PreferenceError> {
        if account_id.is_empty() || calendar_id.is_empty() {
            return Err(PreferenceError::MissingId);
        }
        let key = calendar_key(account_id, calendar_id);
        if enabled {
            self.reminders_off_calendar_keys.remove(&key);
        } else {
            self.reminders_off_calendar_keys.insert(key);
        }

        Ok(())
    }

    pub fn chosen_calendar_color(&self, account_id: &str, calendar_id: &str) -> Option<u32> {
        self.chosen_calendar_colors
            .get(&calendar_key(account_id, calendar_id))
            .copied()
    }

    pub fn set_chosen_calendar_color(&mut self, account_id: &str, calendar_id: &str, rgb: u32) {
        self.chosen_calendar_colors
            .insert(calendar_key(account_id, calendar_id), rgb & 0xffffff);
    }

    /// Disconnect: nothing about the account may outlive it.
    pub fn forget_account(&mut self, account_id: &str) {
        let prefix = format!("{account_id}/");
        self.default_calendar_ids.remove(account_id);
        self.reminders_off_calendar_keys
            .retain(|key| !key.starts_with(&prefix));
        self.chosen_calendar_colors
            .retain(|key, _| !key.starts_with(&prefix));
    }
}

fn checked_label(label: &str, zone_id: &str) -> Result<String, PreferenceError> {
    let label = label.trim();
    if label.chars().count() > MAX_ZONE_LABEL_CHARS {
        return Err(PreferenceError::LabelTooLong);
    }

    Ok(if label.is_empty() {
        default_zone_label(zone_id)
    } else {
        label.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for the IANA database: three known zones, matched case-insensitively.
    fn known(zone_id: &str) -> Option<String> {
        ["Asia/Tokyo", "Europe/London", "America/New_York"]
            .into_iter()
            .find(|known| known.eq_ignore_ascii_case(zone_id))
            .map(str::to_owned)
    }

    #[test]
    fn zones_keep_their_order_and_take_the_city_as_the_default_label() {
        let mut preferences = CalendarPreferences::default();
        preferences.add_zone("asia/tokyo", "", known).unwrap();
        preferences
            .add_zone("America/New_York", "Home", known)
            .unwrap();
        preferences.add_zone("Europe/London", "", known).unwrap();

        let shown: Vec<_> = preferences
            .extra_zones
            .iter()
            .map(|zone| (zone.zone_id.as_str(), zone.label.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Asia/Tokyo", "Tokyo"),
                ("America/New_York", "Home"),
                ("Europe/London", "London")
            ]
        );
        assert_eq!(default_zone_label("America/New_York"), "New York");
    }

    #[test]
    fn a_zone_can_be_renamed_changed_and_removed_in_place() {
        let mut preferences = CalendarPreferences::default();
        preferences.add_zone("Asia/Tokyo", "", known).unwrap();
        preferences
            .add_zone("Europe/London", "Office", known)
            .unwrap();

        preferences.rename_zone("Asia/Tokyo", "Team JP").unwrap();
        assert_eq!(preferences.extra_zones[0].label, "Team JP");
        preferences.rename_zone("Asia/Tokyo", "  ").unwrap();
        assert_eq!(preferences.extra_zones[0].label, "Tokyo");

        // The default label follows the zone; a chosen label stays.
        preferences
            .change_zone("Asia/Tokyo", "America/New_York", known)
            .unwrap();
        preferences
            .change_zone("Europe/London", "Asia/Tokyo", known)
            .unwrap();
        let shown: Vec<_> = preferences
            .extra_zones
            .iter()
            .map(|zone| (zone.zone_id.as_str(), zone.label.as_str()))
            .collect();
        assert_eq!(
            shown,
            [("America/New_York", "New York"), ("Asia/Tokyo", "Office")]
        );

        preferences.remove_zone("America/New_York").unwrap();
        assert_eq!(preferences.extra_zones.len(), 1);
        assert_eq!(preferences.extra_zones[0].zone_id, "Asia/Tokyo");
    }

    #[test]
    fn bad_zone_edits_are_refused_and_change_nothing() {
        let mut preferences = CalendarPreferences::default();
        preferences.add_zone("Asia/Tokyo", "", known).unwrap();
        let before = preferences.clone();

        assert_eq!(
            preferences.add_zone("Mars/Base", "", known),
            Err(PreferenceError::UnknownZone)
        );
        assert_eq!(
            preferences.add_zone("asia/tokyo", "", known),
            Err(PreferenceError::ZoneAlreadyListed)
        );
        assert_eq!(
            preferences.add_zone("Europe/London", &"x".repeat(33), known),
            Err(PreferenceError::LabelTooLong)
        );
        assert_eq!(
            preferences.rename_zone("Europe/London", "x"),
            Err(PreferenceError::ZoneNotListed)
        );
        assert_eq!(
            preferences.remove_zone("Europe/London"),
            Err(PreferenceError::ZoneNotListed)
        );
        assert_eq!(
            preferences.change_zone("Asia/Tokyo", "Mars/Base", known),
            Err(PreferenceError::UnknownZone)
        );
        preferences.add_zone("Europe/London", "", known).unwrap();
        let both = preferences.clone();
        assert_eq!(
            preferences.change_zone("Asia/Tokyo", "Europe/London", known),
            Err(PreferenceError::ZoneAlreadyListed)
        );
        assert_eq!(preferences, both);
        assert_ne!(preferences, before);
    }

    #[test]
    fn the_list_is_capped() {
        let mut preferences = CalendarPreferences::default();
        let accept = |zone: &str| Some(zone.to_owned());
        for index in 0..MAX_EXTRA_ZONES {
            preferences
                .add_zone(&format!("Etc/Zone{index}"), "", accept)
                .unwrap();
        }

        assert_eq!(
            preferences.add_zone("Etc/ZoneX", "", accept),
            Err(PreferenceError::TooManyZones)
        );
    }

    #[test]
    fn reminders_are_on_until_turned_off_and_per_account() {
        let mut preferences = CalendarPreferences::default();
        assert!(preferences.reminders_enabled("one", "work"));

        preferences
            .set_reminders_enabled("one", "work", false)
            .unwrap();
        assert!(!preferences.reminders_enabled("one", "work"));
        // The same calendar id under another account is another calendar.
        assert!(preferences.reminders_enabled("two", "work"));

        preferences
            .set_reminders_enabled("one", "work", true)
            .unwrap();
        assert!(preferences.reminders_off_calendar_keys.is_empty());
        assert_eq!(
            preferences.set_reminders_enabled("", "work", false),
            Err(PreferenceError::MissingId)
        );
    }

    #[test]
    fn the_default_calendar_is_per_account_and_can_be_cleared() {
        let mut preferences = CalendarPreferences::default();
        preferences.set_default_calendar("one", "work").unwrap();
        preferences.set_default_calendar("two", "home").unwrap();

        assert_eq!(preferences.default_calendar_id("one"), Some("work"));
        preferences.set_default_calendar("one", "side").unwrap();
        assert_eq!(preferences.default_calendar_id("one"), Some("side"));
        preferences.clear_default_calendar("one");
        assert_eq!(preferences.default_calendar_id("one"), None);
        assert_eq!(preferences.default_calendar_id("two"), Some("home"));
        assert_eq!(
            preferences.set_default_calendar("one", ""),
            Err(PreferenceError::MissingId)
        );
    }

    #[test]
    fn forgetting_an_account_removes_only_its_entries() {
        let mut preferences = CalendarPreferences::default();
        for account_id in ["one", "one2"] {
            preferences
                .set_default_calendar(account_id, "work")
                .unwrap();
            preferences
                .set_reminders_enabled(account_id, "work", false)
                .unwrap();
            preferences.set_chosen_calendar_color(account_id, "work", 0x112233);
        }

        preferences.forget_account("one");

        assert_eq!(preferences.default_calendar_id("one"), None);
        assert!(preferences.reminders_enabled("one", "work"));
        assert_eq!(preferences.chosen_calendar_color("one", "work"), None);
        assert_eq!(preferences.default_calendar_id("one2"), Some("work"));
        assert!(!preferences.reminders_enabled("one2", "work"));
        assert_eq!(
            preferences.chosen_calendar_color("one2", "work"),
            Some(0x112233)
        );
    }

    #[test]
    fn a_damaged_document_is_repaired_and_unknown_fields_are_ignored() {
        let document = r#"{"extra_zones":[
            {"zone_id":"Asia/Tokyo","label":""},
            {"zone_id":" Asia/Tokyo ","label":"again"},
            {"zone_id":"","label":"empty"},
            {"zone_id":"Europe/London","label":"abcdefghijklmnopqrstuvwxyz0123456789"}],
            "default_calendar_ids":{"one":"work","":"x","two":""},
            "future_field":1}"#;
        let preferences = serde_json::from_str::<CalendarPreferences>(document)
            .unwrap()
            .sanitized();

        assert_eq!(preferences.extra_zones.len(), 2);
        assert_eq!(preferences.extra_zones[0].label, "Tokyo");
        assert_eq!(
            preferences.extra_zones[1].label.chars().count(),
            MAX_ZONE_LABEL_CHARS
        );
        assert_eq!(preferences.default_calendar_ids.len(), 1);

        // A file from before these settings existed is the defaults.
        let empty: CalendarPreferences = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, CalendarPreferences::default());
    }
}
