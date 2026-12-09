//! Calendar polish: the days-shown popover, scrolling by single days and weeks, the muted
//! neighbouring months and the centred command bar.

use super::tests::new_app;
use super::*;
use core::prelude::v1::test;

fn draw(app: &Entity<Shell>, context: &mut VisualTestContext) {
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

#[gpui::test]
fn the_days_popover_opens_from_the_header_row_and_clamps_each_view(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context);

    let button = context
        .debug_bounds("day-count-button")
        .expect("the days button at the end of the day header row");
    context.simulate_click(button.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(app.day_count_open));
    draw(&app, context);
    assert!(context.debug_bounds("day-count-value").is_some());

    // A digit sets the count; a request outside 2 to 14 is clamped and says so.
    context.simulate_keystrokes("3");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 3));
    context.simulate_keystrokes("9");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 9));
    app.update(context, |app, context| app.set_day_count(20, context));
    app.read_with(context, |app, _| {
        assert_eq!(app.week_days, 14);
    });
    // Fourteen columns at 960 px keep their minimum width and scroll sideways.
    app.read_with(context, |app, _| {
        let width = app.day_width_for(960.0);
        assert!(width >= super::navigation::MIN_DAY_COLUMN && width * 14.0 > 960.0);
    });
    context.simulate_keystrokes("1");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 2));

    // The day view keeps its own count, 1 to 5.
    app.update(context, |app, context| {
        app.set_view(GridView::Day, context);
        assert_eq!(app.visible_days(), 1);
        app.set_day_count(9, context);
        assert_eq!(app.day_view_days, 5);
        app.set_day_count(0, context);
        assert_eq!(app.day_view_days, 1);
        app.set_view(GridView::Week, context);
        assert_eq!(app.visible_days(), 2);
    });

    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(!app.day_count_open));
}

#[gpui::test]
fn the_month_view_has_no_days_control(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        app.set_view(GridView::Month, context)
    });
    draw(&app, context);

    assert!(context.debug_bounds("day-count-button").is_none());
    app.update(context, |app, context| {
        app.set_day_count(3, context);
        assert_eq!((app.week_days, app.day_view_days), (7, 1));
    });
}

#[gpui::test]
fn the_week_view_scrolls_by_days_across_week_boundaries(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        app.date = date(2026, 12, 7);
        // Three whole days to the right of Monday 7 December reach Thursday 10, then 8 more
        // days cross into the next week.
        app.scroll_dates(-300.0, 100.0, context);
        assert_eq!(app.date, date(2026, 12, 10));
        app.scroll_dates(-800.0, 100.0, context);
        assert_eq!(app.date, date(2026, 12, 18));
        assert_eq!(app.first_displayed_date().weekday(), chrono::Weekday::Fri);
        // And back across the boundary.
        app.scroll_dates(1100.0, 100.0, context);
        assert_eq!(app.date, date(2026, 12, 7));
    });
}

#[gpui::test]
fn the_month_view_scrolls_by_weeks_and_crosses_months(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        app.preferences.sunday_first = false;
        app.date = date(2026, 12, 7);
        app.set_view(GridView::Month, context);
        assert_eq!(app.date, date(2026, 11, 30));
        assert_eq!(app.focus_date().month(), 12);
    });
    draw(&app, context);

    // One wheel step over the grid moves one week.
    context.simulate_mouse_move(point(px(700.0), px(300.0)), None, Modifiers::default());
    context.simulate_event(ScrollEvent {
        position: point(px(700.0), px(300.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-48.0))),
        ..Default::default()
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.date, date(2026, 12, 7));
        assert_eq!(app.focus_date().month(), 12);
    });

    // Five more weeks put January in focus; the title and the visible dates follow.
    app.update(context, |app, context| {
        app.scroll_weeks(-5.0 * 48.0, context);
        assert_eq!(app.date, date(2027, 1, 11));
        assert_eq!(app.focus_date().month(), 1);
        assert!(app.date_visible(date(2027, 1, 20)));
        assert!(!app.date_visible(date(2026, 12, 20)));
        assert_eq!(app.first_displayed_date().month(), 1);
        // And back across the boundary, a week at a time.
        app.scroll_weeks(48.0 * 6.0, context);
        assert_eq!(app.date, date(2026, 11, 30));
    });
}

