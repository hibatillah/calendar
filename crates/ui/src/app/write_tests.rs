//! Write lifecycle in the views. The handle is disconnected, so nothing reaches Google: results
//! are fed through the model the way the service thread would.

use super::tests::event_at;
use super::*;
use crate::service::{
    AccountView, Update, WriteResult,
    snapshot::{CalendarView, PendingWrite},
};
use brief_google::Permissions;
use brief_sync::{OperationKind, WriteError, Written};
use core::prelude::v1::test;
use writes::Action;

pub(super) fn snapshot(
    events: &[CalendarEvent],
    writable: bool,
    pending: Vec<PendingWrite>,
) -> Snapshot {
    Snapshot {
        configured: true,
        accounts: vec![AccountView {
            account_id: "account".into(),
            email: "a@example.com".into(),
            name: "A".into(),
            permissions: Some(Permissions {
                calendar_list: true,
                read_events: true,
                write_events: true,
            }),
            error: None,
            calendars: vec![CalendarView {
                key: "account/work".into(),
                summary: "Work".into(),
                color: 0x8c9ef8,
                writable,
            }],
            ..Default::default()
        }],
        events: events.to_vec(),
        covered: Some((
            Utc::now() - Duration::days(30),
            Utc::now() + Duration::days(180),
        )),
        pending,
        ..Snapshot::default()
    }
}

pub(super) fn send(model: &Entity<Model>, context: &mut VisualTestContext, update: Update) {
    model.update(context, |model, context| {
        model.apply(update);
        context.notify();
    });
}

fn result(operation_id: &str, outcome: Result<Written, WriteError>) -> Update {
    Update::Write(WriteResult {
        operation_id: operation_id.into(),
        outcome,
    })
}

pub(super) fn world(
    context: &mut TestAppContext,
    writable: bool,
) -> (
    Entity<Model>,
    Entity<Shell>,
    CalendarEvent,
    &mut VisualTestContext,
) {
    context.update(gpui_kit::init);
    let model = context.new(|_| Model::default());
    let feed = model.clone();
    let (app, context) = context.add_window_view(|window, context| {
        Shell::new(
            window,
            context,
            false,
            model,
            Handle::disconnected(),
            Preferences::default(),
        )
    });
    let event = app.read_with(context, |app, _| event_at(app, app.date, 540));
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&event), writable, Vec::new())),
    );

    (feed, app, event, context)
}

fn moved(event: &CalendarEvent) -> CalendarEvent {
    CalendarEvent {
        start: event.start + Duration::minutes(30),
        end: event.end + Duration::minutes(30),
        ..event.clone()
    }
}

fn submit(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
    action: Action,
) -> Result<String, String> {
    app.update(context, |app, context| app.submit(action, context))
}

#[gpui::test]
fn moved_event_keeps_its_placement_while_saving_and_a_snapshot_does_not_undo_it(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    let target = moved(&event);
    let operation_id = submit(&app, context, Action::Update(target.clone())).unwrap();
    app.read_with(context, |app, _| {
        assert_eq!(app.events()[0].start, target.start);
        assert!(app.is_saving(&event.event_id));
    });

    // A background sync that still has the old version.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&event), true, Vec::new())),
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.events().len(), 1);
        assert_eq!(app.events()[0].start, target.start);
    });

    let confirmed = CalendarEvent {
        revision: 1,
        ..target
    };
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&confirmed), true, Vec::new())),
    );
    send(
        &feed,
        context,
        result(
            &operation_id,
            Ok(Written {
                event_id: "one".into(),
            }),
        ),
    );
    app.read_with(context, |app, _| {
        assert!(app.writes.is_empty());
        assert_eq!(&*app.events(), std::slice::from_ref(&confirmed));
        assert!(app.notices().is_empty());
    });
}

#[gpui::test]
fn failed_move_restores_the_position_and_says_why(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    let operation_id = submit(&app, context, Action::Update(moved(&event))).unwrap();
    send(
        &feed,
        context,
        result(&operation_id, Err(WriteError::NotApplied)),
    );
    app.read_with(context, |app, _| {
        assert_eq!(&*app.events(), std::slice::from_ref(&event));
        let notices = app.notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("did not apply"));
    });
}

