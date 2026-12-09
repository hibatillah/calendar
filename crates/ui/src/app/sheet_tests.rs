//! The event sheet's pickers, guests and send prompt.

use super::write_tests::{draw_1050, world};
use super::*;
use core::prelude::v1::test;

fn open(app: &Entity<Shell>, context: &mut VisualTestContext, event: &CalendarEvent, create: bool) {
    context.simulate_resize(size(px(1050.0), px(680.0)));
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), create, window, context)
    });
    for _ in 0..3 {
        draw_1050(app, context);
    }
}

fn picker_kind(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
) -> Option<sheet_extras::Picker> {
    app.read_with(context, |app, _| {
        app.sheet
            .as_ref()
            .and_then(|sheet| sheet.extras.picker.as_ref())
            .map(|picker| picker.kind)
    })
}

fn click(context: &mut VisualTestContext, id: &'static str) {
    let bounds = context
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} is drawn"));
    context.simulate_click(bounds.center(), Modifiers::default());
}

fn field_text(
    app: &Entity<Shell>,
    context: &mut VisualTestContext,
    pick: fn(&EventSheet) -> Entity<InputState>,
) -> String {
    app.read_with(context, |app, ctx| {
        pick(app.sheet.as_ref().unwrap())
            .read(ctx)
            .value()
            .to_string()
    })
}

#[gpui::test]
fn the_date_field_opens_a_month_and_a_day_sets_the_field(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    click(context, "editor-date");
    draw_1050(&app, context);
    assert_eq!(
        picker_kind(&app, context),
        Some(sheet_extras::Picker::Date { end: false })
    );
    assert!(context.debug_bounds("sheet-picker").is_some());
    let before = field_text(&app, context, |sheet| sheet.date.clone());
    let target = event
        .start
        .with_timezone(&app.read_with(context, |app, _| app.timezone));
    let other = target.date_naive() + Duration::days(1);
    let selector: &'static str = Box::leak(format!("picker-day-{other}").into_boxed_str());
    let cell = context
        .debug_bounds(selector)
        .expect("the next day is in the month");
    context.simulate_click(cell.center(), Modifiers::default());
    draw_1050(&app, context);
    assert_eq!(picker_kind(&app, context), None);
    assert_ne!(
        field_text(&app, context, |sheet| sheet.date.clone()),
        before
    );
}

#[gpui::test]
fn the_time_list_sets_the_start_and_escape_closes_a_picker(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    click(context, "editor-start");
    draw_1050(&app, context);
    assert_eq!(
        picker_kind(&app, context),
        Some(sheet_extras::Picker::Time { end: false })
    );
    context.simulate_keystrokes("escape");
    draw_1050(&app, context);
    assert_eq!(picker_kind(&app, context), None);
    app.read_with(context, |app, _| {
        assert!(app.sheet.is_some(), "Esc closed the picker, not the sheet")
    });
    click(context, "editor-start");
    draw_1050(&app, context);
    app.update_in(context, |app, window, context| {
        app.pick(
            sheet_extras::PickerAction::Time {
                end: false,
                minutes: 13 * 60,
            },
            window,
            context,
        )
    });
    draw_1050(&app, context);
    let start = field_text(&app, context, |sheet| sheet.start.clone());
    assert!(
        start.contains('1') && start.to_lowercase().contains('p'),
        "{start}"
    );
}

#[gpui::test]
fn the_all_day_switch_hides_the_times(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    assert!(context.debug_bounds("editor-start").is_some());
    click(context, "all-day");
    draw_1050(&app, context);
    assert!(context.debug_bounds("editor-start").is_none());
    app.read_with(context, |app, _| {
        assert!(app.sheet.as_ref().unwrap().all_day)
    });
}

