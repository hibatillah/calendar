//! Regressions from the interaction review: dimmed layers and the header strip, the month view's
//! focus month and wheel, keys that must not reach the grid, the editor against right clicks, the
//! multi-selection, popover dismissal, the hover slot, banners, zones and the 960 x 600 minimum
//! size. The test window is 1920 x 1080 unless a test resizes it.

use super::write_tests::{draw_1050, send, snapshot, world};
use super::*;
use crate::service::{Update, snapshot::SnapshotExtras};
use crate::theme::HEADER_HEIGHT;
use core::prelude::v1::test;

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn to_minimum(context: &mut VisualTestContext) {
    context.simulate_resize(size(px(960.0), px(600.0)));
}

fn draw_minimum(app: &Entity<Shell>, context: &mut VisualTestContext) {
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(960.0), px(600.0)),
        |_, _| app.clone().into_any_element(),
    );
}

/// The dimmed layer leaves the header strip to `modal-chrome` (drag and window controls above
/// it), and its card stays below the strip.
fn assert_strip_and_card(app: &Entity<Shell>, context: &mut VisualTestContext, card: &'static str) {
    draw_minimum(app, context);
    let strip = context
        .debug_bounds("modal-chrome")
        .unwrap_or_else(|| panic!("{card}: the header strip above the dim layer"));
    assert_eq!(f32::from(strip.top()), 0.0, "{card}");
    assert_eq!(f32::from(strip.size.height), HEADER_HEIGHT, "{card}");
    let card_bounds = context
        .debug_bounds(card)
        .unwrap_or_else(|| panic!("{card} is drawn"));
    assert!(
        f32::from(card_bounds.top()) >= HEADER_HEIGHT,
        "{card}: {card_bounds:?}"
    );
    assert!(f32::from(card_bounds.bottom()) <= 600.0, "{card}");
}

#[gpui::test]
fn every_dimmed_layer_keeps_the_window_controls_reachable_at_960_by_600(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    to_minimum(context);
    app.update(context, |app, _| app.demo = true);

    app.update_in(context, |app, window, context| {
        app.open_settings("general", window, context)
    });
    assert_strip_and_card(&app, context, "settings-dialog");
    context.simulate_keystrokes("escape");

    app.update_in(context, |app, window, context| {
        app.open_command_bar(window, context)
    });
    assert_strip_and_card(&app, context, "command-bar");
    context.simulate_keystrokes("escape");

    app.update(context, |app, context| {
        app.shortcuts_open = true;
        context.notify();
    });
    assert_strip_and_card(&app, context, "shortcuts-dialog");
    context.simulate_keystrokes("escape");

    app.update(context, |app, context| {
        app.delete_confirm = Some(event.clone());
        context.notify();
    });
    assert_strip_and_card(&app, context, "delete-confirm");
    context.simulate_keystrokes("escape");

    // Setup cannot be dismissed, so the strip is its only way to move or close the window.
    app.update_in(context, |app, window, context| {
        app.snapshot = Arc::new(Snapshot::default());
        app.setup = true;
        app.open_settings("google", window, context);
    });
    assert_strip_and_card(&app, context, "settings-dialog");
}

#[gpui::test]
fn the_mini_month_names_the_focused_month_in_the_month_view(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        app.preferences.sunday_first = false;
        app.date = date(2026, 12, 7);
        app.set_view(GridView::Month, context);
        // The grid starts on 28 December; the middle of its third row is in January.
        app.scroll_weeks(-4.0 * 48.0, context);
        assert_eq!(app.date, date(2026, 12, 28));
    });
    draw_1050(&app, context);

    assert!(context.debug_bounds("mini-month-January 2027").is_some());
    assert!(context.debug_bounds("mini-month-December 2026").is_none());
}

#[gpui::test]
fn there_is_no_scrolled_pill_and_t_still_returns_to_today(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        app.set_view(GridView::Month, context);
        app.scroll_weeks(-12.0 * 48.0, context)
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("jump-to-today").is_none());
    let away = app.read_with(context, |app, _| app.date);

    context.simulate_keystrokes("t");
    draw_1050(&app, context);
    app.read_with(context, |app, _| {
        assert_ne!(app.date, away, "T went back to today")
    });
    assert!(context.debug_bounds("jump-to-today").is_none());
}