#[gpui::test]
fn unknown_outcome_keeps_the_placement_until_the_pending_marker_clears(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    let target = moved(&event);
    let operation_id = submit(&app, context, Action::Update(target.clone())).unwrap();
    let pending = vec![PendingWrite {
        operation_id: operation_id.clone(),
        event_id: event.event_id.clone(),
        kind: OperationKind::Update,
    }];
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&event), true, pending)),
    );
    send(
        &feed,
        context,
        result(&operation_id, Err(WriteError::Unknown)),
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.events()[0].start, target.start);
        assert!(app.notices()[0].contains("Could not confirm"));
    });

    // Marker gone and the event unchanged: it was not saved.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&event), true, Vec::new())),
    );
    app.read_with(context, |app, _| {
        assert!(app.writes.is_empty());
        assert_eq!(&*app.events(), std::slice::from_ref(&event));
        assert!(app.notices()[0].contains("did not save"));
    });
}

#[gpui::test]
fn read_only_calendar_blocks_writes_before_anything_is_queued(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, false);
    for action in [Action::Update(moved(&event)), Action::Delete(event.clone())] {
        let reason = submit(&app, context, action).unwrap_err();
        assert!(reason.contains("read-only"));
    }
    app.read_with(context, |app, _| {
        assert!(app.writes.is_empty());
        let draft = app.draft(app.date, 600, 60);
        assert!(draft.unwrap_err().contains("Connect a Google account"));
    });
}

#[gpui::test]
fn dragging_moves_by_snapped_minutes_and_a_plain_click_only_opens_details(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.begin_gesture(
            GestureKind::Move,
            event.clone(),
            point(px(100.0), px(100.0)),
            context,
        );
        app.finish_gesture(window, context);
        assert!(app.writes.is_empty());
        assert_eq!(app.selected.as_ref(), Some(&event));

        app.begin_gesture(
            GestureKind::Move,
            event.clone(),
            point(px(100.0), px(100.0)),
            context,
        );
        // 22 px is exactly half an hour at the week view's 44 px per hour.
        app.move_gesture(point(px(100.0), px(122.0)), window, context);
        assert_eq!(app.events()[0].start, moved(&event).start);
        app.finish_gesture(window, context);
        assert_eq!(app.writes.len(), 1);
        assert_eq!(
            app.writes[0].placement.as_ref().unwrap().start,
            moved(&event).start
        );
    });
}

#[gpui::test]
fn drag_distance_maps_to_minutes_by_the_hour_height_of_the_view(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        // Half an hour is half the view's hour height: 22 px in the week, 26 px in the day view.
        for (view, half_hour) in [
            (GridView::Week, crate::theme::HOUR_HEIGHT / 2.0),
            (GridView::Day, crate::theme::DAY_HOUR_HEIGHT / 2.0),
        ] {
            app.view = view;
            app.begin_gesture(
                GestureKind::Move,
                event.clone(),
                point(px(100.0), px(100.0)),
                context,
            );
            app.move_gesture(point(px(100.0), px(100.0 + half_hour)), window, context);
            let preview = app.gesture.as_ref().unwrap().preview.clone().unwrap();
            assert_eq!(preview.start, moved(&event).start, "{view:?}");
            app.gesture = None;
        }
    });
}

#[gpui::test]
fn a_press_on_an_empty_day_starts_a_draft_at_the_snapped_time_of_that_column(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    app.update_in(context, |app, window, context| {
        let bounds = app.scroll.bounds();
        let day_width = app.day_width(window);
        // The second column, 10:35 (snaps to 10:30), measured from the live scroll position.
        let content_y = (10.0 * 60.0 + 35.0) * crate::theme::HOUR_HEIGHT / 60.0;
        let position = point(
            bounds.origin.x + px(GUTTER + 1.5 * day_width),
            bounds.origin.y + app.scroll.offset().y + px(content_y),
        );
        app.begin_create(position, window, context);
        let draft = &app.gesture.as_ref().expect("a create gesture").event;
        let expected = event_at(app, app.date + Duration::days(1), 630);
        assert_eq!(draft.start, expected.start);
        assert_eq!(draft.end, expected.start + Duration::hours(1));
    });
}

