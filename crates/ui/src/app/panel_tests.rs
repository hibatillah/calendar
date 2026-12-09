//! The calendar events panel, the event form's placement and the shared dismissal of dropdowns.

use super::form_place::{self, FORM_WIDTH, Side};
use super::write_tests::{draw_1050, send, snapshot, world};
use super::*;
use crate::service::{UpcomingEvents, Update};
use core::prelude::v1::test;

const KEY: &str = "account/work";

fn list(events: Vec<CalendarEvent>) -> UpcomingEvents {
    UpcomingEvents {
        events: events.into(),
        fetched_at: Some(Utc::now()),
        complete_through: Some(Utc::now() + Duration::days(180)),
        ..Default::default()
    }
}

fn feed_list(
    feed: &Entity<Model>,
    context: &mut VisualTestContext,
    event: &CalendarEvent,
    upcoming: UpcomingEvents,
) {
    let mut snapshot = snapshot(std::slice::from_ref(event), true, Vec::new());
    snapshot.extras.upcoming.insert(KEY.into(), upcoming);
    send(feed, context, Update::Snapshot(snapshot));
}

#[gpui::test]
fn a_calendar_row_docks_the_events_panel_and_closing_it_gives_the_space_back(
    context: &mut TestAppContext,
) {
    let (_feed, app, _, context) = world(context, true);
    let before = app.read_with(context, |app, _| app.sidebar_width());
    app.update(context, |app, context| app.toggle_upcoming(KEY, context));
    draw_1050(&app, context);

    let panel = context.debug_bounds("upcoming-panel").expect("the panel");
    assert!((f32::from(panel.size.width) - crate::theme::UPCOMING_PANEL_WIDTH - 1.0).abs() <= 1.5);
    assert!(context.debug_bounds("upcoming-loading").is_some());
    app.read_with(context, |app, _| {
        assert_eq!(
            app.sidebar_width(),
            before + crate::theme::UPCOMING_PANEL_WIDTH + 1.0
        );
    });

    // The same row again, or the collapse button, closes it.
    app.update(context, |app, context| app.toggle_upcoming(KEY, context));
    draw_1050(&app, context);
    assert!(context.debug_bounds("upcoming-panel").is_none());
    app.update(context, |app, context| app.toggle_upcoming(KEY, context));
    draw_1050(&app, context);
    let close = context.debug_bounds("upcoming-close").unwrap();
    context.simulate_click(close.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(app.upcoming_panel.is_none()));
}

#[gpui::test]
fn the_panel_says_empty_only_after_a_read_and_failed_is_not_empty(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    app.update(context, |app, context| app.toggle_upcoming(KEY, context));
    feed_list(&feed, context, &event, list(Vec::new()));
    draw_1050(&app, context);
    assert!(context.debug_bounds("upcoming-empty").is_some());

    let failed = UpcomingEvents {
        error: Some("Google did not answer.".into()),
        ..Default::default()
    };
    feed_list(&feed, context, &event, failed);
    draw_1050(&app, context);
    assert!(context.debug_bounds("upcoming-empty").is_none());
    assert!(context.debug_bounds("upcoming-failed").is_some());

    // Events with a failed refresh stay, with the note next to them.
    let mut stale = list(vec![event.clone()]);
    stale.error = Some("Google did not answer.".into());
    stale.stale = true;
    feed_list(&feed, context, &event, stale);
    draw_1050(&app, context);
    assert!(context.debug_bounds("upcoming-note").is_some());
    assert!(context.debug_bounds("upcoming-failed").is_none());
}

#[gpui::test]
fn an_event_of_the_panel_opens_in_the_calendar_and_closes_the_panel(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    let later = {
        let mut later = event.clone();
        later.start += Duration::days(40);
        later.end += Duration::days(40);
        later
    };
    feed_list(&feed, context, &event, list(vec![later.clone()]));
    app.update(context, |app, context| app.toggle_upcoming(KEY, context));
    app.update(context, |app, context| {
        app.open_upcoming_event(later.clone(), context)
    });
    app.read_with(context, |app, _| {
        assert_eq!(
            app.selected.as_ref().map(|e| &e.event_id),
            Some(&later.event_id)
        );
        assert!(app.date_visible(later.start.with_timezone(&app.timezone).date_naive()));
        assert!(
            app.upcoming_panel.is_none(),
            "the panel closes with the pick"
        );
    });
}

