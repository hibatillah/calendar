//! Calendar and event colours, the default calendar and the tray reminder switch.
//!
//! A calendar colour is saved in Google and kept by the service, so the view only shows the chosen
//! colour while the write runs (`pending_calendar_colors`) and drops it when Google refuses. An
//! event colour goes through the event write path: it is placed optimistically in `writes` and
//! rolled back by `finish_write`.

use super::writes::InFlight;
use super::*;
use crate::service::{
    CalendarColorResult,
    snapshot::{split_calendar_key, split_event_key},
};
use crate::widgets::icon;
use brief_model::{EVENT_COLORS, EventColor, event_color, readable_foreground};
use brief_sync::{CalendarColorRequest, EventColorRequest, WriteError};
use std::collections::{HashMap, HashSet};

/// The eight Google event `colorId`s Brief offers, in hue order: Tomato, Tangerine, Banana, Basil,
/// Peacock, Blueberry, Grape, Graphite. Lavender, Sage and Flamingo are left out because each sits
/// next to another choice (Blueberry, Basil, Tomato). This is the one place that picks them: the
/// event sheet, the event menu and the calendar menu draw `palette_colors`, and calendars without
/// a colour of their own are spread over the same eight. An event that already carries one of the
/// other three ids keeps drawing its colour; the pickers just show no check for it.
pub(super) const PALETTE_COLOR_IDS: [&str; 8] = ["11", "6", "5", "10", "7", "9", "3", "8"];

/// The palette entries of `PALETTE_COLOR_IDS`.
pub(super) fn palette_colors() -> impl Iterator<Item = &'static EventColor> {
    PALETTE_COLOR_IDS.into_iter().filter_map(event_color)
}

/// FNV-1a: a hash that stays the same across runs and Rust versions, so a calendar keeps its
/// colour from one launch to the next.
fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The colour to show for each calendar that has none of its own in Brief. `calendars` are
/// `(calendar key, colour Google reports)`; a calendar whose colour is one of the eight palette
/// colours was chosen in Brief (or is a pending choice, which the caller passes in its place) and
/// is left out of the result. The others take the palette slot of their key's hash and move on to
/// the next free slot only when another calendar of the same account already holds it, so calendars
/// of one account differ while the palette lasts and a calendar added elsewhere changes nothing.
/// Calendars are handled in the order of their hash, then key, so the answer depends only on the
/// set of calendars.
pub(super) fn derived_calendar_colors<'a>(
    calendars: impl IntoIterator<Item = (&'a str, u32)>,
) -> HashMap<String, u32> {
    let palette: Vec<u32> = palette_colors().map(|color| color.rgb).collect();
    let mut by_account: HashMap<&str, Vec<(&str, u32)>> = HashMap::new();
    for (key, color) in calendars {
        let account = split_calendar_key(key).map_or("", |(account, _)| account);
        by_account.entry(account).or_default().push((key, color));
    }
    let mut derived = HashMap::new();
    for (_, mut members) in by_account {
        members.sort_unstable_by_key(|(key, _)| (stable_hash(key), *key));
        let mut taken: HashSet<u32> = members
            .iter()
            .map(|(_, color)| *color)
            .filter(|color| palette.contains(color))
            .collect();
        for (key, color) in members {
            if palette.contains(&color) {
                continue;
            }
            let first = (stable_hash(key) % palette.len() as u64) as usize;
            let chosen = (0..palette.len())
                .map(|step| palette[(first + step) % palette.len()])
                .find(|candidate| !taken.contains(candidate))
                .unwrap_or(palette[first]);
            taken.insert(chosen);
            derived.insert(key.to_owned(), chosen);
        }
    }

    derived
}

/// A calendar colour write that has not been confirmed.
pub(super) struct PendingCalendarColor {
    pub operation_id: String,
    pub calendar_key: String,
    pub account_id: String,
    pub calendar_id: String,
    pub rgb: u32,
    /// Google may or may not have applied it; the colour stays shown and Retry is offered.
    pub unknown: bool,
}

/// One round colour choice; the chosen one carries a check and a ring.
pub(super) fn swatch(
    id: SharedString,
    color: &EventColor,
    selected: bool,
    size: f32,
) -> Stateful<Div> {
    let palette = p();
    let selector = id.clone();

    div()
        .id(id)
        .debug_selector(move || selector.to_string())
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .bg(rgb(crate::theme::tone(color.rgb)))
        .when(selected, |element| {
            element
                .border_2()
                .border_color(rgb(palette.popover))
                .shadow(vec![BoxShadow {
                    color: rgb(crate::theme::tone(color.rgb)).into(),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(1.5),
                    inset: false,
                }])
                .child(icon(
                    "icons/check.svg",
                    size * 0.55,
                    readable_foreground(color.rgb),
                ))
        })
        .hover(|style| style.opacity(0.85))
}