#[gpui::test]
fn changing_view_keeps_the_same_time_at_the_top_of_the_grid(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        let ten = 10.0 * crate::theme::HOUR_HEIGHT;
        app.scroll.set_offset(point(px(0.0), px(-ten)));
        app.set_view(GridView::Day, context);
        let day = f32::from(app.scroll.offset().y);
        assert!(
            (day + 10.0 * crate::theme::DAY_HOUR_HEIGHT).abs() < 0.01,
            "{day}"
        );
        app.set_view(GridView::Week, context);
        let week = f32::from(app.scroll.offset().y);
        assert!((week + ten).abs() < 0.01, "{week}");
    });
}

#[gpui::test]
fn resizing_changes_only_the_end(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.begin_gesture(
            GestureKind::Resize,
            event.clone(),
            point(px(100.0), px(100.0)),
            context,
        );
        // 44 px is exactly one hour.
        app.move_gesture(point(px(100.0), px(144.0)), window, context);
        app.finish_gesture(window, context);
        let placement = app.writes[0].placement.clone().unwrap();
        assert_eq!(placement.start, event.start);
        assert_eq!(placement.end, event.end + Duration::hours(1));
    });
}

#[gpui::test]
fn retry_after_not_applied_uses_a_new_operation_and_a_new_draft_id(context: &mut TestAppContext) {
    let (feed, app, _, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        let draft = app.draft(app.date, 600, 60).unwrap();
        app.open_sheet(draft, true, window, context);
        assert_eq!(app.events().len(), 2, "the open draft is visible");
    });
    let title = app.read_with(context, |app, _| app.sheet.as_ref().unwrap().title.clone());
    title.update_in(context, |input, window, context| {
        input.set_value("Lunch", window, context)
    });

    app.update(context, |app, context| app.save_sheet(context));
    let (first_operation, first_key) = app.read_with(context, |app, _| {
        let editor = app.sheet.as_ref().unwrap();
        assert_eq!(
            editor.in_flight.as_deref(),
            Some(&*app.writes[0].operation_id)
        );
        assert_eq!(
            app.events().len(),
            2,
            "the saving placement replaces the draft"
        );
        (
            app.writes[0].operation_id.clone(),
            app.writes[0].event_key.clone(),
        )
    });

    send(
        &feed,
        context,
        result(&first_operation, Err(WriteError::NotApplied)),
    );
    app.read_with(context, |app, _| {
        let editor = app.sheet.as_ref().expect("the draft stays open");
        assert!(editor.in_flight.is_none());
        assert!(editor.status.as_deref().unwrap().contains("did not apply"));
        assert!(app.writes.is_empty());
        assert_eq!(app.events().len(), 2, "the draft is visible again");
    });

    app.update(context, |app, context| app.save_sheet(context));
    app.read_with(context, |app, _| {
        assert_ne!(app.writes[0].operation_id, first_operation);
        assert_ne!(app.writes[0].event_key, first_key);
        assert_eq!(app.writes[0].placement.as_ref().unwrap().title, "Lunch");
    });
}

#[gpui::test]
fn stale_write_shows_the_newer_version(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    let operation_id = submit(&app, context, Action::Update(moved(&event))).unwrap();
    let newer = CalendarEvent {
        title: "Renamed elsewhere".into(),
        revision: 1,
        ..event
    };
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(std::slice::from_ref(&newer), true, Vec::new())),
    );
    send(
        &feed,
        context,
        result(&operation_id, Err(WriteError::Stale)),
    );
    app.read_with(context, |app, _| {
        assert_eq!(&*app.events(), std::slice::from_ref(&newer));
        assert_eq!(app.selected.as_ref(), Some(&newer));
        assert!(app.notices()[0].contains("Renamed elsewhere"));
    });
}

