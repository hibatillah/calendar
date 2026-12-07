//! Where the event form sits: beside the event card it belongs to, or docked to a window edge.
//!
//! The form is not a fixed card. It opens to the right of the draft or selected event block (to
//! the left when there is no room), follows the pointer while its header is dragged, and docks to
//! the left or right edge when a drag ends near that edge. A docked form leaves the edge only when
//! a drag ends away from both edge zones, and then returns to the side of its event.

use super::*;

/// Width of the form.
pub(super) const FORM_WIDTH: f32 = 348.0;
/// The form never comes closer than this to a window edge.
const MARGIN: f32 = 12.0;
/// Clear space between the event block and the form.
const GAP: f32 = 10.0;
/// A drag that ends within this distance of the window's left or right edge docks the form.
pub(super) const EDGE_ZONE: f32 = 96.0;
/// The top bar stays free for the window controls.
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

/// The card's corner when docked: against the window's right edge, or against the left edge of
/// the content column (`content_left`, so the sidebar stays visible).
pub(super) fn docked(
    side: Side,
    card: (f32, f32),
    viewport: (f32, f32),
    content_left: f32,
) -> (f32, f32) {
    let left = match side {
        Side::Left => content_left + MARGIN,
        Side::Right => viewport.0 - MARGIN - card.0,
    };

    (
        left.max(MARGIN),
        TOP_INSET.min((viewport.1 - card.1).max(0.0)),
    )
}

/// The edge a drag released at `pointer_x` docks to, if any.
pub(super) fn release_side(pointer_x: f32, viewport_width: f32) -> Option<Side> {
    if pointer_x <= EDGE_ZONE {
        Some(Side::Left)
    } else if pointer_x >= viewport_width - EDGE_ZONE {
        Some(Side::Right)
    } else {
        None
    }
}

/// `position` kept inside the window and under the top bar.
pub(super) fn keep_inside(
    position: (f32, f32),
    card: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    (
        position.0.clamp(0.0, (viewport.0 - card.0).max(0.0)),
        position
            .1
            .clamp(0.0, (viewport.1 - card.1.min(viewport.1)).max(0.0)),
    )
}

impl Shell {
    /// The card's corner for this frame, from the drag, the dock or the event block, in that order.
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

    pub(super) fn begin_form_drag(&mut self, pointer: Point<Pixels>, context: &mut Context<Self>) {
        let (left, top) = self.form_origin.get();
        let grab = (f32::from(pointer.x) - left, f32::from(pointer.y) - top);
        self.form_drag = Some(FormDrag {
            grab,
            position: (left, top),
        });
        context.notify();
    }

    pub(super) fn drag_form(&mut self, pointer: Point<Pixels>, context: &mut Context<Self>) {
        if let Some(drag) = &mut self.form_drag {
            drag.position = (
                f32::from(pointer.x) - drag.grab.0,
                f32::from(pointer.y) - drag.grab.1,
            );
            context.notify();
        }
    }

    /// The drag ends: near an edge the form docks there, anywhere else it goes back to the side
    /// of its event (which is also how a docked form leaves its edge).
    pub(super) fn drop_form(
        &mut self,
        pointer: Point<Pixels>,
        window: &Window,
        context: &mut Context<Self>,
    ) {
        if self.form_drag.take().is_some() {
            self.form_dock = release_side(
                f32::from(pointer.x),
                f32::from(window.viewport_size().width),
            );
            tracing::info!(
                action = "event_form_dropped",
                docked = self.form_dock.is_some()
            );
            context.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const VIEWPORT: (f32, f32) = (960.0, 600.0);
    const CARD: (f32, f32) = (FORM_WIDTH, 400.0);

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
    fn a_drop_near_an_edge_docks_and_a_drop_in_the_middle_does_not() {
        assert_eq!(release_side(10.0, 960.0), Some(Side::Left));
        assert_eq!(release_side(EDGE_ZONE, 960.0), Some(Side::Left));
        assert_eq!(release_side(900.0, 960.0), Some(Side::Right));
        assert_eq!(release_side(480.0, 960.0), None);
    }

    #[test]
    fn a_docked_form_sits_against_its_edge() {
        let (left, top) = docked(Side::Right, CARD, VIEWPORT, 241.0);
        assert_eq!((left, top), (VIEWPORT.0 - MARGIN - FORM_WIDTH, TOP_INSET));
        let (left, _) = docked(Side::Left, CARD, VIEWPORT, 241.0);
        assert_eq!(left, 241.0 + MARGIN);
    }

    #[test]
    fn a_drag_keeps_the_card_inside_the_window() {
        assert_eq!(keep_inside((-50.0, -20.0), CARD, VIEWPORT), (0.0, 0.0));
        let (left, top) = keep_inside((900.0, 590.0), CARD, VIEWPORT);
        assert_eq!((left, top), (VIEWPORT.0 - CARD.0, VIEWPORT.1 - CARD.1));
    }
}
