//! Calendar grid pointer feedback: the hovered half-hour slot, the tooltip of a drag, and the
//! selection of several events with the bar that acts on all of them.

use super::preferences::ClockFormat;
use super::*;
use crate::theme::{RADIUS_LG, RADIUS_MD};
use crate::widgets::{danger_button, overlay_shadow, secondary_button};
use writes::Action;

/// Slots the hover highlight snaps to.
const SLOT_MINUTES: u32 = 30;

/// The day column and half-hour a point is over. `x` is measured from the left edge of the first
/// day column (negative over the gutter), `y` from the top of the 24-hour grid.
pub(super) fn slot_at(
    x: f32,
    y: f32,
    day_width: f32,
    hour_height: f32,
    last_day: i64,
) -> Option<(i64, u32)> {
    if x < 0.0 || y < 0.0 || day_width <= 0.0 {
        return None;
    }
    let day = (x / day_width).floor() as i64;
    let minute = (y * 60.0 / hour_height / SLOT_MINUTES as f32).floor() as u32 * SLOT_MINUTES;
    (day <= last_day && minute < 1440).then_some((day, minute))
}

/// Where the drag tooltip goes: `left` and `top` moved so a tooltip of `text_chars` characters
/// stays inside a grid of `grid_width` x `grid_height`. Width is estimated from the character
/// count (11.5 px text), which is enough to keep it off the edges.
pub(super) fn clamp_tooltip(
    left: f32,
    top: f32,
    text_chars: usize,
    grid_width: f32,
    grid_height: f32,
) -> (f32, f32) {
    const HEIGHT: f32 = 22.0;
    const MARGIN: f32 = 2.0;
    let width = text_chars as f32 * 6.6 + 16.0;
    let right_limit = (grid_width - width - MARGIN).max(MARGIN);
    let bottom_limit = (grid_height - HEIGHT - MARGIN).max(MARGIN);

    (
        left.clamp(MARGIN, right_limit),
        top.clamp(MARGIN, bottom_limit),
    )
}