#[gpui::test]
fn the_event_menu_opens_on_right_click_and_duplicates_into_an_unsaved_editor(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    let draw = |app: &Entity<Shell>, context: &mut VisualTestContext| {
        context.draw(
            point(px(0.0), px(0.0)),
            size(px(1050.0), px(680.0)),
            |_, _| app.clone().into_any_element(),
        );
    };
    draw(&app, context);
    // The first column at 9:15, measured from where the grid actually starts and is scrolled to
    // (the test window is taller than a day, so the 6 AM offset may be clamped).
    let (grid_top, scrolled) = app.read_with(context, |app, _| {
        (
            f32::from(app.scroll.bounds().origin.y),
            f32::from(app.scroll.offset().y),
        )
    });
    let position = point(
        px(crate::theme::SIDEBAR_CALENDAR_WIDTH + 1.0 + GUTTER + 30.0),
        px(grid_top + scrolled + 9.25 * HOUR),
    );
    context.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    app.read_with(context, |app, _| {
        let menu = app.event_menu.as_ref().expect("the menu is open");
        assert_eq!(menu.event.event_id, event.event_id);
        assert!(app.gesture.is_none(), "a right click never starts a drag");
    });
    draw(&app, context);
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.event_menu.is_none()));

    app.update(context, |app, context| {
        app.open_event_menu(event.clone(), position, context)
    });
    draw(&app, context);
    context.simulate_keystrokes("ctrl-d");
    app.read_with(context, |app, _| {
        assert!(app.event_menu.is_none());
        let editor = app.sheet.as_ref().expect("the copy opens in the editor");
        assert!(editor.create);
        assert_ne!(editor.base.event_id, event.event_id);
        assert_eq!(
            (editor.base.start, editor.base.end),
            (event.start, event.end)
        );
        assert!(app.writes.is_empty(), "nothing is written before Save");
    });
}

#[gpui::test]
fn the_event_menu_delete_key_needs_a_writable_calendar(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, false);
    app.update(context, |app, context| {
        app.open_event_menu(event.clone(), point(px(400.0), px(300.0)), context)
    });
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    context.simulate_keystrokes("delete");
    app.read_with(context, |app, _| {
        assert!(app.event_menu.is_none());
        assert!(app.writes.is_empty(), "a read-only event is never deleted");
        assert_eq!(app.events().len(), 1);
    });
}

fn with_extras(mut snapshot: Snapshot, can_edit_colors: bool) -> Snapshot {
    use crate::service::snapshot::{AccountExtras, SnapshotExtras};

    let mut extras = SnapshotExtras::default();
    extras.account_extras.insert(
        "account".into(),
        AccountExtras {
            default_calendar_key: Some("account/work".into()),
            can_edit_calendar_colors: can_edit_colors,
        },
    );
    snapshot.extras = Box::new(extras);
    snapshot
}

fn color_result(operation_id: &str, outcome: Result<u32, WriteError>) -> Update {
    Update::CalendarColor(crate::service::CalendarColorResult {
        operation_id: operation_id.into(),
        account_id: "account".into(),
        calendar_id: "work".into(),
        outcome,
    })
}

#[gpui::test]
fn a_chosen_calendar_colour_shows_at_once_and_is_dropped_when_google_refuses(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    send(
        &feed,
        context,
        Update::Snapshot(with_extras(
            snapshot(std::slice::from_ref(&event), true, Vec::new()),
            true,
        )),
    );
    app.update(context, |app, context| {
        app.choose_calendar_color("account/work", 0xdc2127, context)
    });
    let operation_id = app.read_with(context, |app, _| {
        assert_eq!(app.calendar_color_override("account/work"), Some(0xdc2127));
        assert_eq!(
            app.event_color(&app.events()[0]),
            0xdc2127,
            "the grid follows at once"
        );
        app.pending_calendar_colors[0].operation_id.clone()
    });

    send(
        &feed,
        context,
        color_result(&operation_id, Err(WriteError::ReadOnly)),
    );
    app.read_with(context, |app, _| {
        assert!(app.pending_calendar_colors.is_empty());
        assert_eq!(
            app.event_color(&app.events()[0]),
            app.derived_calendar_colors["account/work"],
            "rolled back to the derived colour"
        );
        assert!(app.write_notice.is_some());
    });
}

