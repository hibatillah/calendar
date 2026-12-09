//! Drag to move or resize an event, and drag on an empty day to create one.
//!
//! A gesture only builds a preview; the write happens when the mouse is released.

use super::*;
use brief_calendar::layout::snap_minutes;
use brief_calendar::resolve_local;
use writes::Action;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GestureKind {
    Move,
    Resize,
    Create,
}

pub(super) struct Gesture {
    kind: GestureKind,
    /// The event as it was (the draft for a create).
    pub(super) event: CalendarEvent,
    origin: Point<Pixels>,
    /// A create gesture: the half-hour slot the press landed in, as minutes after midnight.
    slot_start: Option<u32>,
    pub preview: Option<CalendarEvent>,
}

const DRAG_THRESHOLD: f32 = 4.0;
const MINIMUM_MINUTES: i64 = 15;

impl Gesture {
    pub(super) fn is_move(&self) -> bool {
        self.kind == GestureKind::Move
    }
}

impl Shell {
    pub(super) fn begin_gesture(
        &mut self,
        kind: GestureKind,
        event: CalendarEvent,
        position: Point<Pixels>,
        context: &mut Context<Self>,
    ) {
        self.multi_selected.clear();
        self.hover_slot = None;
        self.gesture = Some(Gesture {
            kind,
            event,
            origin: position,
            slot_start: None,
            preview: None,
        });
        context.notify();
    }

    /// The grid-relative point under `position`: `x` from the left edge of the first day column
    /// (negative over the gutter), `y` from the top of the 24-hour grid. The hover highlight and a
    /// press both read the pointer through this, so they always agree.
    pub(super) fn grid_point(&self, position: Point<Pixels>, window: &Window) -> (f32, f32) {
        let bounds = self.scroll.bounds();
        let day_width = self.day_width(window);
        let x = f32::from(position.x - bounds.origin.x) - self.gutter_width()
            + self.horizontal_fraction * day_width;
        let y = f32::from(position.y - bounds.origin.y - self.scroll.offset().y);

        (x, y)
    }

    /// Mouse down on an empty part of the day grid: start a draft in exactly the half-hour slot
    /// the hover highlight showed (floored, never rounded to the nearest quarter).
    pub(super) fn begin_create(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        let day_width = self.day_width(window);
        let (x, y) = self.grid_point(position, window);
        let day = ((x / day_width).floor() as i64).clamp(0, self.visible_days());
        let slot = (y * 60.0 / self.hour_height() / 30.0).floor().max(0.0) as u32 * 30;
        let minute = slot.min(1440 - MINIMUM_MINUTES as u32);
        let date = self.date + Duration::days(day);
        match self.draft(date, minute, 60) {
            Ok(draft) => {
                self.begin_gesture(GestureKind::Create, draft, position, context);
                if let Some(gesture) = &mut self.gesture {
                    gesture.slot_start = Some(minute);
                }
            }
            Err(reason) => {
                self.write_notice = Some(reason);
                context.notify();
            }
        }
    }

    pub(super) fn move_gesture(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        if self.gesture.is_none() {
            return self.update_hover_slot(position, window, context);
        }
        let day_width = self.day_width(window);
        let hour_height = self.hour_height();
        let timezone = self.timezone;
        let Some(gesture) = &self.gesture else {
            return;
        };
        let horizontal = f32::from(position.x - gesture.origin.x);
        let vertical = f32::from(position.y - gesture.origin.y);
        if horizontal.abs() + vertical.abs() <= DRAG_THRESHOLD {
            return;
        }
        let kind = gesture.kind;
        let gesture_slot = gesture.slot_start;
        let original = gesture.event.clone();
        if kind != GestureKind::Create && !self.can_write(&original) {
            self.write_notice = Some(brief_sync::WriteError::ReadOnly.to_string());
            self.gesture = None;
            context.notify();
            return;
        }

        let minutes = snap_minutes(vertical * 60.0 / hour_height);
        let days = (horizontal / day_width).round() as i64;
        let mut preview = original.clone();
        match kind {
            GestureKind::Move => {
                let local = original.start.with_timezone(&timezone).naive_local()
                    + Duration::days(days)
                    + Duration::minutes(minutes);
                match resolve_local(local.date(), local.hour() * 60 + local.minute(), timezone) {
                    Ok(start) => {
                        preview.start = start;
                        preview.end = start + (original.end - original.start);
                    }
                    Err(reason) => {
                        self.write_notice = Some(reason);
                        context.notify();
                        return;
                    }
                }
            }
            GestureKind::Create => {
                // The draft runs from its slot to the end of the half-hour slot under the pointer.
                let (_, y) = self.grid_point(position, window);
                let pointer = (y * 60.0 / hour_height / 30.0).floor().max(0.0) as i64 * 30 + 30;
                let start = i64::from(gesture_slot.unwrap_or_default());
                preview.end =
                    original.start + Duration::minutes((pointer - start).max(30).min(1440 - start));
            }
            GestureKind::Resize => {
                preview.end = (original.end + Duration::minutes(minutes))
                    .max(original.start + Duration::minutes(MINIMUM_MINUTES));
            }
        }
        if let Some(gesture) = &mut self.gesture {
            gesture.preview = Some(preview);
        }
        context.notify();
    }

    pub(super) fn finish_gesture(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        match (gesture.kind, gesture.preview) {
            (GestureKind::Create, preview) => {
                self.open_sheet(preview.unwrap_or(gesture.event), true, window, context);
            }
            (_, Some(preview)) => {
                if let Err(reason) = self.submit(Action::Update(preview), context) {
                    self.write_notice = Some(reason);
                }
            }
            (_, None) => self.show_details(gesture.event, context),
        }
        context.notify();
    }
}