impl Shell {
    /// Rebuilds the derived calendar colours (pending choices count as chosen, so they are not
    /// handed out twice) and recolours the snapshot events that follow their calendar, so the grid
    /// and the sidebar tile agree before any write starts.
    pub(super) fn refresh_derived_colors(&mut self) {
        let pending = &self.pending_calendar_colors;
        self.derived_calendar_colors = derived_calendar_colors(
            self.snapshot
                .accounts
                .iter()
                .flat_map(|account| account.calendars.iter())
                .map(|calendar| {
                    let color = pending
                        .iter()
                        .find(|choice| choice.calendar_key == calendar.key)
                        .map_or(calendar.color, |choice| choice.rgb);
                    (calendar.key.as_str(), color)
                }),
        );
        // Calendars whose shown colour differs from Google's: (Google's, shown). An event that
        // still has Google's colour follows its calendar (`event_color`).
        self.shown_calendar_colors = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .filter_map(|calendar| {
                let shown = self.calendar_color_override(&calendar.key)?;
                (shown != calendar.color).then(|| (calendar.key.clone(), (calendar.color, shown)))
            })
            .collect();
    }

    /// The colour an event is drawn with: its own, or its calendar's shown colour (a pending
    /// choice or the derived one) while it still carries Google's colour for the calendar. A map
    /// lookup of a copied value, so drawing allocates nothing.
    pub(super) fn event_color(&self, event: &CalendarEvent) -> u32 {
        match self.shown_calendar_colors.get(&event.calendar_id) {
            Some(&(google, shown)) if event.color == google => shown,
            _ => event.color,
        }
    }

    /// The colour the sidebar and the grid show for a calendar instead of the one Google reports:
    /// a pending choice, else the derived colour of a calendar with none of its own in Brief.
    /// `None` means the calendar's own colour is shown.
    pub(super) fn calendar_color_override(&self, calendar_key: &str) -> Option<u32> {
        self.pending_calendar_colors
            .iter()
            .find(|pending| pending.calendar_key == calendar_key)
            .map(|pending| pending.rgb)
            .or_else(|| self.derived_calendar_colors.get(calendar_key).copied())
    }

    /// The colour shown for a calendar, whatever its source.
    pub(super) fn calendar_display_color(&self, calendar_key: &str) -> Option<u32> {
        self.calendar_color_override(calendar_key).or_else(|| {
            self.snapshot
                .accounts
                .iter()
                .flat_map(|account| account.calendars.iter())
                .find(|calendar| calendar.key == calendar_key)
                .map(|calendar| calendar.color)
        })
    }

    pub(super) fn calendar_color_pending(
        &self,
        calendar_key: &str,
    ) -> Option<&PendingCalendarColor> {
        self.pending_calendar_colors
            .iter()
            .find(|pending| pending.calendar_key == calendar_key)
    }

    /// Picks a colour for a calendar: shown at once, saved in Google in the background.
    pub(super) fn choose_calendar_color(
        &mut self,
        calendar_key: &str,
        rgb: u32,
        context: &mut Context<Self>,
    ) {
        let Some((account_id, calendar_id)) = split_calendar_key(calendar_key)
            .map(|(account, calendar)| (account.to_owned(), calendar.to_owned()))
        else {
            return;
        };
        if !self
            .snapshot
            .account_extras(&account_id)
            .can_edit_calendar_colors
        {
            return;
        }
        self.pending_calendar_colors
            .retain(|pending| pending.calendar_key != calendar_key);
        let operation_id = uuid::Uuid::new_v4().to_string();
        self.handle.set_calendar_color(CalendarColorRequest {
            account_id: account_id.clone(),
            calendar_id: calendar_id.clone(),
            operation_id: operation_id.clone(),
            rgb,
        });
        self.pending_calendar_colors.push(PendingCalendarColor {
            operation_id,
            calendar_key: calendar_key.to_owned(),
            account_id,
            calendar_id,
            rgb,
            unknown: false,
        });
        self.refresh_derived_colors();
        self.write_notice = None;
        context.notify();
    }

