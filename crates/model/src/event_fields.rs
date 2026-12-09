//! The parts of a Google event beyond what the grid draws (guests, availability, visibility, a
//! video link) and the choices a save can make about them. Pure rules shared by the cache, the
//! write path and the event sheet.

use serde::{Deserialize, Serialize};

/// A guest list longer than this is not kept in the cache (recurring meetings repeat it per
/// occurrence); such an event reports `attendees_omitted` and its guests cannot be edited here.
pub const MAX_STORED_ATTENDEES: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResponseStatus {
    #[default]
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
}

impl ResponseStatus {
    /// Google's `responseStatus`; a value this build does not know is "needs action".
    pub fn from_google(value: &str) -> Self {
        match value {
            "accepted" => Self::Accepted,
            "declined" => Self::Declined,
            "tentative" => Self::Tentative,
            _ => Self::NeedsAction,
        }
    }

    pub fn google_name(self) -> &'static str {
        match self {
            Self::NeedsAction => "needsAction",
            Self::Accepted => "accepted",
            Self::Declined => "declined",
            Self::Tentative => "tentative",
        }
    }
}

/// One guest of an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attendee {
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub response: ResponseStatus,
    /// The organizer's own entry; it cannot be removed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub organizer: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    /// The entry of the account that reads the event.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_self: bool,
    /// A room or other resource rather than a person.
    #[serde(default, skip_serializing_if = "is_false")]
    pub resource: bool,
    /// The note the guest left with their answer. Kept so a patch that replaces the list does not
    /// erase it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// How many more people the guest says they bring.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub additional_guests: u32,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
fn is_false(value: &bool) -> bool {
    !value
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_default_value<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

impl Attendee {
    /// A guest that is being added: no answer yet.
    pub fn invitee(email: &str, display_name: Option<&str>) -> Self {
        Self {
            email: email.trim().to_owned(),
            display_name: display_name
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            response: ResponseStatus::NeedsAction,
            organizer: false,
            optional: false,
            is_self: false,
            resource: false,
            comment: None,
            additional_guests: 0,
        }
    }

    /// An entry a save cannot take off the list: the organizer's, the account's own and a room.
    /// Removing the organizer is refused by Google, the account's own entry is its answer to the
    /// event, and a room cannot be added again through the API once it is gone.
    pub fn is_fixed(&self) -> bool {
        self.organizer || self.is_self || self.resource
    }

    /// The name to show: the display name, else the address.
    pub fn label(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.email)
    }
}

/// Whether `email` looks like an address Google would accept: one `@`, text on both sides, a dot
/// in the domain, no spaces. Google does the final check.
pub fn is_plausible_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };

    email.len() <= 254
        && !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.chars().any(|character| character.is_whitespace())
}

fn same_address(first: &str, second: &str) -> bool {
    first.trim().eq_ignore_ascii_case(second.trim())
}

/// Who a save adds and removes, by address (compared without regard to case). An entry that
/// cannot be taken off the list ([`Attendee::is_fixed`]) is never in `removed`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttendeeDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl AttendeeDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

pub fn diff_attendees(current: &[Attendee], wanted: &[Attendee]) -> AttendeeDiff {
    let missing_from = |list: &[Attendee], attendee: &Attendee| {
        !list
            .iter()
            .any(|other| same_address(&other.email, &attendee.email))
    };

    AttendeeDiff {
        added: wanted
            .iter()
            .filter(|attendee| missing_from(current, attendee))
            .map(|attendee| attendee.email.clone())
            .collect(),
        removed: current
            .iter()
            .filter(|attendee| !attendee.is_fixed() && missing_from(wanted, attendee))
            .map(|attendee| attendee.email.clone())
            .collect(),
    }
}

/// The guest list to send for `wanted`, in its order, without repeats. A guest already on the
/// event keeps what Google told us about them (answer, note, organizer, resource); only the
/// optional flag and the display name follow `wanted`. A new address becomes a plain invitee. An
/// entry of `current` that cannot be taken off ([`Attendee::is_fixed`]) stays even when `wanted`
/// leaves it out, so a list built without the organizer neither drops them nor looks like a
/// change to the guests. Google replaces the whole list on a patch, so this is the complete list,
/// never only the changes.
pub fn merged_attendees(current: &[Attendee], wanted: &[Attendee]) -> Vec<Attendee> {
    let mut merged: Vec<Attendee> = current
        .iter()
        .filter(|existing| {
            existing.is_fixed()
                && !wanted
                    .iter()
                    .any(|attendee| same_address(&attendee.email, &existing.email))
        })
        .cloned()
        .collect();
    for attendee in wanted {
        if merged
            .iter()
            .any(|kept| same_address(&kept.email, &attendee.email))
        {
            continue;
        }
        let entry = match current
            .iter()
            .find(|existing| same_address(&existing.email, &attendee.email))
        {
            Some(existing) => Attendee {
                display_name: attendee
                    .display_name
                    .clone()
                    .or_else(|| existing.display_name.clone()),
                optional: attendee.optional,
                ..existing.clone()
            },
            None => Attendee {
                optional: attendee.optional,
                ..Attendee::invitee(&attendee.email, attendee.display_name.as_deref())
            },
        };
        merged.push(entry);
    }

    merged
}