#[gpui::test]
fn digits_set_the_days_shown_only_outside_text_fields_and_dialogs(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, true);
    draw_1050(&app, context);

    // Opening the editor closes the floating layers of the grid.
    app.update(context, |app, context| {
        app.day_count_open = true;
        context.notify();
    });
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), false, window, context)
    });
    app.read_with(context, |app, _| assert!(!app.day_count_open));

    // A stale popover must not take digits typed into the form.
    app.update(context, |app, _| app.day_count_open = true);
    context.simulate_keystrokes("3");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 7));

    // Nor the digits of the command bar.
    app.update_in(context, |app, window, context| {
        app.sheet = None;
        app.selected = None;
        app.open_command_bar(window, context);
        app.day_count_open = true;
    });
    context.simulate_keystrokes("3");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 7));
}

#[gpui::test]
fn a_wheel_notch_in_lines_moves_the_month_grid_by_one_week(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        app.preferences.sunday_first = false;
        app.date = date(2026, 12, 7);
        app.set_view(GridView::Month, context);
    });
    draw_1050(&app, context);
    let start = app.read_with(context, |app, _| app.date);
    let at = point(px(700.0), px(300.0));
    context.simulate_mouse_move(at, None, Modifiers::default());

    context.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, -1.0)),
        ..Default::default()
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.date, start + Duration::days(7));
    });
    context.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, 1.0)),
        ..Default::default()
    });
    app.read_with(context, |app, _| assert_eq!(app.date, start));
}

#[gpui::test]
fn an_open_editor_survives_a_right_click_or_ctrl_click_and_gives_way_to_a_plain_click(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    let other = CalendarEvent {
        event_id: "account/work/two".into(),
        ..event.clone()
    };
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), false, window, context)
    });

    app.update(context, |app, context| {
        app.open_event_menu(other.clone(), point(px(300.0), px(300.0)), context);
        app.toggle_multi_selection(&other.event_id, context);
    });
    app.read_with(context, |app, _| {
        assert!(app.event_menu.is_none(), "no menu under a visible form");
        assert!(app.multi_selected.is_empty());
        assert!(
            app.sheet.is_some() && app.selected.is_some(),
            "still visible"
        );
    });

    // A plain click on another event shows that event, not the form of the first.
    app.update(context, |app, context| {
        app.show_details(other.clone(), context)
    });
    app.read_with(context, |app, _| {
        assert!(
            app.sheet
                .as_ref()
                .is_none_or(|sheet| sheet.base.event_id == "account/work/two"),
            "never the form of the first"
        );
        assert_eq!(
            app.selected.as_ref().map(|event| event.event_id.as_str()),
            Some("account/work/two")
        );
    });
}

#[gpui::test]
fn control_k_obeys_the_guards_of_the_other_shortcuts_and_a_module_switch_resets_overlays(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    draw_1050(&app, context);

    app.update(context, |app, _| app.shortcuts_open = true);
    context.simulate_keystrokes("ctrl-k");
    app.read_with(context, |app, _| {
        assert!(app.command_bar.is_none() && app.shortcuts_open)
    });
    app.update(context, |app, _| {
        app.shortcuts_open = false;
        app.delete_confirm = Some(event.clone());
    });
    context.simulate_keystrokes("ctrl-k");
    app.read_with(context, |app, _| assert!(app.command_bar.is_none()));

    app.update_in(context, |app, window, context| {
        app.delete_confirm = None;
        app.open_command_bar(window, context);
    });
    context.simulate_keystrokes("ctrl-k");
    app.read_with(context, |app, _| {
        assert!(app.command_bar.is_none(), "Ctrl+K closes its own bar")
    });

    app.update(context, |app, context| {
        app.shortcuts_open = true;
        app.delete_confirm = Some(event.clone());
        app.multi_selected = vec![event.event_id.clone()];
        app.help_menu_open = true;
        app.reset_overlays();
        context.notify();
    });
    app.read_with(context, |app, _| {
        assert!(!app.shortcuts_open && !app.help_menu_open);
        assert!(app.delete_confirm.is_none() && app.multi_selected.is_empty());
    });
}

