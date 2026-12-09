//! Where the event sheet sits: beside the event card it belongs to, or docked in one of the two
//! snap zones at the sides of the time grid.
//!
//! The sheet opens to the right of the draft or selected event block (to the left when there is no
//! room). While its header is held it follows the pointer 1:1 and both snap zones are drawn on the
//! grid; the one the pointer or the card is over turns blue. Releasing over a zone docks the sheet
//! into exactly that rectangle (it never covers the time gutter or the date header and stays docked
//! across navigation); releasing anywhere else sends it back beside its event. Both moves are a
//! short spring (`spring`) that settles in `SPRING_SECONDS`, with no timer left running after.

use super::*;
use crate::theme::HEADER_HEIGHT;
use std::time::Instant;

/// Width of the sheet.
pub(super) const FORM_WIDTH: f32 = 284.0;
/// The sheet never comes closer than this to a window edge.
const MARGIN: f32 = 12.0;
/// Clear space between the event block and the sheet.
const GAP: f32 = 12.0;
/// A placed card stays under the top bar's window controls.
pub(super) const TOP_INSET: f32 = 56.0;
/// A snap zone keeps this distance from the grid's edges.
pub(super) const ZONE_INSET: f32 = 8.0;
/// The pointer or the card centre counts as over a zone this far outside it.
const ZONE_REACH: f32 = 40.0;
/// A zone is never shorter than this.
const ZONE_MIN_HEIGHT: f32 = 220.0;
/// The spring of a drop is over after this long.
pub(super) const SPRING_SECONDS: f32 = 0.4;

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

/// The spring after a drop: the sheet was at `from` with `from_height` and settles on its place.
#[derive(Clone, Copy, Debug)]
pub(super) struct FormAnim {
    pub(super) from: (f32, f32),
    pub(super) from_height: f32,
    pub(super) started: Instant,
}

/// A rectangle in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AnchorRect {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) right: f32,
    pub(super) bottom: f32,
}

impl AnchorRect {
    fn contains(&self, point: (f32, f32), reach: f32) -> bool {
        point.0 >= self.left - reach
            && point.0 <= self.right + reach
            && point.1 >= self.top - reach
            && point.1 <= self.bottom + reach
    }

    fn center_x(&self) -> f32 {
        (self.left + self.right) / 2.0
    }