#[gpui::test]
fn an_event_without_its_own_colour_shows_the_colour_of_its_sidebar_tile_with_no_write_running(
    context: &mut TestAppContext,
) {
    let (_feed, app, _event, context) = world(context, true);
    app.read_with(context, |app, _| {
        assert!(app.writes.is_empty() && app.pending_calendar_colors.is_empty());
        let tile = app.calendar_display_color("account/work").unwrap();
        assert_ne!(tile, 0x8c9ef8, "Google's colour is not one of the eight");
        assert!(matches!(app.events(), std::borrow::Cow::Borrowed(_)));
        assert_eq!(app.event_color(&app.events()[0]), tile);
    });
}

#[gpui::test]
fn an_unconfirmed_calendar_colour_stays_shown_and_can_be_retried(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    send(
        &feed,
        context,
        Update::Snapshot(with_extras(
            snapshot(std::slice::from_ref(&event), true, Vec::new()),
            true,
        )),
    );
    app.update(context, |app, context| {
        app.choose_calendar_color("account/work", 0x5484ed, context)
    });
    let first = app.read_with(context, |app, _| {
        app.pending_calendar_colors[0].operation_id.clone()
    });
    send(
        &feed,
        context,
        color_result(&first, Err(WriteError::Unknown)),
    );
    app.read_with(context, |app, _| {
        assert!(app.pending_calendar_colors[0].unknown);
        assert_eq!(app.calendar_color_override("account/work"), Some(0x5484ed));
    });

    app.update(context, |app, context| {
        app.retry_calendar_color("account/work", context)
    });
    let second = app.read_with(context, |app, _| {
        assert_eq!(app.pending_calendar_colors.len(), 1);
        assert!(!app.pending_calendar_colors[0].unknown);
        app.pending_calendar_colors[0].operation_id.clone()
    });
    assert_ne!(first, second);
    send(&feed, context, color_result(&second, Ok(0x5484ed)));
    app.read_with(context, |app, _| {
        assert!(app.pending_calendar_colors.is_empty())
    });
}

#[gpui::test]
fn a_calendar_colour_needs_the_wider_grant(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    send(
        &feed,
        context,
        Update::Snapshot(with_extras(
            snapshot(std::slice::from_ref(&event), true, Vec::new()),
            false,
        )),
    );
    app.update(context, |app, context| {
        app.choose_calendar_color("account/work", 0x5484ed, context)
    });
    app.read_with(context, |app, _| {
        assert!(app.pending_calendar_colors.is_empty())
    });
}

#[gpui::test]
fn an_event_colour_is_placed_at_once_and_restored_when_the_write_fails(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.choose_event_color(&event, Some("11"), context)
    });
    let operation_id = app.read_with(context, |app, _| {
        assert_eq!(app.events()[0].color, 0xdc2127);
        assert!(app.is_saving(&event.event_id));
        app.writes[0].operation_id.clone()
    });

    send(
        &feed,
        context,
        result(&operation_id, Err(WriteError::ReadOnly)),
    );
    app.read_with(context, |app, _| {
        assert!(app.writes.is_empty());
        assert_eq!(
            app.event_color(&app.events()[0]),
            app.calendar_display_color("account/work").unwrap()
        );
        assert!(!app.notices().is_empty());
    });
}

#[gpui::test]
fn the_event_menu_marks_nothing_on_a_read_only_calendar(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, false);
    app.update(context, |app, context| {
        app.choose_event_color(&event, Some("3"), context)
    });
    app.read_with(context, |app, _| assert!(app.writes.is_empty()));
}

fn recurring_world(
    context: &mut TestAppContext,
) -> (
    Entity<Model>,
    Entity<Shell>,
    CalendarEvent,
    &mut VisualTestContext,
) {
    let (feed, app, event, context) = world(context, true);
    let mut with_series = snapshot(std::slice::from_ref(&event), true, Vec::new());
    with_series.recurring = std::iter::once(event.event_id.clone()).collect();
    send(&feed, context, Update::Snapshot(with_series));

    (feed, app, event, context)
}

#[gpui::test]
fn deleting_an_occurrence_of_a_repeating_event_asks_first_and_cancel_writes_nothing(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = recurring_world(context);
    app.update(context, |app, context| {
        app.request_delete(event.clone(), context)
    });
    app.read_with(context, |app, _| {
        assert!(app.delete_confirm.is_some() && app.writes.is_empty());
        assert!(app.modal_open());
    });
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    assert!(context.debug_bounds("delete-confirm").is_some());

    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(app.delete_confirm.is_none() && app.writes.is_empty());
    });
}