fn two_events_world(
    context: &mut TestAppContext,
) -> (
    Entity<Model>,
    Entity<Shell>,
    CalendarEvent,
    CalendarEvent,
    &mut VisualTestContext,
) {
    let (feed, app, first, context) = world(context, true);
    let second = CalendarEvent {
        event_id: "account/work/two".into(),
        start: first.start + Duration::hours(3),
        end: first.end + Duration::hours(3),
        read_only: true,
        ..first.clone()
    };
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(&[first.clone(), second.clone()], true, Vec::new())),
    );

    (feed, app, first, second, context)
}

#[gpui::test]
fn the_multi_selection_ends_with_the_view_the_date_the_module_and_calendar_visibility(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    let select = |context: &mut VisualTestContext| {
        app.update(context, |app, context| {
            app.multi_selected = vec![event.event_id.clone()];
            context.notify();
        })
    };

    select(context);
    app.update(context, |app, context| app.set_view(GridView::Day, context));
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));

    select(context);
    app.update(context, |app, context| app.navigate(true, context));
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));

    select(context);
    app.update(context, |app, _| app.go_today());
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));

    select(context);
    app.update(context, |app, _| {
        app.toggle_calendar_visibility("account/work")
    });
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));
}

#[gpui::test]
fn the_selection_bar_counts_existing_events_and_is_not_drawn_in_the_month_view(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    app.update(context, |app, context| {
        app.multi_selected = vec!["gone".into()];
        context.notify();
    });
    draw_1050(&app, context);
    assert!(
        context.debug_bounds("selection-bar").is_none(),
        "an id with no event does not count"
    );

    app.update(context, |app, context| {
        app.multi_selected = vec!["gone".into(), event.event_id.clone()];
        context.notify();
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("selection-bar").is_some());
    app.read_with(context, |app, _| assert_eq!(app.selection_count(), 1));

    app.update(context, |app, context| {
        app.set_view(GridView::Month, context);
        app.multi_selected = vec![event.event_id.clone()];
        context.notify();
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("selection-bar").is_none());
}

#[gpui::test]
fn a_bulk_delete_goes_past_what_cannot_be_deleted_and_keeps_those_selected(
    context: &mut TestAppContext,
) {
    let (_, app, first, second, context) = two_events_world(context);
    app.update(context, |app, context| {
        app.multi_selected = vec![first.event_id.clone(), second.event_id.clone()];
        app.delete_selection(context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.writes.len(), 1, "the writable event was deleted");
        assert_eq!(app.multi_selected, vec![second.event_id.clone()]);
        assert!(app.write_notice.is_some(), "the read-only one is explained");
    });
}

#[gpui::test]
fn a_bulk_delete_asks_first_for_a_repeating_event_like_a_single_delete(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    let mut repeating = snapshot(std::slice::from_ref(&event), true, Vec::new());
    repeating.recurring.insert(event.event_id.clone());
    send(&feed, context, Update::Snapshot(repeating));

    app.update(context, |app, context| {
        app.multi_selected = vec![event.event_id.clone()];
        app.delete_selection(context);
    });
    app.read_with(context, |app, _| {
        assert!(app.delete_confirm.is_some(), "the occurrence asks first");
        assert!(app.writes.is_empty());
        assert_eq!(app.multi_selected.len(), 1);
    });

    // Confirming deletes it and takes it out of the selection.
    app.update(context, |app, context| {
        app.delete_confirm = None;
        app.delete_event(event.clone(), context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.writes.len(), 1);
        assert!(app.multi_selected.is_empty());
    });
}

#[gpui::test]
fn bulk_duplicate_removes_each_copied_event_from_the_selection(context: &mut TestAppContext) {
    let (_, app, first, second, context) = two_events_world(context);
    app.update(context, |app, context| {
        app.multi_selected = vec![first.event_id.clone(), second.event_id.clone()];
        app.duplicate_selection(context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(
            app.writes.len(),
            2,
            "both are copied, the read-only one too"
        );
        assert!(app.multi_selected.is_empty());
    });
}

#[gpui::test]
fn escape_closes_a_dialog_before_it_clears_the_selection(context: &mut TestAppContext) {
    let (_, app, event, context) = world(context, true);
    draw_1050(&app, context);
    app.update(context, |app, _| {
        app.multi_selected = vec![event.event_id.clone()];
        app.delete_confirm = Some(event.clone());
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(app.delete_confirm.is_none());
        assert_eq!(app.multi_selected.len(), 1, "the selection waits");
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.multi_selected.is_empty()));
}

#[gpui::test]
fn the_help_menu_closes_on_a_click_outside_and_keeps_the_header_chips_clickable(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    draw_1050(&app, context);

    app.update(context, |app, context| {
        app.help_menu_open = true;
        context.notify();
    });
    draw_1050(&app, context);
    context.simulate_click(point(px(700.0), px(300.0)), Modifiers::default());
    app.read_with(context, |app, _| assert!(!app.help_menu_open));

    // With the zone menu open, the backdrop starts under the day header row.
    let chip = context.debug_bounds("zone-chip-primary").expect("the chip");
    context.simulate_click(chip.center(), Modifiers::default());
    draw_1050(&app, context);
    let backdrop = context
        .debug_bounds("calendar-layer-backdrop")
        .expect("the backdrop");
    let button = context
        .debug_bounds("day-count-button")
        .expect("the button");
    assert!(backdrop.top() >= button.bottom(), "{backdrop:?} {button:?}");
    context.simulate_click(button.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(app.zone_menu.is_none() && app.day_count_open, "switched");
    });
}

#[gpui::test]
fn dismissing_a_popover_with_a_click_gives_the_keyboard_back_to_the_window(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    draw_1050(&app, context);
    let button = context
        .debug_bounds("day-count-button")
        .expect("the button");
    context.simulate_click(button.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(app.day_count_open));
    draw_1050(&app, context);

    context.simulate_click(point(px(700.0), px(400.0)), Modifiers::default());
    let focused = app.update_in(context, |app, window, _| app.focus.is_focused(window));
    assert!(focused);
    app.read_with(context, |app, _| assert!(!app.day_count_open));
}

#[gpui::test]
fn header_navigation_closes_open_layers(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        app.day_count_open = true;
        app.navigate(true, context);
        assert!(!app.day_count_open);
        app.day_count_open = true;
        app.go_today();
        assert!(!app.day_count_open);
    });
}