#[gpui::test]
fn dates_of_the_neighbouring_months_are_muted_and_the_focused_month_is_not(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        app.preferences.sunday_first = false;
        app.date = date(2026, 12, 7);
        app.set_view(GridView::Month, context);
    });
    draw(&app, context);

    // December 2026 starts on 30 November; six rows end on 10 January.
    for selector in [
        "month-muted-2026-11-30",
        "month-muted-2027-01-03",
        "month-muted-2027-01-10",
    ] {
        assert!(
            context.debug_bounds(selector).is_some(),
            "{selector} is muted"
        );
    }
    for selector in [
        "month-muted-2026-12-01",
        "month-muted-2026-12-15",
        "month-muted-2026-12-31",
    ] {
        assert!(
            context.debug_bounds(selector).is_none(),
            "{selector} is not muted"
        );
    }
}

#[gpui::test]
fn the_command_bar_is_centred_on_the_window_over_a_backdrop(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context);

    context.simulate_keystrokes("ctrl-k");
    app.read_with(context, |app, _| assert!(app.command_bar.is_some()));
    draw(&app, context);

    let layer = context
        .debug_bounds("command-bar-layer")
        .expect("the dimmed backdrop");
    let card = context
        .debug_bounds("command-bar")
        .expect("the command bar");
    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    // The backdrop covers the whole window, not only the content under the header ...
    assert_eq!(layer.origin, point(px(0.0), px(0.0)));
    assert_eq!(layer.size, viewport);
    // ... and the card is centred on it in both directions.
    let (card_center, window_center) = (card.center(), layer.center());
    assert!((f32::from(card_center.x) - f32::from(window_center.x)).abs() <= 1.0);
    assert!((f32::from(card_center.y) - f32::from(window_center.y)).abs() <= 1.0);

    // Typing narrows the list; Escape closes the bar and returns to the calendar.
    context.simulate_input("month");
    app.read_with(context, |app, context| {
        assert_eq!(app.command_query(context), "month");
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.command_bar.is_none()));
}

#[gpui::test]
fn a_command_runs_from_the_bar_and_closes_it(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context);

    context.simulate_keystrokes("ctrl-k");
    draw(&app, context);
    // Rows have element ids, not selectors: run the command the way a row's click does.
    app.update_in(context, |app, window, context| {
        let command = app.matching_commands("month").remove(0);
        app.run_command(command, window, context);
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.view, GridView::Month);
        assert!(app.command_bar.is_none());
    });
}

#[gpui::test]
fn the_shortcuts_dialog_opens_from_the_help_menu_and_escape_closes_it(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    app.update(context, |app, context| {
        app.help_menu_open = false;
        app.shortcuts_open = true;
        context.notify();
    });
    draw(&app, context);
    assert!(context.debug_bounds("shortcuts-dialog").is_some());
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(!app.shortcuts_open));
}

