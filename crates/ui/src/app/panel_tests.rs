//! The calendar events panel, the event form's placement and the shared dismissal of dropdowns.

use super::form_place::{FORM_WIDTH, Side};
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
fn an_event_of_the_panel_opens_in_the_calendar_and_only_a_pinned_panel_stays(
    context: &mut TestAppContext,
) {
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
            "unpinned: closes with the pick"
        );
    });

    app.update(context, |app, context| {
        app.toggle_upcoming(KEY, context);
        app.upcoming_panel.as_mut().unwrap().pinned = true;
        app.open_upcoming_event(later.clone(), context)
    });
    app.read_with(context, |app, _| assert!(app.upcoming_panel.is_some()));
}

/// Opens the form for `event` and draws until the block and the card have reported their bounds.
fn open_form(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
    event: &CalendarEvent,
) -> Bounds<Pixels> {
    app.update_in(context, |app, window, context| {
        app.open_editor(event.clone(), false, window, context)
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
    open_form(&app, context, &event);
    let before = context.debug_bounds("event-popover").unwrap().origin;
    let wanted = before + point(px(-120.0), px(140.0));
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

    // Further moves keep following; a release in the middle sends the card back beside its
    // event (it stays where it is only while the pointer holds it).
    let again = wanted + point(px(60.0), px(-30.0));
    let header = context.debug_bounds("editor-header").unwrap();
    let form = context.debug_bounds("event-popover").unwrap();
    let pointer = again + (header.center() - form.origin);
    context.simulate_mouse_move(pointer, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    let held = context.debug_bounds("event-popover").unwrap().origin;
    assert!((held.x - again.x).abs() < px(1.0) && (held.y - again.y).abs() < px(1.0));
    context.simulate_mouse_up(pointer, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, None);
        assert!(app.form_drag.is_none());
    });
    assert_eq!(
        context.debug_bounds("event-popover").unwrap().origin,
        before
    );

    // A second drag works too.
    let second = before + point(px(-40.0), px(40.0));
    drag_header_to(context, second, false);
    draw_1050(&app, context);
    let moved = context.debug_bounds("event-popover").unwrap().origin;
    assert!((moved.x - second.x).abs() < px(1.0) && (moved.y - second.y).abs() < px(1.0));
}

#[gpui::test]
fn a_docked_card_follows_the_pointer_one_to_one_and_returns_beside_its_event_on_release(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    let block = open_form(&app, context, &event);
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    drag_header_to(context, point(viewport.width - px(280.0), px(200.0)), true);
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, Some(Side::Right))
    });

    // Held away from both edges: exactly 1:1 from where it was grabbed.
    let wanted = point(viewport.width / 2.0 - px(300.0), px(260.0));
    let held = drag_header_to(context, wanted, false);
    draw_1050(&app, context);
    let form = context.debug_bounds("event-popover").unwrap();
    assert!(
        (form.left() - wanted.x).abs() < px(1.0),
        "{form:?} vs {wanted:?}"
    );
    assert!((form.top() - wanted.y).abs() < px(1.0));

    // Released there: not free, not docked; beside its event again.
    context.simulate_mouse_up(held, MouseButton::Left, Modifiers::default());
    draw_1050(&app, context);
    draw_1050(&app, context);
    app.read_with(context, |app, _| assert_eq!(app.form_dock, None));
    let back = context.debug_bounds("event-popover").unwrap();
    assert!(back.left() >= block.right() || back.right() <= block.left());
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

#[gpui::test]
fn a_drop_near_either_calendar_edge_docks_and_dragging_back_undocks(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    let block = open_form(&app, context, &event);
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    let content_left = app.read_with(context, |app, _| app.sidebar_width());

    // Left: within 96 px of the content column's edge, flush to it.
    drag_header_to(context, point(px(content_left + 40.0), px(200.0)), true);
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, Some(Side::Left))
    });
    let left = context.debug_bounds("event-popover").unwrap();
    assert!(
        (f32::from(left.left()) - content_left).abs() < 1.0,
        "{left:?}"
    );

    // Docked cards stay docked across navigation.
    app.update(context, |app, context| app.navigate(true, context));
    draw_1050(&app, context);
    assert_eq!(
        context.debug_bounds("event-popover").unwrap().left(),
        left.left()
    );

    // Right: flush to the window's edge.
    drag_header_to(context, point(viewport.width - px(300.0), px(200.0)), true);
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, Some(Side::Right))
    });
    let right = context.debug_bounds("event-popover").unwrap();
    assert!(
        (right.right() - viewport.width).abs() < px(1.0),
        "{right:?}"
    );

    // Toward the centre and out of both zones: undocked, back beside its event card.
    drag_header_to(
        context,
        point(viewport.width / 2.0 - px(140.0), px(300.0)),
        true,
    );
    draw_1050(&app, context);
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, None);
    });
    let back = context.debug_bounds("event-popover").unwrap();
    assert!(back.left() >= block.right() || back.right() <= block.left());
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
        let draft = &app.editor.as_ref().unwrap().base;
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