/// "1 h 30 min", "45 min" or "2 h".
pub(super) fn duration_text(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The text of a drag tooltip: where a moved event lands ("Wed Dec 9 · 1–2 PM") or the length of a
/// new or resized one ("10 AM–11:30 AM · 1 h 30 min").
pub(super) fn drag_tooltip(
    clock: ClockFormat,
    timezone: Tz,
    event: &CalendarEvent,
    moving: bool,
) -> String {
    let start = event.start.with_timezone(&timezone);
    let end = event.end.with_timezone(&timezone);
    let range = clock.range(&start, &end);
    if moving {
        format!("{} · {range}", start.format("%a %b %-d"))
    } else {
        format!("{range} · {}", duration_text((end - start).num_minutes()))
    }
}

/// "3 events selected".
pub(super) fn selection_text(count: usize) -> String {
    format!(
        "{count} event{} selected",
        if count == 1 { "" } else { "s" }
    )
}

impl Shell {
    /// Follows the pointer over the grid when no drag runs; a change of slot redraws, nothing else.
    pub(super) fn update_hover_slot(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        let over_grid = self.module == Module::Calendar
            && self.view != GridView::Month
            && !self.settings_open
            && !self.modal_open()
            && self.selected.is_none()
            && self.event_menu.is_none()
            && self.calendar_menu.is_none()
            && !self.calendar_layer_open();
        let slot = over_grid
            .then(|| {
                let bounds = self.scroll.bounds();
                if !bounds.contains(&position) {
                    return None;
                }
                let day_width = self.day_width(window);
                let x = f32::from(position.x - bounds.origin.x) - self.gutter_width()
                    + self.horizontal_fraction * day_width;
                let y = f32::from(position.y - bounds.origin.y - self.scroll.offset().y);

                // A partly visible column at the right edge counts too: it is drawn, and the
                // pointer being inside the grid already bounds `x`.
                slot_at(x, y, day_width, self.hour_height(), self.visible_days())
            })
            .flatten();
        if slot != self.hover_slot {
            self.hover_slot = slot;
            context.notify();
        }
    }

    /// Adds or removes an event from the multi-selection (Ctrl+click).
    pub(super) fn toggle_multi_selection(&mut self, event_id: &str, context: &mut Context<Self>) {
        // The open editor stays selected (and visible) until it is saved or cancelled.
        if self.editor.is_some() {
            return;
        }
        if let Some(index) = self.multi_selected.iter().position(|id| id == event_id) {
            self.multi_selected.remove(index);
        } else {
            self.multi_selected.push(event_id.to_owned());
        }
        self.selected = None;
        context.notify();
    }

    pub(super) fn clear_multi_selection(&mut self, context: &mut Context<Self>) {
        if !self.multi_selected.is_empty() {
            self.multi_selected.clear();
            context.notify();
        }
    }

    fn multi_selected_events(&self) -> Vec<CalendarEvent> {
        self.events()
            .iter()
            .filter(|event| self.multi_selected.contains(&event.event_id))
            .cloned()
            .collect()
    }

    /// How many selected events exist in the current events; ids of deleted, hidden or scrolled
    /// away events do not count. The bar shows only while it is above zero (and not in Month).
    pub(super) fn selection_count(&self) -> usize {
        if self.multi_selected.is_empty() || self.view == GridView::Month {
            return 0;
        }

        self.multi_selected_events().len()
    }

    /// Copies every selected event at the same time, in its own calendar when that is writable,
    /// otherwise in the first writable one. Each copy is a write of its own; one that fails keeps
    /// its event selected and the others still go.
    pub(super) fn duplicate_selection(&mut self, context: &mut Context<Self>) {
        let mut failure = None;
        for event in self.multi_selected_events() {
            let event_id = event.event_id.clone();
            let mut copy = event;
            copy.event_id = uuid::Uuid::new_v4().to_string();
            copy.revision = -1;
            copy.read_only = false;
            if !self
                .writable_calendars()
                .any(|calendar| calendar.key == copy.calendar_id)
                && let Some((key, color)) = self
                    .writable_calendars()
                    .next()
                    .map(|calendar| (calendar.key.clone(), calendar.color))
            {
                copy.calendar_id = key;
                copy.color = color;
            }
            match self.submit(Action::Create(copy), context) {
                Ok(_) => self.multi_selected.retain(|id| *id != event_id),
                Err(reason) => failure = Some(reason),
            }
        }
        if failure.is_some() {
            self.write_notice = failure;
        }
        context.notify();
    }

    /// Deletes the selected events the user may change, as a single delete would: an occurrence
    /// of a repeating event asks first (one at a time, the others stay selected), and only the
    /// "This event" scope exists. A delete that fails or cannot be done keeps its event selected
    /// and the rest still go.
    pub(super) fn delete_selection(&mut self, context: &mut Context<Self>) {
        let mut failure = None;
        let mut asking = false;
        for event in self.multi_selected_events() {
            if !self.can_write(&event) {
                failure = Some("A selected event is read-only and was not deleted.".to_owned());
                continue;
            }
            if self.snapshot.recurring.contains(&event.event_id) {
                if !asking {
                    asking = true;
                    self.delete_confirm = Some(event);
                }
                continue;
            }
            let event_id = event.event_id.clone();
            match self.submit(Action::Delete(event), context) {
                Ok(_) => self.multi_selected.retain(|id| *id != event_id),
                Err(reason) => failure = Some(reason),
            }
        }
        if failure.is_some() {
            self.write_notice = failure;
        }
        context.notify();
    }

    /// The bar at the bottom of the grid: "3 events selected", Duplicate, Delete and a clear button.
    pub(super) fn selection_bar(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let count = self.selection_count();

        div()
            .id("selection-bar")
            .debug_selector(|| "selection-bar".into())
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .h(px(40.0))
                    .pl(px(14.0))
                    .pr(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(RADIUS_LG))
                    .bg(rgb(palette.popover))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .shadow(overlay_shadow())
                    .text_size(px(13.0))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(selection_text(count)),
                    )
                    .child(
                        secondary_button("selection-duplicate", "Duplicate").on_click(
                            context.listener(|app, _, _, context| app.duplicate_selection(context)),
                        ),
                    )
                    .child(danger_button("selection-delete", "Delete").on_click(
                        context.listener(|app, _, _, context| app.delete_selection(context)),
                    ))
                    .child(
                        div()
                            .id("selection-clear")
                            .h(px(26.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded(px(RADIUS_MD))
                            .cursor_pointer()
                            .text_color(rgb(palette.muted))
                            .hover(|style| style.bg(rgb(palette.hover)))
                            .child("Clear")
                            .on_click(
                                context.listener(|app, _, _, context| {
                                    app.clear_multi_selection(context)
                                }),
                            ),
                    ),
            )
    }

    /// The tooltip text of the running drag, with the event it describes.
    pub(super) fn drag_feedback(&self) -> Option<(CalendarEvent, String, bool)> {
        let gesture = self.gesture.as_ref()?;
        let preview = gesture.preview.as_ref()?;
        let moving = gesture.is_move();

        Some((
            preview.clone(),
            drag_tooltip(self.preferences.clock, self.timezone, preview, moving),
            moving,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{clamp_tooltip, drag_tooltip, duration_text, selection_text, slot_at};
    use crate::app::preferences::ClockFormat;
    use brief_calendar::CalendarEvent;
    use chrono::{TimeZone, Utc};
    use core::prelude::v1::test;

    #[test]
    fn a_point_maps_to_a_day_and_a_half_hour_and_the_gutter_maps_to_none() {
        // 100 px day columns, 48 px per hour.
        assert_eq!(slot_at(10.0, 0.0, 100.0, 48.0, 6), Some((0, 0)));
        assert_eq!(
            slot_at(150.0, 48.0 * 9.0 + 30.0, 100.0, 48.0, 6),
            Some((1, 570))
        );
        assert_eq!(
            slot_at(150.0, 48.0 * 9.0 + 12.0, 100.0, 48.0, 6),
            Some((1, 540))
        );
        assert_eq!(slot_at(150.0, 48.0 * 9.5, 100.0, 48.0, 6), Some((1, 570)));
        assert_eq!(slot_at(-3.0, 40.0, 100.0, 48.0, 6), None);
        assert_eq!(slot_at(750.0, 40.0, 100.0, 48.0, 6), None);
        assert_eq!(slot_at(10.0, 48.0 * 24.0 + 1.0, 100.0, 48.0, 6), None);
    }

    #[test]
    fn lengths_and_drag_tooltips_read_like_the_boards() {
        assert_eq!(duration_text(90), "1 h 30 min");
        assert_eq!(duration_text(45), "45 min");
        assert_eq!(duration_text(120), "2 h");

        let event = |hour: u32, minute: u32, length: i64| {
            let start = Utc.with_ymd_and_hms(2026, 12, 9, hour, minute, 0).unwrap();
            CalendarEvent {
                event_id: "e".into(),
                calendar_id: "c".into(),
                title: String::new(),
                start,
                end: start + chrono::Duration::minutes(length),
                timezone: "UTC".into(),
                all_day: false,
                description: String::new(),
                location: String::new(),
                color: 0,
                revision: 0,
                read_only: false,
            }
        };
        assert_eq!(
            drag_tooltip(
                ClockFormat::Hours12,
                chrono_tz::UTC,
                &event(10, 0, 90),
                false
            ),
            "10 AM–11:30 AM · 1 h 30 min"
        );
        assert_eq!(
            drag_tooltip(
                ClockFormat::Hours12,
                chrono_tz::UTC,
                &event(13, 0, 60),
                true
            ),
            "Wed Dec 9 · 1 PM–2 PM"
        );
    }

    #[test]
    fn the_drag_tooltip_stays_inside_the_grid() {
        // 28 characters is about 200 px: a block at the last column of a 700 px grid moves left.
        let (left, top) = clamp_tooltip(640.0, -20.0, 28, 700.0, 1152.0);
        assert!(left + 28.0 * 6.6 + 16.0 <= 700.0, "{left}");
        assert_eq!(top, 2.0);
        let (left, top) = clamp_tooltip(-30.0, 1200.0, 28, 700.0, 1152.0);
        assert_eq!((left, top), (2.0, 1128.0));
        // Already inside: untouched.
        assert_eq!(
            clamp_tooltip(100.0, 300.0, 10, 700.0, 1152.0),
            (100.0, 300.0)
        );
    }

    #[test]
    fn the_bar_counts_events() {
        assert_eq!(selection_text(1), "1 event selected");
        assert_eq!(selection_text(3), "3 events selected");
    }
}