    pub(super) fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

/// The two snap zones of a time grid: `area` is the scrolling grid (below the day header and the
/// all-day row), `gutter` the width of its time columns. Each is as wide as the sheet and as tall
/// as the grid, inset from its edges, and the left one starts after the gutter.
pub(super) fn snap_zones(area: AnchorRect, gutter: f32) -> (AnchorRect, AnchorRect) {
    let top = area.top + ZONE_INSET;
    let bottom = (area.bottom - ZONE_INSET).max(top + ZONE_MIN_HEIGHT);
    let left = area.left + gutter + ZONE_INSET;
    let right = (area.right - ZONE_INSET).max(left + FORM_WIDTH);

    (
        AnchorRect {
            left,
            top,
            right: left + FORM_WIDTH,
            bottom,
        },
        AnchorRect {
            left: right - FORM_WIDTH,
            top,
            right,
            bottom,
        },
    )
}

/// The zone a drag is approaching: the one that holds the pointer or the card's centre (a little
/// outside counts), the nearer when both do.
pub(super) fn active_zone(
    pointer: (f32, f32),
    card_corner: (f32, f32),
    card: (f32, f32),
    zones: (AnchorRect, AnchorRect),
) -> Option<Side> {
    let centre = (card_corner.0 + card.0 / 2.0, card_corner.1 + card.1 / 2.0);
    let near =
        |zone: &AnchorRect| zone.contains(pointer, ZONE_REACH) || zone.contains(centre, ZONE_REACH);
    let distance = |zone: &AnchorRect| (centre.0 - zone.center_x()).abs();
    match (near(&zones.0), near(&zones.1)) {
        (true, true) => Some(if distance(&zones.0) <= distance(&zones.1) {
            Side::Left
        } else {
            Side::Right
        }),
        (true, false) => Some(Side::Left),
        (false, true) => Some(Side::Right),
        (false, false) => None,
    }
}

/// Underdamped spring response from 0 to 1 (damping ratio 0.7: about 4.6 % overshoot at 0.27 s,
/// within 1 % at 0.4 s). Exactly 1 from `SPRING_SECONDS` on.
pub(super) fn spring(seconds: f32) -> f32 {
    if seconds <= 0.0 {
        return 0.0;
    }
    if seconds >= SPRING_SECONDS {
        return 1.0;
    }
    const DECAY: f32 = 11.41;
    const FREQUENCY: f32 = 11.64;
    1.0 - (-DECAY * seconds).exp()
        * ((FREQUENCY * seconds).cos() + DECAY / FREQUENCY * (FREQUENCY * seconds).sin())
}

/// The card's top-left corner so that it is beside `anchor`: to its right when it fits, else to
/// its left, else on the side with more room, pushed inside the window. Vertically it stays
/// inside `area` (the time grid), never over the day header above it or below the grid.
pub(super) fn beside(
    anchor: AnchorRect,
    card: (f32, f32),
    viewport: (f32, f32),
    area: AnchorRect,
) -> (f32, f32) {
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
    let top = anchor.top.min(area.bottom - height).max(area.top);

    (
        left.clamp(MARGIN, (viewport.0 - MARGIN - width).max(MARGIN)),
        top,
    )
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

impl Shell {
    /// The time grid's rectangle and the width of its gutter; in the month view (no time grid)
    /// the content column below the header and the weekday row.
    pub(super) fn zone_area(&self, viewport: (f32, f32)) -> (AnchorRect, f32) {
        let bounds = self.scroll.bounds();
        if self.view != GridView::Month && f32::from(bounds.size.height) > 0.0 {
            return (
                AnchorRect {
                    left: f32::from(bounds.left()),
                    top: f32::from(bounds.top()),
                    right: f32::from(bounds.right()),
                    bottom: f32::from(bounds.bottom()),
                },
                self.gutter_width(),
            );
        }

        // The banners above the weekday row push the grid down by their estimated height, the
        // same estimate the month grid uses to size its rows.
        let banners = self.banner_rows_height(viewport.0 - self.sidebar_width());

        (
            AnchorRect {
                left: self.sidebar_width(),
                top: HEADER_HEIGHT + banners + 30.0,
                right: viewport.0,
                bottom: viewport.1,
            },
            0.0,
        )
    }

    pub(super) fn snap_zone_rects(&self, viewport: (f32, f32)) -> (AnchorRect, AnchorRect) {
        let (area, gutter) = self.zone_area(viewport);

        snap_zones(area, gutter)
    }

    fn dock_zone(&self, side: Side, viewport: (f32, f32)) -> AnchorRect {
        let zones = self.snap_zone_rects(viewport);
        match side {
            Side::Left => zones.0,
            Side::Right => zones.1,
        }
    }

    /// The zone the held card is approaching, while a header drag is in progress.
    pub(super) fn approaching_zone(&self, window: &Window) -> Option<Side> {
        let drag = self.form_drag?;
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let card = self.form_card(0.0);

        active_zone(
            (drag.position.0 + drag.grab.0, drag.position.1 + drag.grab.1),
            drag.position,
            card,
            self.snap_zone_rects(viewport),
        )
    }

    /// The sheet's height while it is docked (animated from the height it had when dropped).
    pub(super) fn forced_form_height(&self, viewport: (f32, f32)) -> Option<f32> {
        if self.form_drag.is_some() {
            return None;
        }
        let zone = self.dock_zone(self.form_dock?, viewport);
        let target = zone.height();
        let from = self
            .form_anim
            .map(|anim| anim.from_height)
            .unwrap_or(target);
        let progress = self.form_anim_progress();

        Some((target + (from - target) * (1.0 - progress)).max(120.0))
    }

    /// 1.0 at rest; the spring's value while a drop is animating.
    fn form_anim_progress(&self) -> f32 {
        self.form_anim
            .map_or(1.0, |anim| spring(anim.started.elapsed().as_secs_f32()))
    }

    /// Where the layout puts the block of the sheet's event, before the block has reported its
    /// own bounds: its day column and its minutes on the scrolled grid (a block that shares its
    /// column with another is corrected by the measured bounds a frame later). `None` in the
    /// month view, for an all-day event or while the grid has not been laid out.
    fn estimated_anchor(&self, viewport: (f32, f32)) -> Option<AnchorRect> {
        if self.view == GridView::Month {
            return None;
        }
        let event = self
            .sheet
            .as_ref()
            .map(|sheet| &sheet.base)
            .or(self.selected.as_ref())?;
        let grid = self.scroll.bounds();
        if event.all_day || f32::from(grid.size.width) <= 0.0 {
            return None;
        }
        let start = event.start.with_timezone(&self.timezone);
        let day = (start.date_naive() - self.first_displayed_date()).num_days();
        let day_width = self.day_width_for(viewport.0);
        let minute_height = self.hour_height() / 60.0;
        let start_minute = (start.hour() * 60 + start.minute()) as f32;
        let length = ((event.end - event.start).num_minutes() as f32).max(15.0);
        let left = f32::from(grid.origin.x) + self.gutter_width() + day as f32 * day_width
            - self.horizontal_fraction * day_width
            + 1.0
            + timeline::EVENT_INSET;
        let top = f32::from(grid.origin.y)
            + f32::from(self.scroll.offset().y)
            + start_minute * minute_height
            + 1.0;

        Some(AnchorRect {
            left,
            top,
            right: left + day_width - 1.0 - 2.0 * timeline::EVENT_INSET,
            bottom: top + (length * minute_height - 2.0).max(15.0),
        })
    }

    /// The card's corner for this frame, from the drag, the dock or the event block, in that
    /// order; a drop's spring moves it from where it was released.
    pub(super) fn form_position(&self, card: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
        if let Some(drag) = self.form_drag {
            return keep_inside(drag.position, card, viewport);
        }
        let target = if let Some(side) = self.form_dock {
            let zone = self.dock_zone(side, viewport);
            (zone.left, zone.top)
        } else {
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
                    self.zone_area(viewport).0,
                ),
                None => match self.estimated_anchor(viewport) {
                    // The block has not reported its bounds yet (the first frame): where the
                    // layout puts it, so the sheet opens at its final place.
                    Some(block) => beside(block, card, viewport, self.zone_area(viewport).0),
                    None => {
                        let zone = self.dock_zone(Side::Right, viewport);
                        (zone.left, zone.top)
                    }
                },
            }
        };
        match self.form_anim {
            Some(anim) => {
                let remaining = 1.0 - self.form_anim_progress();

                (
                    target.0 + (anim.from.0 - target.0) * remaining,
                    target.1 + (anim.from.1 - target.1) * remaining,
                )
            }
            None => target,
        }
    }

