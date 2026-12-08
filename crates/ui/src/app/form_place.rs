//! Where the event form sits: beside the event card it belongs to, docked to the left or right
//! edge of the calendar area, or free where the user dropped it.
//!
//! The form opens to the right of the draft or selected event block (to the left when there is no
//! room). While its header is held it follows the pointer 1:1, clamped inside the window and
//! below the top bar. A drop within `EDGE_ZONE` of the calendar's left or right edge docks it flush
//! to that side (it stays docked across week navigation); a drop anywhere else leaves it where it
//! was dropped, except that a docked card dropped away from both edges returns to its event.

use super::*;
use crate::theme::HEADER_HEIGHT;

/// Width of the form.
pub(super) const FORM_WIDTH: f32 = 284.0;
/// The form never comes closer than this to a window edge.
const MARGIN: f32 = 12.0;
/// Clear space between the event block and the form.
const GAP: f32 = 12.0;
/// A drop within this distance of the calendar's left or right edge docks the form.
pub(super) const EDGE_ZONE: f32 = 96.0;
/// A placed card stays under the top bar's window controls.
pub(super) const TOP_INSET: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

/// A header drag in progress: where the pointer holds the card and where its corner is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FormDrag {
    pub(super) grab: (f32, f32),
    pub(super) position: (f32, f32),
}

/// Where a finished drag leaves the card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Release {
    Dock(Side),
    /// Back beside the event block.
    Anchored,
}

/// The block of the event the form belongs to, in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AnchorRect {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) right: f32,
    pub(super) bottom: f32,
}

/// The card's top-left corner so that it is beside `anchor`: to its right when it fits, else to
/// its left, else on the side with more room, pushed inside the window. Never above `TOP_INSET`
/// or below the window.
pub(super) fn beside(anchor: AnchorRect, card: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    let (width, height) = card;
    let right_room = viewport.0 - MARGIN - (anchor.right + GAP);
    let left_room = anchor.left - GAP - MARGIN;
    let left = if right_room >= width {
        anchor.right + GAP
    } else if left_room >= width {
        anchor.left - GAP - width
    } else if right_room >= left_room {
        viewport.0 - MARGIN - width
    } else {
        MARGIN
    };
    let top = anchor.top.min(viewport.1 - MARGIN - height).max(TOP_INSET);

    (
        left.clamp(MARGIN, (viewport.0 - MARGIN - width).max(MARGIN)),
        top,
    )
}

/// The card's corner when docked: flush to the window's right edge or to the left edge of the
/// content column (`content_left`, so the sidebar stays visible).
pub(super) fn docked(
    side: Side,
    card: (f32, f32),
    viewport: (f32, f32),
    content_left: f32,
) -> (f32, f32) {
    let left = match side {
        Side::Left => content_left,
        Side::Right => viewport.0 - card.0,
    };

    (left.max(0.0), TOP_INSET.min((viewport.1 - card.1).max(0.0)))
}

/// `position` kept inside the window and under the top bar.
pub(super) fn keep_inside(
    position: (f32, f32),
    card: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let low = HEADER_HEIGHT.min((viewport.1 - card.1).max(0.0));

    (
        position.0.clamp(0.0, (viewport.0 - card.0).max(0.0)),
        position.1.clamp(low, (viewport.1 - card.1).max(low)),
    )
}

/// The card's corner while the pointer holds it: 1:1 with the pointer, kept inside the window.
pub(super) fn follow(
    pointer: (f32, f32),
    grab: (f32, f32),
    card: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    keep_inside((pointer.0 - grab.0, pointer.1 - grab.1), card, viewport)
}

/// What a drop at `position` (the card's corner) means: a dock when the card is within
/// `EDGE_ZONE` of the calendar's left edge (`content_left`) or the window's right edge, else back
/// beside its event: the card stays where it is only while the pointer holds it.
pub(super) fn release(
    position: (f32, f32),
    card: (f32, f32),
    viewport: (f32, f32),
    content_left: f32,
) -> Release {
    let from_left = position.0 - content_left;
    let from_right = viewport.0 - (position.0 + card.0);
    match (from_left <= EDGE_ZONE, from_right <= EDGE_ZONE) {
        (true, true) if from_left <= from_right => Release::Dock(Side::Left),
        (true, true) | (false, true) => Release::Dock(Side::Right),
        (true, false) => Release::Dock(Side::Left),
        (false, false) => Release::Anchored,
    }
}

impl Shell {
    /// The card's corner for this frame, from the drag, the dock or the event block, in that
    /// order.
    pub(super) fn form_position(&self, card: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
        if let Some(drag) = self.form_drag {
            return keep_inside(drag.position, card, viewport);
        }
        if let Some(side) = self.form_dock {
            return docked(side, card, viewport, self.sidebar_width());
        }
        match self.event_anchor.get() {
            Some(bounds) => beside(
                AnchorRect {
                    left: f32::from(bounds.left()),
                    top: f32::from(bounds.top()),
                    right: f32::from(bounds.right()),
                    bottom: f32::from(bounds.bottom()),
                },
                card,
                viewport,
            ),
            None => docked(Side::Right, card, viewport, self.sidebar_width()),
        }
    }

    /// The card's measured size, or an estimate before its first frame.
    pub(super) fn form_card(&self, estimate_height: f32) -> (f32, f32) {
        let measured = self.form_height.get();

        (
            FORM_WIDTH,
            if measured > 0.0 {
                measured
            } else {
                estimate_height
            },
        )
    }