/// Opens the form for `event` and draws until the block and the card have reported their bounds.
fn open_form(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
    event: &CalendarEvent,
) -> Bounds<Pixels> {
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), false, window, context)
    });
    for _ in 0..3 {
        draw_1050(app, context);
    }

    app.read_with(context, |app, _| app.event_anchor.get())
        .expect("the block's bounds")
}

/// Holds the header, moves the pointer through `steps` and releases at the last one. Nothing is
/// drawn in between, as when synthetic input arrives faster than frames.
fn drag_header_to(
    context: &mut VisualTestContext,
    card_corner: Point<Pixels>,
    release: bool,
) -> Point<Pixels> {
    let header = context.debug_bounds("editor-header").unwrap();
    let form = context.debug_bounds("event-popover").unwrap();
    let grab = header.center() - form.origin;
    let target = card_corner + grab;
    context.simulate_mouse_down(header.center(), MouseButton::Left, Modifiers::default());
    let start = header.center();
    for step in 1..=4 {
        let fraction = step as f32 / 4.0;
        context.simulate_mouse_move(
            start + (target - start) * fraction,
            MouseButton::Left,
            Modifiers::default(),
        );
    }
    if release {
        context.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    }

    target
}

#[gpui::test]
fn the_form_sits_beside_its_event_and_never_covers_it(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    let block = open_form(&app, context, &event);
    // A test window is larger than what `draw` is given; the form follows the window.
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    let form = context.debug_bounds("event-popover").expect("the form");
    assert!(f32::from(form.size.width) <= FORM_WIDTH + 1.0);
    assert!(
        form.left() >= block.right() || form.right() <= block.left(),
        "beside the event, never over it"
    );
    assert!(form.right() <= viewport.width && form.bottom() <= viewport.height);
}

#[gpui::test]
fn the_card_follows_the_pointer_one_to_one_while_the_header_is_held(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    let before = context.debug_bounds("event-popover").unwrap().origin;
    let (left, right) = zones(&app, context);
    let centre = (left.right + right.left) / 2.0 - 140.0;
    let wanted = point(px(centre), px(60.0));
    drag_header_to(context, wanted, false);
    // Every move already counted, with no frame between them.
    draw_1050(&app, context);
    let moved = context.debug_bounds("event-popover").unwrap().origin;
    assert!(
        (moved.x - wanted.x).abs() < px(1.0),
        "{moved:?} vs {wanted:?}"
    );
    assert!(
        (moved.y - wanted.y).abs() < px(1.0),
        "{moved:?} vs {wanted:?}"
    );

    // Further moves keep following; a release between the zones sends the card back beside its
    // event (it stays where it is only while the pointer holds it).
    let again = wanted + point(px(40.0), px(5.0));
    let header = context.debug_bounds("editor-header").unwrap();
    let form = context.debug_bounds("event-popover").unwrap();
    let pointer = again + (header.center() - form.origin);
    context.simulate_mouse_move(pointer, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    let held = context.debug_bounds("event-popover").unwrap().origin;
    assert!((held.x - again.x).abs() < px(1.0) && (held.y - again.y).abs() < px(1.0));
    context.simulate_mouse_up(pointer, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, None);
        assert!(app.form_drag.is_none());
    });
    settle(&app, context);
    assert_eq!(
        context.debug_bounds("event-popover").unwrap().origin,
        before
    );

    // A second drag works too.
    let second = wanted + point(px(-40.0), px(5.0));
    drag_header_to(context, second, false);
    draw_1050(&app, context);
    let moved = context.debug_bounds("event-popover").unwrap().origin;
    assert!((moved.x - second.x).abs() < px(1.0) && (moved.y - second.y).abs() < px(1.0));
}

#[gpui::test]
fn the_card_stays_inside_the_window_and_under_the_top_bar(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open_form(&app, context, &event);
    drag_header_to(context, point(px(-500.0), px(-500.0)), false);
    draw_1050(&app, context);
    let form = context.debug_bounds("event-popover").unwrap();
    assert_eq!(form.left(), px(0.0));
    assert_eq!(f32::from(form.top()), crate::theme::HEADER_HEIGHT);
}