    /// Sends the same colour again after an unconfirmed attempt (harmless when it had applied).
    pub(super) fn retry_calendar_color(&mut self, calendar_key: &str, context: &mut Context<Self>) {
        if let Some(rgb) = self
            .calendar_color_pending(calendar_key)
            .map(|pending| pending.rgb)
        {
            self.choose_calendar_color(calendar_key, rgb, context);
        }
    }

    /// Settles a calendar colour write: confirmed drops the overlay (the snapshot has the colour),
    /// unknown keeps it with a retry, anything else rolls it back and says why.
    pub(super) fn finish_calendar_color(
        &mut self,
        result: CalendarColorResult,
        context: &mut Context<Self>,
    ) {
        let Some(index) = self.pending_calendar_colors.iter().position(|pending| {
            pending.operation_id == result.operation_id
                && pending.account_id == result.account_id
                && pending.calendar_id == result.calendar_id
        }) else {
            return;
        };
        match result.outcome {
            Ok(_) => {
                self.pending_calendar_colors.remove(index);
            }
            Err(WriteError::Unknown) => {
                self.pending_calendar_colors[index].unknown = true;
                self.write_notice = Some(
                    "The calendar colour could not be confirmed. Retry from the calendar menu."
                        .into(),
                );
            }
            Err(error) => {
                self.pending_calendar_colors.remove(index);
                self.write_notice = Some(format!("The calendar colour was not changed. {error}"));
            }
        }
        self.refresh_derived_colors();
        context.notify();
    }

    /// Sets an event's own colour (`None` follows the calendar again). The new colour is placed at
    /// once and the write shares the event write path, so a failure restores the old one.
    pub(super) fn choose_event_color(
        &mut self,
        event: &CalendarEvent,
        color_id: Option<&'static str>,
        context: &mut Context<Self>,
    ) {
        if !self.can_write(event) || event.revision < 0 {
            return;
        }
        let Some((account_id, calendar_id, raw_id)) = split_event_key(&event.event_id)
            .map(|(a, c, e)| (a.to_owned(), c.to_owned(), e.to_owned()))
        else {
            return;
        };
        if self.is_saving(&event.event_id) {
            self.write_notice =
                Some("Wait for the previous change to this event to finish.".into());
            context.notify();
            return;
        }
        let color = match color_id.and_then(event_color) {
            Some(chosen) => chosen.rgb,
            None => self
                .calendar_display_color(&event.calendar_id)
                .unwrap_or(event.color),
        };
        let operation_id = uuid::Uuid::new_v4().to_string();
        self.handle.set_event_color(EventColorRequest {
            account_id,
            calendar_id,
            operation_id: operation_id.clone(),
            event_id: raw_id,
            color_id: color_id.map(str::to_owned),
            expected_revision: event.revision,
        });
        self.writes.push(InFlight {
            operation_id,
            event_key: event.event_id.clone(),
            placement: Some(CalendarEvent {
                color,
                ..event.clone()
            }),
            expected_revision: event.revision,
            unknown: false,
        });
        self.write_notice = None;
        context.notify();
    }

    pub(super) fn make_default_calendar(&mut self, calendar_key: &str) {
        if let Some((account_id, calendar_id)) = split_calendar_key(calendar_key)
            && let Err(reason) = self.handle.set_default_calendar(account_id, calendar_id)
        {
            self.write_notice = Some(reason);
        }
    }

    pub(super) fn toggle_calendar_reminders(&mut self, calendar_key: &str) {
        let enabled = !self.snapshot.calendar_extras(calendar_key).show_reminders;
        if let Some((account_id, calendar_id)) = split_calendar_key(calendar_key)
            && let Err(reason) =
                self.handle
                    .set_calendar_reminders(account_id, calendar_id, enabled)
        {
            self.write_notice = Some(reason);
        }
    }

    /// The Google name of a palette colour, for the caption in the calendar menu.
    pub(super) fn colour_name(rgb: u32) -> &'static str {
        EVENT_COLORS
            .iter()
            .find(|color| color.rgb == rgb)
            .map_or("Custom", |color| color.name)
    }
}

#[cfg(test)]
mod tests {
    use super::{PALETTE_COLOR_IDS, Shell, derived_calendar_colors, palette_colors};
    use core::prelude::v1::test;