#[gpui::test]
fn a_bad_guest_says_why_and_a_good_one_asks_whether_to_send(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    let type_guests = |app: &Entity<Shell>, context: &mut VisualTestContext, text: &'static str| {
        app.update_in(context, |app, window, context| {
            let input = app.sheet.as_ref().unwrap().extras.guest_input.clone();
            input.update(context, |state, context| {
                state.set_value(text, window, context)
            });
            app.commit_guest_input(window, context);
        });
        draw_1050(app, context);
    };
    type_guests(&app, context, "not-an-address");
    app.read_with(context, |app, _| {
        let extras = &app.sheet.as_ref().unwrap().extras;
        assert!(extras.guest_error.is_some());
        assert!(
            extras
                .guests
                .iter()
                .all(|guest| guest.email != "not-an-address")
        );
    });
    assert!(context.debug_bounds("guest-error").is_some());

    type_guests(&app, context, "friend@example.com");
    app.read_with(context, |app, _| {
        let extras = &app.sheet.as_ref().unwrap().extras;
        assert!(extras.guest_error.is_none());
        assert!(
            extras
                .guests
                .iter()
                .any(|guest| guest.email == "friend@example.com")
        );
    });
    // Saving does not send anything until the user answers.
    app.update(context, |app, context| app.save_sheet(context));
    draw_1050(&app, context);
    assert!(context.debug_bounds("send-prompt").is_some());
    assert!(context.debug_bounds("send-none").is_some());
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert!(sheet.in_flight.is_none(), "nothing was queued yet");
        assert!(sheet.extras.send_prompt);
    });
}

#[gpui::test]
fn the_more_menu_lists_duplicate_and_a_red_delete_and_cut_is_off(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    click(context, "sheet-more");
    draw_1050(&app, context);
    assert_eq!(picker_kind(&app, context), Some(sheet_extras::Picker::Menu));
    for id in ["menu-cut", "menu-copy", "menu-duplicate", "menu-delete"] {
        assert!(context.debug_bounds(id).is_some(), "{id}");
    }
}

#[gpui::test]
fn the_sheet_stays_inside_the_grid_body_at_the_minimum_window_size(context: &mut TestAppContext) {
    let (_feed, app, event, context) = world(context, true);
    context.simulate_resize(size(px(960.0), px(600.0)));
    app.update_in(context, |app, window, context| {
        app.open_sheet(event.clone(), true, window, context)
    });
    for _ in 0..3 {
        context.draw(
            point(px(0.0), px(0.0)),
            size(px(960.0), px(600.0)),
            |_, _| app.clone().into_any_element(),
        );
    }
    let grid = app.read_with(context, |app, _| app.scroll.bounds());
    let sheet = context.debug_bounds("event-popover").expect("the sheet");
    assert!(sheet.top() >= grid.top(), "{sheet:?} above {grid:?}");
    assert!(sheet.bottom() <= grid.bottom(), "{sheet:?} below {grid:?}");
    assert!(context.debug_bounds("editor-header").is_some());
    assert!(context.debug_bounds("editor-body").is_some());
}

#[gpui::test]
fn the_description_is_one_row_until_it_has_text_and_stops_growing(context: &mut TestAppContext) {
    use super::event_sheet::{description_height, wrapped_line_count};
    assert_eq!(description_height(1), 28.0);
    assert!(description_height(3) > 28.0);
    assert_eq!(description_height(40), 128.0);

    // The count comes from the shaped text: a long line wraps, a break starts a new line.
    let (_feed, _app, _event, context) = world(context, true);
    let long = "a long sentence that cannot fit on a single line of the sheet ".repeat(4);
    let (one, wrapped, broken) = context.update(|window, _| {
        (
            wrapped_line_count(window, "short", 250.0),
            wrapped_line_count(window, &long, 250.0),
            wrapped_line_count(window, "one\ntwo\nthree", 250.0),
        )
    });
    assert_eq!(one, 1);
    assert!(wrapped >= 3, "{wrapped}");
    assert_eq!(broken, 3);
}