/// The two snap zones as the window lays them out now.
fn zones(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
) -> (form_place::AnchorRect, form_place::AnchorRect) {
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    app.read_with(context, |app, _| {
        app.snap_zone_rects((f32::from(viewport.width), f32::from(viewport.height)))
    })
}

fn corner(zone: form_place::AnchorRect) -> Point<Pixels> {
    point(px(zone.left), px(zone.top))
}

/// Ends the spring at once (as if 0.4 s had passed) and draws the settled frame.
fn settle(app: &Entity<Shell>, context: &mut VisualTestContext) {
    app.update(context, |app, _| {
        if let Some(anim) = &mut app.form_anim {
            anim.started = std::time::Instant::now() - std::time::Duration::from_secs(1);
        }
    });
    draw_1050(app, context);
    draw_1050(app, context);
}

#[gpui::test]
fn both_snap_zones_show_while_the_header_is_held_and_the_nearer_one_lights_up(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    assert!(context.debug_bounds("snap-zone-left").is_none());
    let (left, right) = zones(&app, context);

    // Held over the middle: both zones, none lit.
    let middle = point(px((left.right + right.left) / 2.0 - 140.0), px(300.0));
    drag_header_to(context, middle, false);
    draw_1050(&app, context);
    let (preview_left, preview_right) = (
        context.debug_bounds("snap-zone-left").expect("left zone"),
        context.debug_bounds("snap-zone-right").expect("right zone"),
    );
    assert!((f32::from(preview_left.left()) - left.left).abs() < 1.0);
    assert!(
        (f32::from(preview_right.right()) - right.right).abs() < 1.0,
        "{preview_right:?} vs {right:?}"
    );
    assert!((f32::from(preview_left.size.height) - left.height()).abs() < 1.0);
    let lit = app.update_in(context, |app, window, _| app.approaching_zone(window));
    assert_eq!(lit, None);

    // Over the left zone only the left one is lit, over the right one the right.
    let header = context.debug_bounds("editor-header").unwrap();
    let form = context.debug_bounds("event-popover").unwrap();
    let grab = header.center() - form.origin;
    for (zone, side) in [(left, Side::Left), (right, Side::Right)] {
        context.simulate_mouse_move(
            corner(zone) + grab + point(px(10.0), px(10.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        draw_1050(&app, context);
        let lit = app.update_in(context, |app, window, _| app.approaching_zone(window));
        assert_eq!(lit, Some(side));
    }

    // Released away from the zones: they are gone.
    context.simulate_mouse_up(middle + grab, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    assert!(context.debug_bounds("snap-zone-left").is_none());
    assert!(context.debug_bounds("snap-zone-right").is_none());
}

#[gpui::test]
fn a_drop_in_a_zone_docks_into_exactly_that_rectangle_clear_of_the_gutter_and_header(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    let grid = app.read_with(context, |app, _| app.scroll.bounds());
    let gutter = app.read_with(context, |app, _| app.gutter_width());
    let (left, right) = zones(&app, context);

    for (zone, side) in [(left, Side::Left), (right, Side::Right)] {
        drag_header_to(context, corner(zone) + point(px(12.0), px(12.0)), true);
        draw_1050(&app, context);
        app.read_with(context, |app, _| {
            assert_eq!(app.form_dock, Some(side));
            assert!(app.form_anim.is_some(), "a spring carries the drop");
        });
        settle(&app, context);
        app.read_with(context, |app, _| {
            assert!(app.form_anim.is_none(), "no animation at rest")
        });
        let card = context.debug_bounds("event-popover").unwrap();
        assert!((f32::from(card.left()) - zone.left).abs() < 1.0, "{card:?}");
        assert!((f32::from(card.top()) - zone.top).abs() < 1.0);
        assert!((f32::from(card.size.width) - FORM_WIDTH).abs() < 1.0);
        assert!(
            (f32::from(card.size.height) - zone.height()).abs() < 1.5,
            "{card:?} vs {zone:?}"
        );
        // Never over the time gutter or the date header.
        assert!(card.left() >= grid.left() + px(gutter));
        assert!(card.top() >= grid.top());
        assert!(card.right() <= grid.right());
    }

    // Docked cards stay docked across navigation; dropping in the middle returns to the event.
    let docked = context.debug_bounds("event-popover").unwrap();
    app.update(context, |app, context| app.navigate(true, context));
    draw_1050(&app, context);
    assert_eq!(
        context.debug_bounds("event-popover").unwrap().left(),
        docked.left()
    );
    let middle = point(px((left.right + right.left) / 2.0 - 140.0), px(300.0));
    drag_header_to(context, middle, true);
    draw_1050(&app, context);
    app.read_with(context, |app, _| assert_eq!(app.form_dock, None));
    settle(&app, context);
    let block = app
        .read_with(context, |app, _| app.event_anchor.get())
        .unwrap();
    let back = context.debug_bounds("event-popover").unwrap();
    assert!(back.left() >= block.right() || back.right() <= block.left());
}

#[gpui::test]
fn the_drop_spring_overshoots_and_then_rests_on_its_place(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    let (_, right) = zones(&app, context);
    drag_header_to(context, corner(right), true);
    draw_1050(&app, context);
    // Part-way through the spring the card is between its drop and its place, not yet at rest.
    app.update(context, |app, _| {
        let anim = app.form_anim.as_mut().expect("spring");
        anim.started = std::time::Instant::now() - std::time::Duration::from_millis(100);
    });
    draw_1050(&app, context);
    app.read_with(context, |app, _| assert!(app.form_anim.is_some()));
    settle(&app, context);
    app.read_with(context, |app, _| assert!(app.form_anim.is_none()));
    let card = context.debug_bounds("event-popover").unwrap();
    assert!(
        (f32::from(card.left()) - right.left).abs() < 1.0,
        "{card:?} vs {right:?}"
    );
}

#[gpui::test]
fn an_event_and_a_new_event_open_the_same_sheet(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.show_details(event.clone(), context)
    });
    for _ in 0..3 {
        draw_1050(&app, context);
    }
    let (create, title) = app.read_with(context, |app, ctx| {
        let sheet = app.sheet.as_ref().expect("the sheet for the clicked event");
        (sheet.create, sheet.title.read(ctx).value().to_string())
    });
    assert!(!create);
    assert_eq!(title, event.title);
    for selector in [
        "event-popover",
        "editor-header",
        "editor-title",
        "editor-calendar",
        "editor-start",
    ] {
        assert!(context.debug_bounds(selector).is_some(), "{selector}");
    }
    // Nothing changed: no Save or Cancel until the sheet differs from the event.
    assert!(context.debug_bounds("save-event").is_none());

    app.update_in(context, |app, window, context| {
        app.new_event(window, context)
    });
    for _ in 0..3 {
        draw_1050(&app, context);
    }
    let (create, title) = app.read_with(context, |app, ctx| {
        let sheet = app.sheet.as_ref().unwrap();
        (sheet.create, sheet.title.read(ctx).value().to_string())
    });
    assert!(create && title.is_empty());
    for selector in [
        "event-popover",
        "editor-header",
        "editor-title",
        "editor-calendar",
        "editor-start",
    ] {
        assert!(context.debug_bounds(selector).is_some(), "{selector}");
    }
    assert!(
        context.debug_bounds("save-event").is_some(),
        "a draft saves or cancels"
    );
}

#[gpui::test]
fn a_field_is_plain_data_until_it_is_focused_and_unavailable_rows_still_take_focus(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    let location = context.debug_bounds("editor-location").unwrap();
    let handle = app.read_with(context, |app, ctx| {
        app.sheet
            .as_ref()
            .unwrap()
            .location
            .read(ctx)
            .focus_handle(ctx)
    });
    assert!(!app.update_in(context, |_, window, _| handle.is_focused(window)));
    context.simulate_mouse_move(location.center(), None, Modifiers::default());
    context.simulate_click(location.center(), Modifiers::default());
    assert!(app.update_in(context, |_, window, _| handle.is_focused(window)));

    // Editing the title makes the existing event savable.
    let title = app.read_with(context, |app, _| app.sheet.as_ref().unwrap().title.clone());
    app.update_in(context, |_, window, context| {
        title.update(context, |state, context| {
            state.set_value("Renamed", window, context)
        })
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("save-event").is_some());
}

#[gpui::test]
fn new_event_drops_a_half_hour_draft_on_the_grid_and_the_form_sits_beside_it(
    context: &mut TestAppContext,
) {
    let (_feed, app, _event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.new_event(window, context)
    });
    for _ in 0..3 {
        draw_1050(&app, context);
    }
    let (start, end, selected) = app.read_with(context, |app, _| {
        let draft = &app.sheet.as_ref().unwrap().base;
        assert!(
            app.events()
                .iter()
                .any(|event| event.event_id == draft.event_id)
        );
        (draft.start, draft.end, app.selected.is_some())
    });
    assert!(selected);
    assert_eq!(end - start, Duration::minutes(30));
    let local = start.with_timezone(&app.read_with(context, |app, _| app.timezone));
    assert_eq!(local.minute() % 30, 0);
    let block = app
        .read_with(context, |app, _| app.event_anchor.get())
        .expect("the draft block reports its bounds");
    let form = context.debug_bounds("event-popover").unwrap();
    assert!(form.left() >= block.right() || form.right() <= block.left());
    assert!(context.debug_bounds("editor-calendar").is_some());
}

#[gpui::test]
fn every_floating_dropdown_closes_through_one_dismissal_and_returns_the_keyboard(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.day_count_open = true;
        app.calendar_menu = Some((KEY.into(), point(px(300.0), px(300.0))));
        app.open_event_menu(event.clone(), point(px(400.0), px(300.0)), context);
        assert!(app.floating_open());
    });
    app.update_in(context, |app, window, context| {
        app.dismiss_floating(window, context)
    });
    app.read_with(context, |app, _| {
        assert!(!app.floating_open());
        assert!(!app.day_count_open && app.calendar_menu.is_none() && app.event_menu.is_none());
    });
    let focused = app.update_in(context, |app, window, _| app.focus.is_focused(window));
    assert!(focused, "the keyboard is back on the window");
}