/// The guest list a series master gets when the user changed the guests on one of its occurrences
/// and chose "all events": the master's own list with the same guests added and removed. `None`
/// when `wanted` changes nothing against `occurrence` (no guest added or removed, no optional
/// flag changed), so the master's list is not sent at all: an occurrence that differs from its
/// master (a guest taken off for one day) must not push its list onto the series.
pub fn series_attendees(
    occurrence: &[Attendee],
    master: &[Attendee],
    wanted: &[Attendee],
) -> Option<Vec<Attendee>> {
    let diff = diff_attendees(occurrence, wanted);
    let find_in = |list: &[Attendee], email: &str| {
        list.iter()
            .find(|attendee| same_address(&attendee.email, email))
            .cloned()
    };
    let flags_changed = wanted.iter().any(|attendee| {
        find_in(occurrence, &attendee.email).is_some_and(|held| held.optional != attendee.optional)
    });
    if diff.is_empty() && !flags_changed {
        return None;
    }
    let mut target: Vec<Attendee> = master
        .iter()
        .filter(|attendee| {
            !diff
                .removed
                .iter()
                .any(|email| same_address(email, &attendee.email))
        })
        .map(|attendee| match find_in(wanted, &attendee.email) {
            Some(asked) => Attendee {
                optional: asked.optional,
                ..attendee.clone()
            },
            None => attendee.clone(),
        })
        .collect();
    for email in &diff.added {
        if find_in(&target, email).is_none() {
            target.extend(find_in(wanted, email));
        }
    }

    Some(merged_attendees(master, &target))
}

/// Whether the event blocks time (Google's `transparency`: `opaque` or `transparent`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Availability {
    #[default]
    Busy,
    Free,
}

impl Availability {
    pub fn from_google(value: &str) -> Self {
        if value == "transparent" {
            Self::Free
        } else {
            Self::Busy
        }
    }

    pub fn google_name(self) -> &'static str {
        match self {
            Self::Busy => "opaque",
            Self::Free => "transparent",
        }
    }
}

/// Who sees the event's details (Google's `visibility`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Visibility {
    #[default]
    Default,
    Public,
    Private,
}

impl Visibility {
    /// `confidential` is Google's old name for private and reads as such.
    pub fn from_google(value: &str) -> Self {
        match value {
            "public" => Self::Public,
            "private" | "confidential" => Self::Private,
            _ => Self::Default,
        }
    }

    pub fn google_name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Public => "public",
            Self::Private => "private",
        }
    }
}

/// A video conference that is not Google Meet (an add-on's link).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conference {
    pub name: String,
    pub link: String,
}

/// What Google reports for an event besides its title, time and place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDetails {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attendees: Vec<Attendee>,
    /// The guest list is not complete here (Google left guests out, or there are more than
    /// [`MAX_STORED_ATTENDEES`]): it is shown as unavailable and cannot be edited.
    #[serde(default, skip_serializing_if = "is_false")]
    pub attendees_omitted: bool,
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub availability: Availability,
    #[serde(default, skip_serializing_if = "is_default_value")]
    pub visibility: Visibility,
    /// The Google Meet link (`hangoutLink`, or the video entry point of a Meet conference).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meet_link: Option<String>,
    /// A Meet was asked for and Google has not finished creating it; a later sync fills the link in.
    #[serde(default, skip_serializing_if = "is_false")]
    pub meet_pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_conference: Option<Conference>,
    /// The organizer's address, when Google reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organizer_email: Option<String>,
    /// The account that reads the event is its organizer.
    #[serde(default, skip_serializing_if = "is_false")]
    pub organizer_is_self: bool,
    /// The `recurrence` lines. Only a series master has them, and masters are never cached as
    /// events: this is how a read of the master (or the answer to a write) is told apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recurrence: Vec<String>,
}

impl EventDetails {
    /// Nothing but the defaults: the cache stores no row for it.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn is_series_master(&self) -> bool {
        !self.recurrence.is_empty()
    }
}

/// Who Google tells about a save (`sendUpdates`). The sheet asks the user on each save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SendUpdates {
    /// Every guest gets the invitation or update.
    All,
    /// Nobody is told.
    None,
}

impl SendUpdates {
    pub fn google_name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::None => "none",
        }
    }
}

/// Add a Google Meet to the event, or remove the one it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetChange {
    Add,
    Remove,
}

/// Which events of a repeating series a save changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditScope {
    /// This event, or this one occurrence of a series (an exception that keeps its own id).
    #[default]
    ThisEvent,
    /// Every event of the series: the series master is patched. Times and the time zone of the
    /// series cannot be changed this way.
    AllInSeries,
}

#[cfg(test)]
mod tests;