    /// Asks for the next frame while a drop's spring runs and ends it when it has settled, so
    /// nothing animates (or wakes the window) at rest.
    pub(super) fn tick_form_anim(&mut self, window: &mut Window) {
        let Some(anim) = self.form_anim else {
            return;
        };
        if anim.started.elapsed().as_secs_f32() >= SPRING_SECONDS {
            self.form_anim = None;
        } else {
            window.request_animation_frame();
        }
    }

    /// The card's measured size, or an estimate before its first frame.
    pub(super) fn form_card(&self, estimate_height: f32) -> (f32, f32) {
        let measured = self.form_height.get();

        (
            FORM_WIDTH,
            if measured > 0.0 {
                // The report comes from inside the card's 1 px border.
                measured + 2.0
            } else {
                estimate_height
            },
        )
    }

    pub(super) fn begin_form_drag(&mut self, pointer: Point<Pixels>, context: &mut Context<Self>) {
        let (left, top) = self.form_origin.get();
        self.form_anim = None;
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

    /// The drag ends: a zone that the pointer or the card is over takes the sheet, else it goes
    /// back beside its event; either way a spring carries it from where it was released.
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
        let zone = active_zone(
            (f32::from(pointer.x), f32::from(pointer.y)),
            position,
            card,
            self.snap_zone_rects(viewport),
        );
        self.form_dock = zone;
        self.form_anim = Some(FormAnim {
            from: position,
            from_height: card.1,
            started: Instant::now(),
        });
        tracing::info!(action = "event_sheet_dropped", zone = ?zone);
        context.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const VIEWPORT: (f32, f32) = (960.0, 600.0);
    const CARD: (f32, f32) = (FORM_WIDTH, 400.0);
    const GRID: AnchorRect = AnchorRect {
        left: 241.0,
        top: 80.0,
        right: 1400.0,
        bottom: 600.0,
    };

    const AREA: AnchorRect = AnchorRect {
        left: 241.0,
        top: 80.0,
        right: 960.0,
        bottom: 600.0,
    };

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
        let (left, top) = beside(anchor, CARD, VIEWPORT, AREA);
        assert_eq!(left, anchor.right + GAP);
        assert_eq!(top, 200.0);
        assert!(left >= anchor.right);
    }