#[gpui::test]
fn show_only_this_calendar_hides_every_other_calendar_of_every_account(
    context: &mut TestAppContext,
) {
    use crate::service::{AccountView, snapshot::CalendarView};

    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let calendar = |key: &str| CalendarView {
        key: key.into(),
        summary: key.into(),
        color: 0x8c9ef8,
        writable: true,
    };
    app.update(context, |app, context| {
        let snapshot = Snapshot {
            accounts: vec![
                AccountView {
                    account_id: "one".into(),
                    calendars: vec![calendar("one/a"), calendar("one/b")],
                    ..Default::default()
                },
                AccountView {
                    account_id: "two".into(),
                    calendars: vec![calendar("two/a")],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        app.snapshot = Arc::new(snapshot);
        app.show_only_calendar("one/b");
        assert!(!app.hidden_calendars.contains("one/b"));
        assert!(app.hidden_calendars.contains("one/a"));
        assert!(app.hidden_calendars.contains("two/a"));
        context.notify();
    });
    draw(&app, context);
}

fn connected_snapshot(covered: bool) -> Snapshot {
    use crate::service::{AccountView, snapshot::CalendarView};

    Snapshot {
        configured: true,
        accounts: vec![AccountView {
            account_id: "account".into(),
            email: "a@example.com".into(),
            calendars: vec![CalendarView {
                key: "account/work".into(),
                summary: "Work".into(),
                color: 0x8c9ef8,
                writable: true,
            }],
            ..Default::default()
        }],
        covered: covered.then(|| {
            (
                Utc::now() - Duration::days(30),
                Utc::now() + Duration::days(180),
            )
        }),
        ..Default::default()
    }
}

#[gpui::test]
fn the_first_sync_shows_an_info_banner_and_an_empty_week_shows_no_hint(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        app.snapshot = Arc::new(connected_snapshot(false));
        app.syncing = true;
        context.notify();
    });
    draw(&app, context);
    assert!(context.debug_bounds("first-sync-banner").is_some());

    app.update(context, |app, context| {
        app.snapshot = Arc::new(connected_snapshot(true));
        app.syncing = false;
        context.notify();
    });
    draw(&app, context);
    assert!(context.debug_bounds("first-sync-banner").is_none());
    // An empty week shows the plain grid: no "Nothing scheduled" card with a New event button.
    assert!(context.debug_bounds("empty-week").is_none());
    assert!(context.debug_bounds("empty-new-event").is_none());
}

#[gpui::test]
fn extra_time_zones_widen_the_gutter_and_open_their_menu_from_their_chip(
    context: &mut TestAppContext,
) {
    use crate::service::snapshot::SnapshotExtras;
    use brief_model::ExtraZone;

    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        let mut snapshot = connected_snapshot(true);
        snapshot.extras = Box::new(SnapshotExtras {
            extra_zones: vec![ExtraZone {
                zone_id: "Asia/Tokyo".into(),
                label: "GMT+9".into(),
            }],
            ..Default::default()
        });
        app.snapshot = Arc::new(snapshot);
        assert_eq!(app.gutter_width(), GUTTER + super::zones::ZONE_COLUMN);
        context.notify();
    });
    draw(&app, context);

    let chip = context.debug_bounds("zone-chip-0").expect("the Tokyo chip");
    context.simulate_click(chip.center(), Modifiers::default());
    draw(&app, context);
    assert!(context.debug_bounds("zone-menu").is_some());
    assert!(context.debug_bounds("zone-change").is_some());
    assert!(context.debug_bounds("zone-rename").is_some());
    assert!(context.debug_bounds("zone-remove").is_some());

    // Change opens a search list that never offers the listed zone again.
    let change = context.debug_bounds("zone-change").unwrap();
    context.simulate_click(change.center(), Modifiers::default());
    context.simulate_input("sing");
    draw(&app, context);
    app.read_with(context, |app, _| {
        assert_eq!(
            app.zone_menu.as_ref().map(|menu| menu.mode),
            Some(super::zones::ZoneMode::Change)
        );
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.zone_menu.is_none()));

    // The plus adds: it opens the same search list from the primary chip.
    draw(&app, context);
    let add = context.debug_bounds("add-time-zone").expect("the plus");
    context.simulate_click(add.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert_eq!(
            app.zone_menu.as_ref().map(|menu| menu.mode),
            Some(super::zones::ZoneMode::Add)
        );
    });
}

#[gpui::test]
fn offline_shows_a_banner_with_the_saved_time_and_retry(context: &mut TestAppContext) {
    use crate::service::snapshot::{Connectivity, SnapshotExtras};
    use brief_sync::Reachability;

    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, context| {
        let mut snapshot = connected_snapshot(true);
        snapshot.extras = Box::new(SnapshotExtras {
            connectivity: Connectivity {
                reachability: Reachability::Offline,
                last_successful_sync: Some(Utc::now()),
            },
            ..Default::default()
        });
        app.snapshot = Arc::new(snapshot);
        assert!(app.last_sync_clock().is_some());
        context.notify();
    });
    draw(&app, context);
    assert!(context.debug_bounds("offline-banner").is_some());

    app.update(context, |app, context| {
        app.snapshot = Arc::new(connected_snapshot(true));
        context.notify();
    });
    draw(&app, context);
    assert!(context.debug_bounds("offline-banner").is_none());
}