fn hover_at(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
    from_left: f32,
) -> Option<(i64, u32)> {
    let (bounds, gutter) =
        app.read_with(context, |app, _| (app.scroll.bounds(), app.gutter_width()));
    context.simulate_mouse_move(
        point(
            bounds.origin.x + px(gutter + from_left),
            bounds.origin.y + px(40.0),
        ),
        None,
        Modifiers::default(),
    );

    app.read_with(context, |app, _| app.hover_slot)
}

#[gpui::test]
fn the_hover_slot_reaches_a_partly_visible_last_column_and_clears_on_every_change(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    to_minimum(context);
    app.update(context, |app, context| {
        app.horizontal_fraction = 0.5;
        context.notify();
    });
    draw_minimum(&app, context);

    // 7 columns of about 94 px, shifted half a column: the 8th shows its first 47 px.
    let slot = hover_at(&app, context, 650.0);
    assert_eq!(slot.map(|(day, _)| day), Some(7), "{slot:?}");

    context.simulate_event(ScrollEvent {
        position: point(px(500.0), px(300.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-10.0))),
        ..Default::default()
    });
    app.read_with(context, |app, _| {
        assert!(app.hover_slot.is_none(), "scroll")
    });

    for change in 0..3 {
        app.update(context, |app, _| app.horizontal_fraction = 0.0);
        assert!(hover_at(&app, context, 100.0).is_some());
        app.update(context, |app, context| match change {
            0 => app.go_today(),
            1 => app.set_view(GridView::Day, context),
            _ => app.calendar_menu = Some(("account/work".into(), point(px(300.0), px(300.0)))),
        });
        if change == 2 {
            assert!(hover_at(&app, context, 100.0).is_none(), "a menu is open");
        } else {
            app.read_with(context, |app, _| assert!(app.hover_slot.is_none()));
        }
        app.update(context, |app, context| {
            app.calendar_menu = None;
            app.set_view(GridView::Week, context);
        });
    }
}

#[gpui::test]
fn the_pointer_leaving_the_grid_clears_the_hover_slot(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    draw_1050(&app, context);
    assert!(hover_at(&app, context, 100.0).is_some());
    context.simulate_mouse_move(point(px(20.0), px(300.0)), None, Modifiers::default());
    app.read_with(context, |app, _| assert!(app.hover_slot.is_none()));
}

