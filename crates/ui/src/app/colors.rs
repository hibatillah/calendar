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
        .bg(rgb(color.rgb))
        .when(selected, |element| {
            element
                .border_2()
                .border_color(rgb(palette.popover))
                .shadow(vec![BoxShadow {
                    color: rgb(color.rgb).into(),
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
    /// The colour the sidebar and the grid show for a calendar: a pending choice wins.
    pub(super) fn calendar_color_override(&self, calendar_key: &str) -> Option<u32> {
        self.pending_calendar_colors
            .iter()
            .find(|pending| pending.calendar_key == calendar_key)
            .map(|pending| pending.rgb)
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
        context.notify();
    }

    /// Events recoloured by a pending calendar colour (those without a colour of their own).
    pub(super) fn recolor_for_pending(&self, events: &mut [CalendarEvent]) {
        for event in events {
            let Some((account_id, calendar_id, _)) = split_event_key(&event.event_id) else {
                continue;
            };
            let key = brief_model::calendar_key(account_id, calendar_id);
            if self.snapshot.event_color_id(&event.event_id).is_none()
                && let Some(rgb) = self.calendar_color_override(&key)
            {
                event.color = rgb;
            }
        }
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
                .snapshot
                .accounts
                .iter()
                .flat_map(|account| account.calendars.iter())
                .find(|calendar| calendar.key == event.calendar_id)
                .map_or(event.color, |calendar| calendar.color),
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
    use super::Shell;

    #[test]
    fn a_known_colour_has_its_google_name_and_others_are_custom() {
        assert_eq!(Shell::colour_name(0x5484ed), "Blueberry");
        assert_eq!(Shell::colour_name(0x123456), "Custom");
    }
}