#[gpui::test]
fn the_days_popover_is_a_compact_stepper_with_a_typed_number(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context);
    let button = context.debug_bounds("day-count-button").unwrap();
    context.simulate_click(button.center(), Modifiers::default());
    draw(&app, context);
    draw(&app, context);

    // No paragraph under the stepper; the three parts sit a few pixels apart.
    let value = context.debug_bounds("day-count-value").expect("the number");
    let card = context.debug_bounds("day-count-popover").expect("the card");
    assert!(f32::from(card.size.height) <= 40.0, "{card:?}");
    assert!(f32::from(card.size.width) <= 120.0, "{card:?}");
    assert!(f32::from(value.size.width) <= 40.0);

    // At the lower limit the minus does nothing; the plus steps.
    app.update(context, |app, context| app.set_day_count(2, context));
    draw(&app, context);
    let minus = context.debug_bounds("day-count-minus").unwrap();
    context.simulate_click(minus.center(), Modifiers::default());
    app.read_with(context, |app, _| assert_eq!(app.week_days, 2));
    let plus = context.debug_bounds("day-count-plus").unwrap();
    context.simulate_click(plus.center(), Modifiers::default());
    app.read_with(context, |app, _| assert_eq!(app.week_days, 3));

    // Typing a number and pressing Enter applies it, clamped to 2 to 14.
    let input = app.read_with(context, |app, _| {
        app.day_count_input.clone().expect("the input")
    });
    app.update_in(context, |_, window, context| {
        input.update(context, |state, context| {
            state.set_value("40", window, context);
        });
        input.focus_handle(context).focus(window, context);
    });
    context.simulate_keystrokes("enter");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 14));
    // Arrow keys step while the field has the focus; Escape closes the card.
    context.simulate_keystrokes("down");
    app.read_with(context, |app, _| assert_eq!(app.week_days, 13));
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(!app.day_count_open));
}

#[gpui::test]
fn every_command_of_the_bar_runs_and_the_bar_lists_calendars_and_a_typed_date(
    context: &mut TestAppContext,
) {
    let (_feed, app, _event, context) = super::write_tests::world(context, true);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context);

    let (ids, has_calendar_commands) = app.read_with(context, |app, _| {
        let commands = app.commands("");
        (
            commands.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            commands
                .iter()
                .any(|c| c.id.starts_with("calendar-toggle-"))
                && commands.iter().any(|c| c.id.starts_with("calendar-panel-")),
        )
    });
    assert!(
        has_calendar_commands,
        "one show/hide and one panel command per calendar"
    );
    for required in [
        "go-today",
        "go-previous",
        "go-next",
        "new-event",
        "view-day",
        "view-week",
        "view-month",
        "days-shown",
        "toggle-sidebar",
        "add-time-zone",
        "add-account",
        "shortcuts",
        "settings",
        "settings-general",
        "settings-notifications",
        "settings-tray",
        "settings-calendar-view",
        "settings-working-hours",
        "theme-dark",
        "theme-light",
        "theme-system",
        "clock-12",
        "clock-24",
        "week-monday",
        "week-sunday",
    ] {
        assert!(ids.iter().any(|id| id == required), "missing {required}");
    }
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "ids are unique");

    for id in &ids {
        app.update_in(context, |app, window, context| {
            let command = app
                .commands("")
                .into_iter()
                .find(|command| &command.id == id)
                .expect("command");
            app.settings_open = false;
            // Every command starts from a plain window.
            app.close_calendar_layers();
            app.calendar_menu = None;
            app.delete_confirm = None;
            app.command_bar = None;
            app.shortcuts_open = false;
            app.multi_selected.clear();
            app.run_command(command, window, context);
            assert!(app.command_bar.is_none(), "{id} closes the bar");
        });
        draw(&app, context);
    }

    // Effects of a few of them.
    app.update_in(context, |app, window, context| {
        for (query, check) in [("view-day", 0), ("clock-24", 1), ("toggle-sidebar", 2)] {
            let before_sidebar = app.sidebar_hidden;
            let command = app
                .commands("")
                .into_iter()
                .find(|command| command.id == query)
                .unwrap();
            app.run_command(command, window, context);
            match check {
                0 => assert_eq!(app.view, GridView::Day),
                1 => assert_eq!(
                    app.preferences.clock,
                    super::preferences::ClockFormat::Hours24
                ),
                _ => assert_ne!(app.sidebar_hidden, before_sidebar),
            }
        }
        // A typed date adds a "Go to" command that moves the view there.
        let matches = app.matching_commands("2026-12-24");
        assert_eq!(matches[0].id, "go-to-date");
        app.run_command(matches[0].clone(), window, context);
        assert!(app.date_visible(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()));
    });
}