fn with_extras(app: &Entity<Shell>, context: &mut VisualTestContext, extras: SnapshotExtras) {
    app.update(context, |app, context| {
        let mut next = snapshot(&[], true, Vec::new());
        next.extras = Box::new(extras);
        app.snapshot = Arc::new(next);
        context.notify();
    });
}

#[gpui::test]
fn five_extra_zones_at_960_do_not_count_clipped_columns_and_truncate_long_labels(
    context: &mut TestAppContext,
) {
    use brief_model::ExtraZone;
    let (_, app, _, context) = world(context, true);
    to_minimum(context);
    let zones = [
        "Asia/Tokyo",
        "Europe/Paris",
        "America/New_York",
        "Australia/Sydney",
        "Pacific/Chatham",
    ];
    with_extras(
        &app,
        context,
        SnapshotExtras {
            extra_zones: zones
                .iter()
                .map(|zone| ExtraZone {
                    zone_id: (*zone).into(),
                    label: format!("{zone} with a very long name"),
                })
                .collect(),
            ..Default::default()
        },
    );
    app.update(context, |app, _| app.date = date(2026, 12, 7));
    draw_minimum(&app, context);

    app.read_with(context, |app, _| {
        let shown = app.columns_in_view();
        assert!((1..7).contains(&shown), "{shown} columns fit");
        assert!(app.date_visible(app.date + Duration::days(shown - 1)));
        assert!(
            !app.date_visible(app.date + Duration::days(shown)),
            "a clipped column is not highlighted"
        );
    });
    for index in 0..5 {
        let chip = context
            .debug_bounds(Box::leak(format!("zone-chip-{index}").into_boxed_str()))
            .expect("a zone chip");
        assert!(
            f32::from(chip.size.width) <= super::zones::ZONE_COLUMN,
            "{index}: {chip:?}"
        );
    }
}

#[gpui::test]
fn today_with_fewer_than_seven_days_shows_the_chunk_that_holds_today(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, _| {
        app.preferences.sunday_first = false;
        app.week_days = 3;
        app.go_today();
        let today = Utc::now().with_timezone(&app.timezone).date_naive();
        let offset = (today - app.date).num_days();
        assert!((0..3).contains(&offset), "today is one of the 3 days shown");
        let week = week_start(today, false);
        assert_eq!((app.date - week).num_days() % 3, 0, "whole chunks of 3");
    });
}

#[gpui::test]
fn the_days_button_never_covers_the_last_day_header_at_960(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    to_minimum(context);
    draw_minimum(&app, context);

    let button = context
        .debug_bounds("day-count-button")
        .expect("the button");
    for day in 0..7 {
        let header = context
            .debug_bounds(Box::leak(format!("day-header-{day}").into_boxed_str()))
            .expect("a day header");
        assert!(
            !header.intersects(&button),
            "day {day}: {header:?} against {button:?}"
        );
    }
}

#[gpui::test]
fn the_selection_bar_and_the_notices_stack_without_overlapping_at_960(
    context: &mut TestAppContext,
) {
    let (_, app, event, context) = world(context, true);
    to_minimum(context);
    app.update(context, |app, context| {
        app.date += Duration::days(60);
        app.store_error = Some("The calendar cache could not be read right now.".into());
        app.multi_selected = vec![event.event_id.clone()];
        context.notify();
    });
    draw_minimum(&app, context);

    let parts: Vec<_> = ["selection-bar", "calendar-notices"]
        .into_iter()
        .map(|selector| (selector, context.debug_bounds(selector).expect(selector)))
        .collect();
    for (index, (first_name, first)) in parts.iter().enumerate() {
        for (second_name, second) in &parts[index + 1..] {
            assert!(
                !first.intersects(second),
                "{first_name} {first:?} overlaps {second_name} {second:?}"
            );
        }
    }
}

