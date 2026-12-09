use super::tests::new_app;
use super::working_hours::Edge;
use super::*;
use core::prelude::v1::test;

fn temporary_preferences() -> (std::path::PathBuf, Preferences) {
    let path = std::env::temp_dir()
        .join(format!("calendar-working-hours-{}", uuid::Uuid::new_v4()))
        .join("preferences.json");
    let preferences = Preferences::load(Some(path.clone()));
    (path, preferences)
}

fn set_text(
    input: &Entity<gpui_kit::component::input::InputState>,
    text: &str,
    window: &mut Window,
    context: &mut Context<Shell>,
) {
    input.update(context, |state, context| {
        state.set_value(text.to_owned(), window, context)
    });
}

#[gpui::test]
fn editing_a_day_persists_and_marks_the_expected_range(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let (path, preferences) = temporary_preferences();
    app.update_in(context, |app, window, context| {
        app.preferences = preferences;
        app.settings_open = true;
        app.select_settings_section("working-hours", window, context);
        let wednesday = &app.working_form.as_ref().unwrap().days[2];
        let (start, end) = (wednesday.start.clone(), wednesday.end.clone());
        set_text(&start, "10:00", window, context);
        set_text(&end, "16:30", window, context);
        app.save_working_hours(context);

        let day = app.preferences.working_hours.days[2];
        assert_eq!((day.start_minute, day.end_minute), (600, 990));
        let wednesday = NaiveDate::from_ymd_opt(2026, 10, 14).unwrap();
        assert_eq!(app.working_range(wednesday), Some((600, 990)));
        assert!(matches!(
            app.working_form.as_ref().unwrap().status,
            Some(Ok(()))
        ));
    });
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(1050.0), px(680.0)),
        |_, _| app.clone().into_any_element(),
    );
    assert_eq!(
        Preferences::load(Some(path.clone())).working_hours,
        app.read_with(context, |app, _| app.preferences.working_hours)
    );
    app.update(context, |app, context| {
        app.close_settings(context);
        assert!(app.working_form.is_none() && app.settings_section == "general");
    });
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[gpui::test]
fn invalid_hours_are_rejected_and_nothing_changes(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let (path, preferences) = temporary_preferences();
    app.update_in(context, |app, window, context| {
        app.preferences = preferences;
        let before = app.preferences.working_hours;
        app.select_settings_section("working-hours", window, context);
        let monday = &app.working_form.as_ref().unwrap().days[0];
        let (start, end) = (monday.start.clone(), monday.end.clone());
        for (start_text, end_text) in [("09:00", "09:00"), ("17:00", "09:00"), ("9am", "17:00")] {
            set_text(&start, start_text, window, context);
            set_text(&end, end_text, window, context);
            app.save_working_hours(context);
            let status = app.working_form.as_ref().unwrap().status.clone();
            assert!(matches!(status, Some(Err(_))), "{start_text}-{end_text}");
            assert_eq!(app.preferences.working_hours, before);
        }
    });
    assert!(!path.exists());
}

#[gpui::test]
fn non_working_days_have_no_marker_in_either_week_start(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let handle = context.add_window(new_app);
    handle
        .update(context, |app, _, _| {
            let thursday = NaiveDate::from_ymd_opt(2026, 10, 15).unwrap();
            for (sunday_first, whole_day_columns) in [(false, [5, 6]), (true, [0, 6])] {
                let first_date = week_start(thursday, sunday_first);
                for column in 0..7 {
                    let range = app.working_range(first_date + Duration::days(column));
                    assert_eq!(
                        range.is_none(),
                        whole_day_columns.contains(&column),
                        "sunday_first {sunday_first}, column {column}"
                    );
                }
            }
            app.preferences.working_hours.enabled = false;
            assert_eq!(app.working_range(thursday), None);
        })
        .unwrap();
}