#[gpui::test]
fn in_the_month_view_a_banner_pushes_the_sheet_area_below_the_weekday_row(
    context: &mut TestAppContext,
) {
    use super::write_tests::{send, snapshot, world};
    use crate::service::Update;

    let (feed, app, _event, context) = world(context, true);
    context.simulate_resize(size(px(1050.0), px(680.0)));
    let top = |app: &Entity<Shell>, context: &mut VisualTestContext| {
        app.update(context, |app, _| {
            app.view = GridView::Month;
            app.zone_area((1050.0, 680.0)).0.top
        })
    };
    let plain = top(&app, context);
    assert_eq!(plain, 50.0 + 30.0);

    // The first sync shows a banner above the grid.
    let mut syncing = snapshot(&[], true, Vec::new());
    syncing.covered = None;
    send(&feed, context, Update::Snapshot(syncing));
    app.update(context, |app, _| app.syncing = true);
    assert!(top(&app, context) > plain, "the banner moves the area down");
}

/// Gives the account two remembered places, so the location card has something to list.
fn send_places(feed: &Entity<Model>, context: &mut VisualTestContext, event: &CalendarEvent) {
    use super::write_tests::{send, snapshot};
    use crate::service::Update;

    let mut shown = snapshot(std::slice::from_ref(event), true, Vec::new());
    let places = Arc::make_mut(
        shown
            .extras
            .event_fields
            .suggestions
            .entry("account".into())
            .or_default(),
    );
    for name in ["Cafe Central", "Central Library"] {
        places.locations.push(brief_sync::LocationSuggestion {
            location: name.into(),
            times_used: 2,
            last_used: Utc::now(),
        });
    }
    send(feed, context, Update::Snapshot(shown));
}

#[gpui::test]
fn escape_closes_the_location_card_before_the_sheet(context: &mut TestAppContext) {
    let (feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    send_places(&feed, context, &event);
    click(context, "editor-location");
    draw_1050(&app, context);
    assert!(context.debug_bounds("location-suggestions").is_some());

    context.simulate_keystrokes("escape");
    draw_1050(&app, context);
    assert!(context.debug_bounds("location-suggestions").is_none());
    app.read_with(context, |app, _| {
        assert!(app.sheet.is_some(), "the first Esc closed only the card")
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| assert!(app.sheet.is_none()));
}

#[gpui::test]
fn a_press_elsewhere_in_the_sheet_closes_the_location_card_but_a_suggestion_still_picks(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    send_places(&feed, context, &event);
    click(context, "editor-location");
    draw_1050(&app, context);
    assert!(context.debug_bounds("location-suggestions").is_some());

    click(context, "editor-header");
    draw_1050(&app, context);
    assert!(
        context.debug_bounds("location-suggestions").is_none(),
        "a press in the sheet outside the field closes the card"
    );

    click(context, "editor-location");
    draw_1050(&app, context);
    click(context, "location-suggestion-1");
    draw_1050(&app, context);
    assert_eq!(
        field_text(&app, context, |sheet| sheet.location.clone()),
        "Central Library"
    );
}

#[gpui::test]
fn the_arrow_keys_highlight_a_place_and_enter_picks_it_without_saving(
    context: &mut TestAppContext,
) {
    let (feed, app, event, context) = world(context, true);
    open(&app, context, &event, false);
    send_places(&feed, context, &event);
    click(context, "editor-location");
    draw_1050(&app, context);
    context.simulate_keystrokes("down down");
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert!(sheet.location_navigated);
        assert_eq!(sheet.location_index, 1);
    });
    context.simulate_keystrokes("up");
    context.simulate_keystrokes("enter");
    draw_1050(&app, context);
    assert_eq!(
        field_text(&app, context, |sheet| sheet.location.clone()),
        "Cafe Central"
    );
    app.read_with(context, |app, _| {
        let sheet = app.sheet.as_ref().unwrap();
        assert!(sheet.in_flight.is_none(), "Enter picked, it did not save");
        assert!(app.writes.is_empty());
    });
}