#[gpui::test]
fn a_wrapped_offline_banner_pushes_the_popover_below_itself_at_960(context: &mut TestAppContext) {
    use crate::service::snapshot::Connectivity;
    use brief_sync::Reachability;

    let (_, app, _, context) = world(context, true);
    to_minimum(context);
    with_extras(
        &app,
        context,
        SnapshotExtras {
            connectivity: Connectivity {
                reachability: Reachability::Offline,
                last_successful_sync: Some(Utc::now()),
            },
            ..Default::default()
        },
    );
    draw_minimum(&app, context);
    let banner = context.debug_bounds("offline-banner").expect("the banner");
    let button = context
        .debug_bounds("day-count-button")
        .expect("the button");
    context.simulate_click(button.center(), Modifiers::default());
    draw_minimum(&app, context);

    let value = context.debug_bounds("day-count-value").expect("the card");
    assert!(
        value.top() >= banner.bottom() + px(34.0),
        "the card sits under the banner and the header row: {value:?} {banner:?}"
    );
    let reserved = app.update_in(context, |app, window, _| {
        app.banner_rows_height(app.content_width(window))
    });
    assert!(
        reserved >= f32::from(banner.size.height),
        "{reserved} reserved for {banner:?}"
    );
}

#[gpui::test]
fn the_command_bar_moves_its_highlight_with_the_arrows_and_enter_runs_it(
    context: &mut TestAppContext,
) {
    let (_, app, _, context) = world(context, true);
    app.update_in(context, |app, window, context| {
        app.open_command_bar(window, context)
    });
    draw_1050(&app, context);

    context.simulate_keystrokes("down down");
    app.read_with(context, |app, _| assert_eq!(app.command_index, 2));
    context.simulate_keystrokes("up");
    app.read_with(context, |app, _| assert_eq!(app.command_index, 1));
    context.simulate_keystrokes("down down down");
    context.simulate_keystrokes("enter");
    app.read_with(context, |app, _| {
        assert!(app.command_bar.is_none());
        assert_eq!(app.view, GridView::Day, "the fifth command, Day view, ran");
    });
}

#[gpui::test]
fn a_reconnect_banner_offers_a_button_for_the_account_that_needs_it(context: &mut TestAppContext) {
    let (_, app, _, context) = world(context, true);
    app.update(context, |app, context| {
        let mut next = snapshot(&[], true, Vec::new());
        next.accounts[0].permissions = None;
        app.snapshot = Arc::new(next);
        context.notify();
    });
    draw_1050(&app, context);
    let button = context
        .debug_bounds("reconnect-google")
        .expect("the banner's button");
    // The handle is disconnected, so the click starts nothing; it must not open Settings.
    context.simulate_click(button.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(!app.settings_open));
}

#[gpui::test]
fn a_service_error_such_as_unsaved_preferences_shows_in_the_notices(context: &mut TestAppContext) {
    let (feed, app, _, context) = world(context, true);
    send(
        &feed,
        context,
        Update::Error("Your calendar settings could not be saved.".into()),
    );
    app.read_with(context, |app, _| {
        assert!(
            app.notices()
                .iter()
                .any(|notice| notice.contains("could not be saved"))
        );
    });
    draw_1050(&app, context);
    assert!(context.debug_bounds("calendar-notices").is_some());
}

#[gpui::test]
fn the_title_sits_in_the_top_bar_and_the_header_buttons_share_one_height(
    context: &mut TestAppContext,
) {
    let (_, app, _event, context) = world(context, true);
    to_minimum(context);
    draw_minimum(&app, context);
    let sidebar = app.read_with(context, |app, _| app.sidebar_width());
    let title = context.debug_bounds("header-title").expect("the title");
    // In the 50 px bar, starting at the content column, before the buttons.
    assert!(f32::from(title.bottom()) <= HEADER_HEIGHT, "{title:?}");
    assert!(f32::from(title.left()) >= sidebar);
    let view = context
        .debug_bounds("view-button")
        .expect("the view button");
    let today = context.debug_bounds("today").expect("Today");
    let group = context.debug_bounds("nav-group").expect("the arrows");
    assert!(
        title.right() <= view.left(),
        "the title truncates before the buttons"
    );
    for height in [view.size.height, today.size.height, group.size.height] {
        assert_eq!(f32::from(height), crate::theme::CONTROL_HEIGHT);
    }
    assert_eq!(view.top(), today.top());
    assert_eq!(today.top(), group.top());
    // The grid starts right under the day header: no separate title row any more.
    let grid = app.read_with(context, |app, _| app.scroll.bounds());
    assert!(f32::from(grid.top()) < HEADER_HEIGHT + 60.0, "{grid:?}");
    assert!(context.debug_bounds("account-avatar").is_none());
}