    pub(super) fn begin_form_drag(&mut self, pointer: Point<Pixels>, context: &mut Context<Self>) {
        let (left, top) = self.form_origin.get();
        self.form_drag = Some(FormDrag {
            grab: (f32::from(pointer.x) - left, f32::from(pointer.y) - top),
            position: (left, top),
        });
        context.notify();
    }

    pub(super) fn drag_form(
        &mut self,
        pointer: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        let card = self.form_card(0.0);
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        if let Some(drag) = &mut self.form_drag {
            drag.position = follow(
                (f32::from(pointer.x), f32::from(pointer.y)),
                drag.grab,
                card,
                viewport,
            );
            context.notify();
        }
    }

    /// The drag ends: see [`release`].
    pub(super) fn drop_form(
        &mut self,
        pointer: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        let Some(drag) = self.form_drag.take() else {
            return;
        };
        let card = self.form_card(0.0);
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let position = follow(
            (f32::from(pointer.x), f32::from(pointer.y)),
            drag.grab,
            card,
            viewport,
        );
        let outcome = release(position, card, viewport, self.sidebar_width());
        self.form_dock = match outcome {
            Release::Dock(side) => Some(side),
            Release::Anchored => None,
        };
        tracing::info!(action = "event_form_dropped", outcome = ?outcome);
        context.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const VIEWPORT: (f32, f32) = (960.0, 600.0);
    const CARD: (f32, f32) = (FORM_WIDTH, 400.0);
    const CONTENT_LEFT: f32 = 241.0;

    fn block(left: f32, top: f32) -> AnchorRect {
        AnchorRect {
            left,
            top,
            right: left + 100.0,
            bottom: top + 50.0,
        }
    }

    #[test]
    fn the_form_goes_to_the_right_of_the_event_and_never_covers_it() {
        let anchor = block(300.0, 200.0);
        let (left, top) = beside(anchor, CARD, VIEWPORT);
        assert_eq!(left, anchor.right + GAP);
        assert_eq!(top, 188.0);
        assert!(left >= anchor.right);
    }

    #[test]
    fn without_room_on_the_right_it_goes_to_the_left() {
        let anchor = block(700.0, 100.0);
        let (left, _) = beside(anchor, CARD, VIEWPORT);
        assert_eq!(left, anchor.left - GAP - FORM_WIDTH);
        assert!(left + FORM_WIDTH <= anchor.left);
    }

    #[test]
    fn it_stays_inside_the_window_and_under_the_top_bar() {
        let (left, top) = beside(block(300.0, 580.0), CARD, VIEWPORT);
        assert!(top + CARD.1 <= VIEWPORT.1 - MARGIN + 0.1);
        assert!(left + CARD.0 <= VIEWPORT.0 - MARGIN + 0.1);
        let (_, top) = beside(block(300.0, 0.0), CARD, VIEWPORT);
        assert_eq!(top, TOP_INSET);
        // Neither side fits: the side with more room, pushed inside.
        let (left, _) = beside(block(250.0, 100.0), CARD, VIEWPORT);
        assert!(left >= MARGIN && left + FORM_WIDTH <= VIEWPORT.0 - MARGIN + 0.1);
    }

    #[test]
    fn the_card_follows_the_pointer_one_to_one_inside_the_window() {
        let grab = (100.0, 10.0);
        assert_eq!(follow((400.0, 150.0), grab, CARD, VIEWPORT), (300.0, 140.0));
        // Never above the 50 px top bar, never outside the window.
        assert_eq!(
            follow((0.0, 0.0), grab, CARD, VIEWPORT),
            (0.0, HEADER_HEIGHT)
        );
        assert_eq!(
            follow((5000.0, 5000.0), grab, CARD, VIEWPORT),
            (VIEWPORT.0 - CARD.0, VIEWPORT.1 - CARD.1)
        );
    }

    #[test]
    fn a_drop_near_a_calendar_edge_docks_and_the_middle_does_not() {
        let at = |left: f32| release((left, 200.0), CARD, VIEWPORT, CONTENT_LEFT);
        assert_eq!(at(CONTENT_LEFT), Release::Dock(Side::Left));
        assert_eq!(at(CONTENT_LEFT + EDGE_ZONE), Release::Dock(Side::Left));
        // The sidebar is not the calendar: a card over it is still within the left zone.
        assert_eq!(at(0.0), Release::Dock(Side::Left));
        let right = VIEWPORT.0 - CARD.0;
        assert_eq!(at(right), Release::Dock(Side::Right));
        assert_eq!(at(right - EDGE_ZONE), Release::Dock(Side::Right));
        // Centre: back beside the event, whether or not the card was docked.
        assert_eq!(at(CONTENT_LEFT + EDGE_ZONE + 10.0), Release::Anchored);
    }

    #[test]
    fn a_docked_form_sits_flush_against_its_edge() {
        let (left, top) = docked(Side::Right, CARD, VIEWPORT, CONTENT_LEFT);
        assert_eq!((left, top), (VIEWPORT.0 - FORM_WIDTH, TOP_INSET));
        let (left, _) = docked(Side::Left, CARD, VIEWPORT, CONTENT_LEFT);
        assert_eq!(left, CONTENT_LEFT);
    }
}
