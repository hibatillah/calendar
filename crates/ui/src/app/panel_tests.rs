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

#[gpui::test]
fn the_form_sits_beside_its_event_and_docks_and_undocks_by_dragging_its_header(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.open_editor(event.clone(), false, window, context)
    });
    // Two frames: the event block reports its bounds, then the form uses them.
    draw_1050(&app, context);
    draw_1050(&app, context);
    let block = app
        .read_with(context, |app, _| app.event_anchor.get())
        .expect("the block's bounds");
    // A test window is larger than what `draw` is given; the form follows the window.
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    let form = context.debug_bounds("event-popover").expect("the form");
    assert!(f32::from(form.size.width) <= FORM_WIDTH + 1.0);
    assert!(
        form.left() >= block.right() || form.right() <= block.left(),
        "beside the event, never over it"
    );
    assert!(form.right() <= viewport.width && form.bottom() <= viewport.height);

    // Drag to the right edge: docked there.
    let header = context.debug_bounds("editor-header").unwrap();
    context.simulate_mouse_down(header.center(), MouseButton::Left, Modifiers::default());
    context.simulate_mouse_move(
        point(viewport.width - px(10.0), px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    context.simulate_mouse_up(
        point(viewport.width - px(10.0), px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.form_dock, Some(Side::Right))
    });
    let docked = context.debug_bounds("event-popover").unwrap();
    assert!(docked.right() <= viewport.width && docked.right() >= viewport.width - px(20.0));

    // Drag it to the middle: it leaves the edge and returns to its event.
    let header = context.debug_bounds("editor-header").unwrap();
    context.simulate_mouse_down(header.center(), MouseButton::Left, Modifiers::default());
    context.simulate_mouse_move(
        point(viewport.width / 2.0, px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    context.simulate_mouse_up(
        point(viewport.width / 2.0, px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    draw_1050(&app, context);
    draw_1050(&app, context);
    app.read_with(context, |app, _| assert_eq!(app.form_dock, None));
    let back = context.debug_bounds("event-popover").unwrap();
    assert!(back.left() >= block.right() || back.right() <= block.left());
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