#[gpui::test]
fn the_icon_rows_of_the_sheet_share_one_left_edge(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    open_form(&app, context, &event);
    draw_1050(&app, context);
    let mut left = |id: &'static str| {
        context
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id}"))
            .left()
    };
    // The icon sits at the same x in a typed field (location) and in the plain rows around it.
    assert_eq!(left("editor-location"), left("sheet-links"));
    assert_eq!(left("editor-location"), left("sheet-conferencing"));
    assert_eq!(left("editor-guests"), left("editor-location"));
}

#[gpui::test]
fn the_sheet_opens_at_its_final_place_on_the_first_frame_and_keeps_its_placement_state(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    draw_1050(&app, context);
    let sheet_origin = |context: &mut VisualTestContext| {
        context
            .debug_bounds("event-popover")
            .map(|bounds| bounds.origin)
    };

    // Beside the event: the first frame after opening is the settled position (no jump later).
    app.update_in(context, |app, window, context| {
        app.show_details(event.clone(), context);
        let _ = window;
    });
    draw_1050(&app, context);
    let first = sheet_origin(context).expect("the sheet on the first frame");
    for _ in 0..3 {
        draw_1050(&app, context);
    }
    assert_eq!(
        sheet_origin(context),
        Some(first),
        "it did not move afterwards"
    );

    // Docked stays docked: another event opens in the same zone.
    app.update(context, |app, _| app.form_dock = Some(Side::Left));
    let other = app.update(context, |app, _| {
        let mut other = super::tests::event_at(app, app.date + Duration::days(2), 15 * 60);
        other.event_id = "account/work/two".into();
        other
    });
    app.update(context, |app, context| {
        app.show_details(other.clone(), context)
    });
    draw_1050(&app, context);
    let (left, _right) = app.read_with(context, |app, _| app.snap_zone_rects((1050.0, 680.0)));
    let docked = sheet_origin(context).expect("the docked sheet");
    assert_eq!(f32::from(docked.x), left.left);
    assert_eq!(f32::from(docked.y), left.top);

    // Beside again: a new event follows its own block on the first frame.
    app.update(context, |app, _| app.form_dock = None);
    app.update_in(context, |app, window, context| {
        app.new_event(window, context)
    });
    draw_1050(&app, context);
    let beside = sheet_origin(context).expect("the sheet beside the draft");
    for _ in 0..3 {
        draw_1050(&app, context);
    }
    assert_eq!(sheet_origin(context), Some(beside));
}