#[gpui::test]
fn confirming_deletes_the_occurrence_and_a_single_event_is_deleted_at_once(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = recurring_world(context);
    app.update(context, |app, context| {
        app.request_delete(event.clone(), context);
        app.delete_confirm = None;
        app.delete_event(event.clone(), context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.writes.len(), 1);
        assert!(
            app.writes[0].placement.is_none(),
            "a delete hides the event"
        );
    });

    let (_feed, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.request_delete(event.clone(), context)
    });
    app.read_with(context, |app, _| {
        assert!(app.delete_confirm.is_none());
        assert_eq!(app.writes.len(), 1);
    });
}

#[gpui::test]
fn a_read_only_event_says_so_in_a_banner_and_offers_no_edit(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, false);
    app.update(context, |app, context| {
        app.selected = Some(event.clone());
        context.notify();
    });
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    assert!(context.debug_bounds("event-read-only").is_some());
    assert!(context.debug_bounds("delete-event").is_none());
}

#[gpui::test]
fn a_failed_save_shows_the_reason_in_an_error_banner_inside_the_form(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.selected = Some(event.clone());
        app.open_sheet(event.clone(), false, window, context);
        if let Some(editor) = &mut app.sheet {
            editor.status = Some("Google did not accept the change.".into());
        }
        context.notify();
    });
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    assert!(context.debug_bounds("editor-error").is_some());
}

pub(super) fn draw_1050(app: &Entity<Shell>, context: &mut VisualTestContext) {
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
}

#[gpui::test]
fn the_form_lists_reminders_follows_defaults_until_changed_and_adds_and_removes(
    context: &mut TestAppContext,
) {
    use brief_model::{EventReminders, ReminderMethod, ReminderOverride};

    let (feed, app, event, context) = world(context, true);
    let mut shown = with_extras(
        snapshot(std::slice::from_ref(&event), true, Vec::new()),
        true,
    );
    shown.extras.calendar_default_reminders.insert(
        "account/work".into(),
        vec![
            ReminderOverride {
                method: ReminderMethod::Popup,
                minutes_before_start: 30,
            },
            ReminderOverride {
                method: ReminderMethod::Email,
                minutes_before_start: 60,
            },
        ],
    );
    send(&feed, context, Update::Snapshot(shown));
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), false, window, context)
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("reminder-30").is_some());
    assert!(context.debug_bounds("reminders-follow-defaults").is_some());
    app.read_with(context, |app, _| {
        let editor = app.sheet.as_ref().unwrap();
        // Untouched: nothing is sent, so the event keeps following the calendar.
        assert_eq!(
            app.reminders_to_send(&editor.reminders, &editor.base, false, "account/work"),
            Ok(None)
        );
    });

    app.update(context, |app, context| app.add_form_reminder(5, context));
    draw_1050(&app, context);
    assert!(context.debug_bounds("reminder-5").is_some());
    assert!(context.debug_bounds("reminders-follow-defaults").is_none());
    app.read_with(context, |app, _| {
        let editor = app.sheet.as_ref().unwrap();
        assert_eq!(editor.reminders.own, Some(vec![30, 5]));
        // Switching to its own list keeps the default email reminder.
        let sent = app
            .reminders_to_send(&editor.reminders, &editor.base, false, "account/work")
            .unwrap();
        let Some(EventReminders::Custom(list)) = sent else {
            panic!("an own list is sent");
        };
        assert!(
            list.iter()
                .any(|r| r.method == ReminderMethod::Email && r.minutes_before_start == 60)
        );
        assert_eq!(
            list.iter()
                .filter(|r| r.method == ReminderMethod::Popup)
                .count(),
            2
        );
    });

    app.update(context, |app, context| {
        app.remove_form_reminder(30, context);
        app.remove_form_reminder(5, context);
    });
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(app.sheet.as_ref().unwrap().reminders.own, Some(Vec::new()));
    });
}