    #[test]
    fn the_palette_is_eight_distinct_google_colours_and_the_others_still_resolve() {
        assert_eq!(palette_colors().count(), 8);
        let rgbs: std::collections::HashSet<u32> =
            palette_colors().map(|color| color.rgb).collect();
        assert_eq!(rgbs.len(), 8);
        // Lavender, Sage and Flamingo are not offered but are still known colours.
        for left_out in ["1", "2", "4"] {
            assert!(!PALETTE_COLOR_IDS.contains(&left_out));
            assert!(brief_model::event_color(left_out).is_some());
        }
    }

    #[test]
    fn calendars_without_a_colour_of_their_own_get_a_stable_spread_of_palette_colours() {
        // Google's default colour for every calendar of the account.
        let google_default = 0x9fe1e7;
        let keys: Vec<String> = (0..6)
            .map(|index| format!("account/calendar-{index}"))
            .collect();
        let input = || keys.iter().map(|key| (key.as_str(), google_default));
        let first = derived_calendar_colors(input());
        let again = derived_calendar_colors(input().collect::<Vec<_>>().into_iter().rev());
        assert_eq!(
            first, again,
            "the answer does not depend on the order or the launch"
        );
        let palette: Vec<u32> = palette_colors().map(|color| color.rgb).collect();
        assert!(first.values().all(|color| palette.contains(color)));
        let distinct: std::collections::HashSet<_> = first.values().collect();
        assert_eq!(
            distinct.len(),
            6,
            "six calendars of one account all differ: {first:?}"
        );
        // Another account hashes on its own keys and does not have to avoid the first one.
        assert!(
            derived_calendar_colors([("other/calendar-0", google_default)])
                .contains_key("other/calendar-0")
        );
    }

    #[test]
    fn an_unrelated_calendar_never_moves_a_colour_and_a_same_account_one_moves_at_most_one() {
        let google_default = 0x9fe1e7;
        let base: Vec<String> = (0..4).map(|index| format!("account/cal-{index}")).collect();
        let colors_of = |keys: &[String]| {
            derived_calendar_colors(keys.iter().map(|key| (key.as_str(), google_default)))
        };
        let before = colors_of(&base);

        // Calendars of other accounts only change themselves.
        let mut with_other = base.clone();
        with_other.extend((0..5).map(|index| format!("other/cal-{index}")));
        let after = colors_of(&with_other);
        for key in &base {
            assert_eq!(before[key], after[key], "{key} moved");
        }

        // A same-account newcomer either takes a free slot or collides; at most one moves.
        for index in 10..40 {
            let mut grown = base.clone();
            grown.push(format!("account/new-{index}"));
            let after = colors_of(&grown);
            let moved = base
                .iter()
                .filter(|key| before[*key] != after[*key])
                .count();
            assert!(moved <= 1, "new-{index} moved {moved} calendars");
        }
    }

    #[test]
    fn a_pending_choice_counts_as_taken() {
        let google_default = 0x9fe1e7;
        let chosen = palette_colors().next().unwrap().rgb;
        let keys: Vec<String> = (0..7).map(|index| format!("account/cal-{index}")).collect();
        let colors = derived_calendar_colors(keys.iter().enumerate().map(|(index, key)| {
            (
                key.as_str(),
                if index == 0 { chosen } else { google_default },
            )
        }));
        assert!(!colors.contains_key(&keys[0]));
        assert!(
            colors.values().all(|color| *color != chosen),
            "the pending colour is not handed out again: {colors:?}"
        );
    }

    #[test]
    fn a_colour_chosen_in_brief_wins_and_is_not_taken_twice() {
        let chosen = 0x5484ed;
        let colors = derived_calendar_colors([
            ("account/work", chosen),
            ("account/home", 0x9fe1e7),
            ("account/family", 0x9fe1e7),
        ]);
        assert!(
            !colors.contains_key("account/work"),
            "the chosen colour is not replaced"
        );
        assert!(colors.values().all(|color| *color != chosen));
        assert_ne!(colors["account/home"], colors["account/family"]);
    }

    #[test]
    fn more_calendars_than_colours_still_each_get_a_palette_colour() {
        let keys: Vec<String> = (0..12).map(|index| format!("account/c{index}")).collect();
        let colors = derived_calendar_colors(keys.iter().map(|key| (key.as_str(), 0x123456)));
        assert_eq!(colors.len(), 12);
    }

    #[test]
    fn a_known_colour_has_its_google_name_and_others_are_custom() {
        assert_eq!(Shell::colour_name(0x5484ed), "Blueberry");
        assert_eq!(Shell::colour_name(0x123456), "Custom");
    }
}