    #[test]
    fn without_room_on_the_right_it_goes_to_the_left() {
        let anchor = block(700.0, 100.0);
        let (left, _) = beside(anchor, CARD, VIEWPORT, AREA);
        assert_eq!(left, anchor.left - GAP - FORM_WIDTH);
        assert!(left + FORM_WIDTH <= anchor.left);
    }

    #[test]
    fn it_stays_inside_the_window_and_under_the_top_bar() {
        let (left, top) = beside(block(300.0, 580.0), CARD, VIEWPORT, AREA);
        assert!(top + CARD.1 <= AREA.bottom + 0.1);
        assert!(left + CARD.0 <= VIEWPORT.0 - MARGIN + 0.1);
        let (_, top) = beside(block(300.0, 0.0), CARD, VIEWPORT, AREA);
        assert_eq!(top, AREA.top, "never over the day header");
        // Neither side fits: the side with more room, pushed inside.
        let (left, _) = beside(block(250.0, 100.0), CARD, VIEWPORT, AREA);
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
    fn the_zones_sit_inside_the_grid_clear_of_the_gutter_and_the_header() {
        let (left, right) = snap_zones(GRID, 56.0);
        // The left zone starts after the gutter, inset; the right one ends at the grid, inset.
        assert_eq!(left.left, GRID.left + 56.0 + ZONE_INSET);
        assert_eq!(right.right, GRID.right - ZONE_INSET);
        assert_eq!(left.top, GRID.top + ZONE_INSET);
        assert_eq!(left.bottom, GRID.bottom - ZONE_INSET);
        assert_eq!(right.top, left.top);
        assert_eq!(left.right - left.left, FORM_WIDTH);
        assert_eq!(right.right - right.left, FORM_WIDTH);
        assert!(left.right <= right.left, "the zones do not overlap");
        // Extra time-zone columns push the left zone right.
        assert_eq!(snap_zones(GRID, 100.0).0.left, left.left + 44.0);
    }

    #[test]
    fn the_zone_under_the_pointer_or_the_card_is_the_active_one() {
        let zones = snap_zones(GRID, 56.0);
        let card_at = |left: f32| (left, 150.0);
        // Pointer inside the left zone.
        assert_eq!(
            active_zone((zones.0.left + 20.0, 200.0), card_at(0.0), CARD, zones),
            Some(Side::Left)
        );
        // Pointer far away but the card's centre is inside the right zone.
        assert_eq!(
            active_zone((500.0, 90.0), card_at(zones.1.left), CARD, zones),
            Some(Side::Right)
        );
        // Centre of the grid: no zone.
        assert_eq!(
            active_zone((740.0, 300.0), card_at(600.0), (FORM_WIDTH, 200.0), zones),
            None
        );
    }

    #[test]
    fn the_spring_overshoots_a_little_and_settles() {
        assert_eq!(spring(0.0), 0.0);
        assert_eq!(spring(SPRING_SECONDS), 1.0);
        let peak = (1..40)
            .map(|step| spring(step as f32 * 0.01))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.03 && peak < 1.07, "overshoot {peak}");
        assert!((spring(SPRING_SECONDS - 0.01) - 1.0).abs() < 0.02);
    }
}