#[gpui::test]
fn at_most_five_reminders_and_the_reminders_row_opens_a_preset_list_outside_the_sheet(
    context: &mut TestAppContext,
) {
    let (_feed, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), true, window, context)
    });
    draw_1050(&app, context);
    assert!(
        context.debug_bounds("reminder-add").is_none(),
        "there is no Add reminder button"
    );
    let row = context
        .debug_bounds("sheet-reminders-header")
        .expect("the reminders row");
    context.simulate_click(row.center(), Modifiers::default());
    draw_1050(&app, context);
    let list = context
        .debug_bounds("sheet-picker")
        .expect("the preset list");
    let sheet = context.debug_bounds("event-popover").unwrap();
    assert!(list.right() <= sheet.left() || list.left() >= sheet.right());
    assert!(context.debug_bounds("reminder-preset-0").is_some());
    assert!(
        context.debug_bounds("reminder-custom").is_none(),
        "there is no Custom entry"
    );
    let five = context.debug_bounds("reminder-preset-5").unwrap();
    context.simulate_click(five.center(), Modifiers::default());
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert!(sheet.extras.picker.is_none(), "choosing closes the list");
        assert!(
            sheet
                .reminders
                .own
                .as_ref()
                .is_some_and(|own| own.contains(&5))
        );
    });

    app.update(context, |app, context| {
        for minutes in [0, 5, 30, 60, 1440] {
            app.add_form_reminder(minutes, context);
        }
        app.add_form_reminder(15, context);
    });
    app.read_with(context, |app, _| {
        let reminders = &app.sheet.as_ref().unwrap().reminders;
        assert!(reminders.error.is_some(), "a sixth reminder is refused");
        assert!(reminders.own.as_ref().is_some_and(|own| own.len() <= 5));
    });
}

#[gpui::test]
fn a_drag_shows_its_tooltip_and_a_moved_event_leaves_a_dashed_ghost(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.begin_gesture(
            GestureKind::Move,
            event.clone(),
            point(px(100.0), px(100.0)),
            context,
        );
        app.move_gesture(point(px(100.0), px(122.0)), window, context);
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("drag-tooltip").is_some());
    assert!(context.debug_bounds("drag-ghost").is_some());

    // Resizing has a tooltip but no ghost.
    app.update_in(context, |app, window, context| {
        app.gesture = None;
        app.begin_gesture(
            GestureKind::Resize,
            event.clone(),
            point(px(100.0), px(100.0)),
            context,
        );
        app.move_gesture(point(px(100.0), px(122.0)), window, context);
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("drag-tooltip").is_some());
    assert!(context.debug_bounds("drag-ghost").is_none());
}

#[gpui::test]
fn the_pointer_highlights_the_half_hour_slot_under_it_and_not_the_gutter(
    context: &mut TestAppContext,
) {
    let (_, app, _event, context) = world(context, true);
    draw_1050(&app, context);
    let (bounds, gutter) =
        app.read_with(context, |app, _| (app.scroll.bounds(), app.gutter_width()));

    context.simulate_mouse_move(
        point(
            bounds.origin.x + px(gutter + 80.0),
            bounds.origin.y + px(40.0),
        ),
        None,
        Modifiers::default(),
    );
    app.read_with(context, |app, _| assert!(app.hover_slot.is_some()));
    draw_1050(&app, context);
    assert!(context.debug_bounds("hover-slot").is_some());

    context.simulate_mouse_move(
        point(bounds.origin.x + px(10.0), bounds.origin.y + px(40.0)),
        None,
        Modifiers::default(),
    );
    app.read_with(context, |app, _| assert!(app.hover_slot.is_none()));
}

#[gpui::test]
fn several_events_are_selected_with_ctrl_and_duplicated_or_deleted_together(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.toggle_multi_selection(&event.event_id, context)
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("selection-bar").is_some());

    app.update(context, |app, context| app.duplicate_selection(context));
    app.read_with(context, |app, _| {
        assert_eq!(app.writes.len(), 1, "one copy is queued");
        assert!(app.multi_selected.is_empty());
        assert_eq!(app.events().len(), 2);
    });

    app.update(context, |app, context| {
        app.toggle_multi_selection(&event.event_id, context);
        app.delete_selection(context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.writes.len(), 2);
        assert!(app.writes.iter().any(|write| write.placement.is_none()));
    });

    // Escape clears a selection without writing.
    app.update(context, |app, context| {
        app.toggle_multi_selection("account/work/other", context)
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));
}