#[gpui::test]
fn leaving_a_time_field_saves_the_day_and_a_bad_time_goes_back(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let (path, preferences) = temporary_preferences();
    app.update_in(context, |app, window, context| {
        app.preferences = preferences;
        app.select_settings_section("working-hours", window, context);
        let day = &app.working_form.as_ref().unwrap().days[1];
        let (start, end) = (day.start.clone(), day.end.clone());
        set_text(&start, "08:15", window, context);
        app.blur_working_day(1, Edge::Start, window, context);
        assert_eq!(app.preferences.working_hours.days[1].start_minute, 495);

        set_text(&end, "nonsense", window, context);
        app.blur_working_day(1, Edge::End, window, context);
        assert_eq!(
            end.read(context).value().to_string(),
            clock_text(app.preferences.working_hours.days[1].end_minute)
        );
        assert!(matches!(
            app.working_form.as_ref().unwrap().status,
            Some(Err(_))
        ));
    });
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

fn clock_text(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

#[gpui::test]
fn moving_from_start_to_end_of_a_day_is_not_leaving_it_and_only_the_edited_field_goes_back(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let (path, preferences) = temporary_preferences();
    app.update_in(context, |app, window, context| {
        app.preferences = preferences;
        app.select_settings_section("working-hours", window, context);
        let day = &app.working_form.as_ref().unwrap().days[2];
        let (start, end) = (day.start.clone(), day.end.clone());
        let stored = app.preferences.working_hours.days[2];

        // Start is now later than end, but focus only hopped to the end field: nothing happens.
        set_text(&start, "18:00", window, context);
        let end_handle = end.read(context).focus_handle(context);
        window.focus(&end_handle, context);
        app.blur_working_day(2, Edge::Start, window, context);
        assert_eq!(start.read(context).value().to_string(), "18:00");
        assert_eq!(app.preferences.working_hours.days[2], stored);

        // Leaving the pair with the pair invalid sends back the field that was edited last.
        set_text(&end, "19:00", window, context);
        app.focus.focus(window, context);
        app.blur_working_day(2, Edge::End, window, context);
        assert_eq!(app.preferences.working_hours.days[2].start_minute, 18 * 60);
        assert_eq!(app.preferences.working_hours.days[2].end_minute, 19 * 60);

        set_text(&end, "17:00", window, context);
        app.blur_working_day(2, Edge::End, window, context);
        assert_eq!(end.read(context).value().to_string(), clock_text(19 * 60));
        assert_eq!(start.read(context).value().to_string(), "18:00");
    });
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

#[gpui::test]
fn pending_edits_are_saved_when_the_page_goes_away_and_a_switch_survives_a_bad_field_elsewhere(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let (path, preferences) = temporary_preferences();
    app.update_in(context, |app, window, context| {
        app.preferences = preferences;
        app.settings_open = true;
        app.select_settings_section("working-hours", window, context);
        let (start, bad) = {
            let form = app.working_form.as_ref().unwrap();
            (form.days[0].start.clone(), form.days[3].end.clone())
        };

        // A bad field on Thursday does not stop Saturday's switch from saving.
        set_text(&bad, "nonsense", window, context);
        app.working_form.as_mut().unwrap().days[5].enabled = true;
        app.save_working_hours(context);
        assert!(app.preferences.working_hours.days[5].enabled);
        assert!(matches!(
            app.working_form.as_ref().unwrap().status,
            Some(Err(_))
        ));
        assert!(app.preferences.working_hours.days[3].enabled);

        // Closing the dialog or changing the page keeps a valid edit that never lost focus.
        set_text(&bad, "17:00", window, context);
        set_text(&start, "07:30", window, context);
        app.select_settings_section("general", window, context);
        assert_eq!(app.preferences.working_hours.days[0].start_minute, 450);

        app.select_settings_section("working-hours", window, context);
        let start = app.working_form.as_ref().unwrap().days[0].start.clone();
        set_text(&start, "06:45", window, context);
        app.close_settings(context);
        assert_eq!(app.preferences.working_hours.days[0].start_minute, 405);
    });
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}