/// The point on the grid at `minute` of the second day column, measured from the live bounds and
/// scroll position (the same formula the hover highlight uses).
fn grid_position(app: &Shell, window: &Window, minute: f32) -> Point<Pixels> {
    let bounds = app.scroll.bounds();
    let day_width = app.day_width(window);
    point(
        bounds.origin.x + px(GUTTER + 1.5 * day_width),
        bounds.origin.y + app.scroll.offset().y + px(minute * crate::theme::HOUR_HEIGHT / 60.0),
    )
}

#[gpui::test]
fn a_press_lands_in_the_slot_the_hover_highlight_shows(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    draw_1050(&app, context);
    // 13:00 to 13:29 is one slot: the top, the middle and the bottom all create 13:00.
    for minute in [780.0, 790.0, 797.0, 809.9] {
        app.update_in(context, |app, window, context| {
            let position = grid_position(app, window, minute);
            app.update_hover_slot(position, window, context);
            assert_eq!(app.hover_slot, Some((1, 780)), "{minute}");
            app.begin_create(position, window, context);
            let draft = &app.gesture.as_ref().expect("a create gesture").event;
            let expected = event_at(app, app.date + Duration::days(1), 780);
            assert_eq!(draft.start, expected.start, "{minute}");
            app.gesture = None;
            app.hover_slot = None;
        });
    }
}

#[gpui::test]
fn dragging_from_13_to_15_creates_13_to_15_also_scrolled_and_with_a_banner(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, _| {
        app.store_error = Some("The cache could not be read.".into());
    });
    draw_1050(&app, context);
    for scrolled in [false, true] {
        if scrolled {
            app.update(context, |app, _| {
                app.scroll
                    .set_offset(point(px(0.0), px(-9.0 * crate::theme::HOUR_HEIGHT)));
            });
            draw_1050(&app, context);
        }
        app.update_in(context, |app, window, context| {
            let from = grid_position(app, window, 13.0 * 60.0 + 7.0);
            // Somewhere in the 14:30 slot, the last one of the drag.
            let to = grid_position(app, window, 14.0 * 60.0 + 41.0);
            app.begin_create(from, window, context);
            app.move_gesture(to, window, context);
            let preview = app
                .gesture
                .as_ref()
                .and_then(|gesture| gesture.preview.clone())
                .expect("a preview");
            let day = app.date + Duration::days(1);
            assert_eq!(preview.start, event_at(app, day, 780).start, "{scrolled}");
            assert_eq!(preview.end, event_at(app, day, 900).start, "{scrolled}");
            app.gesture = None;
        });
    }
}

#[gpui::test]
fn email_reminders_that_brief_keeps_count_against_the_limit_of_five(context: &mut TestAppContext) {
    use brief_model::{ReminderMethod, ReminderOverride};

    let (feed, app, event, context) = world(context, true);
    let mut shown = with_extras(
        snapshot(std::slice::from_ref(&event), true, Vec::new()),
        true,
    );
    shown.extras.calendar_default_reminders.insert(
        "account/work".into(),
        vec![ReminderOverride {
            method: ReminderMethod::Email,
            minutes_before_start: 60,
        }],
    );
    send(&feed, context, Update::Snapshot(shown));
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), true, window, context)
    });
    app.update(context, |app, context| {
        for minutes in [0, 5, 30, 1440] {
            app.add_form_reminder(minutes, context);
        }
    });
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert_eq!(sheet.reminders.own.as_ref().map(Vec::len), Some(4));
        assert_eq!(
            app.form_reminder_room(sheet),
            0,
            "the hidden email is the fifth"
        );
        assert!(sheet.reminders.error.is_none());
    });
    app.update(context, |app, context| app.add_form_reminder(15, context));
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert_eq!(sheet.reminders.own.as_ref().map(Vec::len), Some(4));
        assert!(sheet.reminders.error.is_some(), "a fifth popup is refused");
        let saved = app
            .reminders_to_send(&sheet.reminders, &sheet.base, true, "account/work")
            .unwrap()
            .unwrap();
        assert!(saved.validate().is_ok(), "what is sent stays within five");
    });
}
