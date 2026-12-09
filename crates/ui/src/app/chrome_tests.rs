//! The shell chrome: shortcuts, settings entry, the agenda flyout's isolation and the header title.

use super::tests::new_app;
use super::*;
use core::prelude::v1::test;

fn draw(app: &Entity<Shell>, context: &mut VisualTestContext, width: f32, height: f32) {
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(height)),
        |_, _| app.clone().into_any_element(),
    );
}

#[gpui::test]
fn there_is_no_rail_and_mail_cannot_be_opened_from_the_window(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    // The demo never writes preferences.json.
    app.update(context, |app, _| app.demo = true);
    draw(&app, context, 1050.0, 680.0);

    for tile in [
        "rail-calendar",
        "rail-mail",
        "rail-settings",
        "rail-account",
    ] {
        assert!(context.debug_bounds(tile).is_none(), "{tile} is gone");
    }
    // The sidebar sits on the window edge, 240 px wide.
    let new_event = context.debug_bounds("new-event").expect("New event");
    assert!(f32::from(new_event.left()) > crate::theme::SIDEBAR_CALENDAR_WIDTH - 60.0);
    assert!(f32::from(new_event.right()) <= crate::theme::SIDEBAR_CALENDAR_WIDTH);

    // Ctrl+1 and Ctrl+2 no longer switch apps, and the module switch refuses Mail.
    context.simulate_keystrokes("ctrl-2");
    app.read_with(context, |app, _| assert_eq!(app.module, Module::Calendar));
    app.update(context, |app, context| {
        app.switch_module(Module::Mail, context)
    });
    app.read_with(context, |app, _| assert_eq!(app.module, Module::Calendar));

    context.simulate_keystrokes("ctrl-,");
    app.read_with(context, |app, _| assert!(app.settings_open));
    app.update_in(context, |app, window, context| {
        app.close_settings();
        app.focus.focus(window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    // The footer has only the help button; Settings (Ctrl+,) is the first item of its menu.
    let more = context.debug_bounds("calendar-help").expect("Help");
    assert!(context.debug_bounds("sidebar-settings").is_none());
    assert!(context.debug_bounds("account-avatar").is_none());
    context.simulate_click(more.center(), Modifiers::default());
    draw(&app, context, 1050.0, 680.0);
    let settings = context
        .debug_bounds("help-settings")
        .expect("Settings item");
    let commands = context
        .debug_bounds("help-command-bar")
        .expect("Command bar item");
    assert!(settings.top() < commands.top());
    assert!(context.debug_bounds("help-shortcuts").is_some());
    context.simulate_click(settings.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(app.settings_open && !app.help_menu_open)
    });
}

#[gpui::test]
fn the_tray_flyout_has_no_shortcuts(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(|window, context| {
        let model = context.new(|_| Model::default());
        let mut app = Shell::new(
            window,
            context,
            true,
            model,
            Handle::disconnected(),
            Preferences::default(),
        );
        app.demo = true;
        app
    });
    draw(&app, context, 380.0, 600.0);
    context.simulate_keystrokes("ctrl-2");
    context.simulate_keystrokes("n");
    app.read_with(context, |app, _| {
        assert_eq!(app.module, Module::Calendar);
        assert!(app.selected.is_none() && app.sheet.is_none());
    });
}

#[gpui::test]
fn settings_is_a_centred_dialog_of_at_most_900_by_620_over_the_open_app(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    app.update_in(context, |app, window, context| {
        app.open_settings("general", window, context)
    });
    draw(&app, context, 960.0, 600.0);

    let viewport = app.update_in(context, |_, window, _| window.viewport_size());
    let layer = context
        .debug_bounds("settings-dialog-layer")
        .expect("the dimmed layer over the whole window");
    assert_eq!(layer.origin, point(px(0.0), px(0.0)));
    assert_eq!(layer.size, viewport);
    let card = context
        .debug_bounds("settings-dialog")
        .expect("the dialog card");
    assert!(f32::from(card.size.width) <= 900.0 && f32::from(card.size.height) <= 620.0);
    let (card_center, window_center) = (card.center(), layer.center());
    assert!((f32::from(card_center.x) - f32::from(window_center.x)).abs() <= 1.0);
    assert!((f32::from(card_center.y) - f32::from(window_center.y)).abs() <= 1.0);

    let menu = context
        .debug_bounds("settings-page-general")
        .expect("the General row of the section nav");
    assert!(menu.left() >= card.left() && f32::from(menu.right() - card.left()) <= 230.0);
    let column = context.debug_bounds("settings-page").expect("page column");
    assert!(f32::from(column.size.width) <= 640.0, "{column:?}");
    assert!(column.left() >= card.left() + px(230.0), "{column:?}");
    assert!(column.right() <= card.right(), "{column:?}");
    assert!(
        context.debug_bounds("close-settings").is_some(),
        "the close button of the title bar"
    );
    // The app stays drawn under the scrim: its sidebar is still there.
    assert!(context.debug_bounds("calendar-help").is_some());
    app.read_with(context, |app, _| assert!(!app.modal_open()));
}

#[gpui::test]
fn the_dialog_closes_from_its_button_the_scrim_and_escape_without_changing_the_app(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context, 1050.0, 680.0);

    for close in ["button", "scrim", "escape"] {
        context.simulate_keystrokes("ctrl-,");
        app.read_with(context, |app, _| assert!(app.settings_open));
        draw(&app, context, 1050.0, 680.0);
        match close {
            "button" => {
                let button = context.debug_bounds("close-settings").unwrap();
                context.simulate_click(button.center(), Modifiers::default());
            }
            "scrim" => {
                context.simulate_click(point(px(4.0), px(4.0)), Modifiers::default());
            }
            _ => context.simulate_keystrokes("escape"),
        }
        app.read_with(context, |app, _| {
            assert!(!app.settings_open, "{close}");
            assert_eq!(app.module, Module::Calendar, "{close}");
        });
    }
}

#[gpui::test]
fn the_dialog_fits_the_minimum_window(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    for section in [
        "general",
        "notifications",
        "tray",
        "working-hours",
        "accounts",
        "google",
    ] {
        app.update_in(context, |app, window, context| {
            app.open_settings(section, window, context)
        });
        draw(&app, context, 960.0, 600.0);
        let card = context.debug_bounds("settings-dialog").expect(section);
        let viewport = app.update_in(context, |_, window, _| window.viewport_size());
        assert!(card.right() <= viewport.width && card.bottom() <= viewport.height);
    }
}

#[gpui::test]
fn the_sidebar_is_behind_the_scrim_of_the_settings_dialog(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context, 1050.0, 680.0);

    context.simulate_keystrokes("ctrl-,");
    app.read_with(context, |app, _| assert!(app.settings_open));
    // Ctrl+2 does nothing now: the dialog stays and the app stays Calendar.
    context.simulate_keystrokes("ctrl-2");
    app.read_with(context, |app, _| {
        assert!(app.settings_open && app.module == Module::Calendar)
    });

    // A click on the sidebar lands on the scrim: it closes the dialog and stays in the app.
    draw(&app, context, 1050.0, 680.0);
    let more = context.debug_bounds("calendar-help").expect("Help");
    context.simulate_click(more.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(!app.settings_open && app.module == Module::Calendar)
    });
}

#[gpui::test]
fn a_segmented_setting_saves_the_clicked_value(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    app.update_in(context, |app, window, context| {
        app.open_settings("calendar-view", window, context)
    });
    draw(&app, context, 1050.0, 680.0);

    let sunday = context
        .debug_bounds("week-start-1")
        .expect("the Sunday segment");
    context.simulate_click(sunday.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(app.preferences.sunday_first));
    draw(&app, context, 1050.0, 680.0);
    let monday = context
        .debug_bounds("week-start-0")
        .expect("the Monday segment");
    context.simulate_click(monday.center(), Modifiers::default());
    app.read_with(context, |app, _| assert!(!app.preferences.sunday_first));
}

#[gpui::test]
fn the_mail_consent_is_a_modal_below_the_header_band_and_escape_closes_it(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| app.demo = true);
    app.update_in(context, |app, window, context| {
        app.open_settings("google", window, context);
        app.open_mail_consent("account".into(), window, context);
    });
    draw(&app, context, 960.0, 600.0);

    let dialog = context
        .debug_bounds("consent-dialog")
        .expect("the consent dialog");
    assert!(
        f32::from(dialog.top()) >= crate::theme::HEADER_HEIGHT,
        "{dialog:?}"
    );
    assert!(context.debug_bounds("window-controls").is_some());
    app.read_with(context, |app, _| assert!(app.modal_open()));
    context.simulate_keystrokes("ctrl-2");
    app.read_with(context, |app, _| {
        assert!(
            app.settings_open && app.module == Module::Calendar,
            "shortcuts are inert"
        )
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(
            app.consent.is_none() && app.settings_open,
            "Escape closes only the step"
        )
    });
}

#[gpui::test]
fn setup_is_the_settings_page_with_the_sidebar_the_menu_and_the_header(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Empty);
        app.setup = true;
        app.open_settings("google", window, context);
    });
    for (width, height) in [(1280.0, 800.0), (960.0, 600.0)] {
        draw(&app, context, width, height);
        let page = context.debug_bounds("settings-page").expect("the page");
        assert!(f32::from(page.size.width) <= 680.0, "{width}: {page:?}");
        assert!(context.debug_bounds("calendar-help").is_some());
        assert!(context.debug_bounds("settings-menu").is_some());
        let controls = context.debug_bounds("window-controls").expect("controls");
        assert!(f32::from(controls.top()) < crate::theme::HEADER_HEIGHT);
        for selector in ["setup-step-0", "setup-step-1", "setup-step-2"] {
            assert!(context.debug_bounds(selector).is_some());
        }
    }
}

#[gpui::test]
fn setup_is_locked_until_an_account_exists(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Empty);
        app.setup = true;
        app.open_settings("google", window, context);
        app.focus.focus(window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    app.read_with(context, |app, _| assert!(app.setup_locked()));

    context.simulate_keystrokes("ctrl-2");
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(app.settings_open && app.module == Module::Calendar && app.setup)
    });
    for tile in ["new-event", "calendar-help"] {
        let bounds = context.debug_bounds(tile).expect("the tile");
        context.simulate_click(bounds.center(), Modifiers::default());
        app.read_with(context, |app, _| {
            assert!(app.settings_open, "{tile} is inert")
        });
    }
    // Forwarded requests cannot get around the lock either.
    app.update_in(context, |app, window, context| {
        app.apply_forwarded(
            &Launch {
                module: Module::Mail,
                ..Launch::default()
            },
            window,
            context,
        )
    });
    app.read_with(context, |app, _| {
        assert!(app.settings_open && app.module == Module::Calendar)
    });

    // The account appears: setup unlocks and the page shows the apps step.
    app.update(context, |app, _| {
        load_demo(app, crate::demo::Variant::MailAccess)
    });
    app.read_with(context, |app, _| {
        assert!(!app.setup_locked());
        assert_eq!(app.setup_step(), setup::SetupStep::Apps);
    });
    draw(&app, context, 1050.0, 680.0);
    let open = context
        .debug_bounds("setup-open-calendar")
        .expect("Open Calendar");
    context.simulate_click(open.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(
            !app.settings_open && app.module == Module::Calendar && !app.setup,
            "leaving ends setup"
        )
    });
}

#[gpui::test]
fn the_setup_step_follows_the_snapshot_and_the_sign_in(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Empty);
        app.setup = true;
        app.open_settings("google", window, context);
        assert_eq!(app.setup_step(), setup::SetupStep::Client);
        app.sign_in = SignInState::Waiting;
        assert_eq!(app.setup_step(), setup::SetupStep::SigningIn);
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(context.debug_bounds("setup-signing-in").is_some());
    app.update(context, |app, _| {
        app.sign_in = SignInState::Idle;
        load_demo(app, crate::demo::Variant::MailAccess);
        assert_eq!(app.setup_step(), setup::SetupStep::Apps);
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(context.debug_bounds("setup-open-calendar").is_some());
    assert!(context.debug_bounds("setup-signing-in").is_none());
}

#[gpui::test]
fn open_calendar_ends_setup(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::MailAccess);
        app.setup = true;
        app.open_settings("google", window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    let open = context
        .debug_bounds("setup-open-calendar")
        .expect("Open Calendar");
    context.simulate_click(open.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(!app.setup && !app.settings_open && app.module == Module::Calendar)
    });
}

#[gpui::test]
fn the_tray_menu_requests_open_a_fresh_event_or_message(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update(context, |app, _| {
        app.demo = true;
        let today = Utc::now().with_timezone(&crate::demo::ZONE).date_naive();
        let demo = Arc::new(crate::demo::snapshot_for(
            crate::demo::Variant::Healthy,
            today,
            false,
        ));
        app.mail.snapshot_changed(&demo);
        app.snapshot = demo;
        app.snapshot_loaded = true;
    });
    app.update_in(context, |app, window, context| {
        app.apply_forwarded(
            &Launch {
                new_message: true,
                module: Module::Mail,
                ..Launch::default()
            },
            window,
            context,
        )
    });
    // Mail is frozen: the request does not leave the Calendar.
    app.read_with(context, |app, _| assert_eq!(app.module, Module::Calendar));
    app.update_in(context, |app, window, context| {
        app.apply_forwarded(
            &Launch {
                new_event: true,
                ..Launch::default()
            },
            window,
            context,
        )
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.module, Module::Calendar);
        assert!(app.sheet.is_some());
    });
}

#[gpui::test]
fn the_calendar_title_follows_the_displayed_dates(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let title = |app: &Entity<Shell>, context: &mut VisualTestContext| {
        app.update(context, |app, context| app.calendar_header(context).title)
    };
    app.update(context, |app, _| {
        app.view = GridView::Week;
        // 30 Nov to 6 Dec: mostly December.
        app.date = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        app.horizontal_fraction = 0.0;
    });
    assert_eq!(title(&app, context), "December 2026");
    app.update(context, |app, _| {
        // Scrolled most of a column: the first displayed date is 1 Dec.
        app.date = NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
        app.horizontal_fraction = 0.6;
    });
    assert_eq!(title(&app, context), "December 2026");
}

#[gpui::test]
fn the_open_window_rerenders_every_minute(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    let renders = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let counter = renders.clone();
    context.update(|_, cx| {
        cx.observe(&app, move |_, _| counter.set(counter.get() + 1))
            .detach()
    });
    let before = renders.get();
    context
        .executor()
        .advance_clock(std::time::Duration::from_secs(61));
    context.run_until_parked();
    assert!(renders.get() > before, "the now-line needs a tick");
}

/// The demo snapshot as the first real one: accounts, calendars and mail.
fn load_demo(app: &mut Shell, variant: crate::demo::Variant) {
    let today = Utc::now().with_timezone(&crate::demo::ZONE).date_naive();
    let demo = Arc::new(crate::demo::snapshot_for(variant, today, false));
    app.mail.snapshot_changed(&demo);
    app.snapshot = demo;
    app.snapshot_loaded = true;
}

#[gpui::test]
fn the_setup_guide_opens_in_place_and_back_returns_to_setup(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Empty);
        app.setup = true;
        app.open_settings("google", window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    let guide = context
        .debug_bounds("open-guide")
        .expect("the Setup guide button");
    context.simulate_click(guide.center(), Modifiers::default());
    draw(&app, context, 1050.0, 680.0);
    app.read_with(context, |app, _| {
        assert!(app.settings_open && app.settings_section == "google-guide")
    });
    assert!(context.debug_bounds("settings-page").is_some());
    assert!(context.debug_bounds("setup-step-0").is_none());
    let back = context.debug_bounds("guide-back").expect("Back");
    context.simulate_click(back.center(), Modifiers::default());
    draw(&app, context, 1050.0, 680.0);
    assert!(
        context.debug_bounds("setup-step-0").is_some(),
        "back to the setup page"
    );

    // A forwarded Settings request is the same page, never under anything.
    app.update_in(context, |app, window, context| {
        app.apply_forwarded(
            &Launch {
                settings: Some("google-guide".into()),
                ..Launch::default()
            },
            window,
            context,
        )
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(context.debug_bounds("guide-back").is_some());
}

#[gpui::test]
fn a_draft_request_and_setup_wait_for_the_first_real_snapshot(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.launch(
            &Launch {
                demo: true,
                new_event: true,
                ..Launch::default()
            },
            window,
            context,
        )
    });
    app.read_with(context, |app, _| {
        assert!(app.sheet.is_none(), "no calendar to write to yet");
    });
    app.update_in(context, |app, window, context| {
        load_demo(app, crate::demo::Variant::Healthy);
        app.settle_startup(window, context);
    });
    app.read_with(context, |app, _| assert!(app.sheet.is_some()));

    // Someone set up already is not shown setup from the empty start value.
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.startup = Some(Startup {
            decide_setup: true,
            setup_done: false,
            draft: Some(DraftRequest::Message),
        });
        app.settle_startup(window, context);
    });
    app.read_with(context, |app, _| assert!(!app.setup));
    app.update_in(context, |app, window, context| {
        load_demo(app, crate::demo::Variant::Healthy);
        app.settle_startup(window, context);
    });
    app.read_with(context, |app, _| {
        assert!(!app.setup);
        assert!(app.mail.composing(), "the draft opens once accounts exist");
    });

    // Without any account setup starts on Google access, and the draft is not opened.
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.startup = Some(Startup {
            decide_setup: true,
            setup_done: false,
            draft: Some(DraftRequest::Event),
        });
        load_demo(app, crate::demo::Variant::Empty);
        app.settle_startup(window, context);
    });
    app.read_with(context, |app, _| {
        assert!(app.setup && app.sheet.is_none() && app.settings_open)
    });
}

#[gpui::test]
fn escape_cancels_the_consent_during_setup(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::MailAccess);
        app.setup = true;
        app.open_mail_consent("personal".into(), window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(context.debug_bounds("consent-dialog").is_some());
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(app.consent.is_none() && app.setup)
    });
}

#[gpui::test]
fn consent_follows_only_its_own_attempt(context: &mut TestAppContext) {
    use crate::service::{ConsentOutcome, ConsentProgress, ConsentUpdate};
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        app.open_mail_consent("account".into(), window, context);
        app.continue_consent(context);
        let attempt = app.consent.as_ref().and_then(|consent| consent.attempt);
        let stale = app.handle.connect_mail_attempt("account".into());
        assert_ne!(Some(stale), attempt);
        let update = |attempt, progress| ConsentUpdate { attempt, progress };

        app.handle_consent_updates(
            vec![update(
                stale,
                ConsentProgress::Finished(ConsentOutcome::Granted("old".into())),
            )],
            context,
        );
        assert!(
            app.consent.is_some(),
            "an earlier attempt's result is ignored"
        );

        let attempt = attempt.expect("Continue started an attempt");
        app.handle_consent_updates(vec![update(attempt, ConsentProgress::Waiting)], context);
        assert_eq!(
            app.consent.as_ref().map(|c| c.stage.clone()),
            Some(consent::Stage::Waiting)
        );
        app.handle_consent_updates(
            vec![update(
                attempt,
                ConsentProgress::Finished(ConsentOutcome::Failed("No".into())),
            )],
            context,
        );
        assert_eq!(
            app.consent.as_ref().map(|c| c.stage.clone()),
            Some(consent::Stage::Denied("No".into()))
        );
        app.handle_consent_updates(
            vec![update(
                attempt,
                ConsentProgress::Finished(ConsentOutcome::Busy),
            )],
            context,
        );
        assert_eq!(
            app.consent.as_ref().map(|c| c.stage.clone()),
            Some(consent::Stage::Busy)
        );
        app.handle_consent_updates(
            vec![update(
                attempt,
                ConsentProgress::Finished(ConsentOutcome::Granted("ok".into())),
            )],
            context,
        );
        assert!(app.consent.is_none());
    });
}

#[gpui::test]
fn a_flyout_event_leaves_settings_for_the_calendar(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Healthy);
        app.switch_module(Module::Mail, context);
        app.open_settings("mail", window, context);
        let event = super::tests::event_at(app, app.date, 540);
        app.open_event(event, context);
        assert!(!app.settings_open);
        assert_eq!(app.module, Module::Calendar);
        assert!(app.selected.is_some());
    });
}

#[gpui::test]
fn settings_over_an_editor_or_compose_keeps_its_shortcuts(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Healthy);
        app.new_event(window, context);
        assert!(app.sheet.is_some() && app.modal_open());
        app.open_settings("general", window, context);
        assert!(!app.modal_open(), "the page is above the editor");
        app.leave_settings(window, context);
        app.close_sheet();
        app.open_settings("general", window, context);
        app.focus.focus(window, context);
    });
    context.simulate_keystrokes("escape");
    app.read_with(context, |app, _| {
        assert!(!app.settings_open && app.module == Module::Calendar)
    });
}

#[gpui::test]
fn escape_from_settings_returns_the_focus_to_the_window(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        app.open_settings("general", window, context);
        app.focus.focus(window, context);
    });
    context.simulate_keystrokes("escape");
    app.update_in(context, |app, window, _| {
        assert!(!app.settings_open);
        assert!(app.focus.is_focused(window));
    });
}

#[gpui::test]
fn opening_settings_again_keeps_the_page_and_a_new_visit_clears_the_search(
    context: &mut TestAppContext,
) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        app.open_settings("working-hours", window, context);
        assert!(app.working_form.is_some());
        app.show_settings(window, context);
        assert_eq!(app.settings_section, "working-hours");
        assert!(app.working_form.is_some(), "the form is not recreated");
        app.settings_search.update(context, |state, context| {
            state.set_value("zzz", window, context)
        });
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(context.debug_bounds("settings-no-match").is_some());
    app.update_in(context, |app, window, context| {
        app.leave_settings(window, context);
        app.show_settings(window, context);
        assert!(app.settings_search.read(context).value().is_empty());
        assert_eq!(app.settings_section, "general");
    });
}

#[gpui::test]
fn a_disconnected_accounts_page_moves_to_one_that_still_exists(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let (app, context) = context.add_window_view(new_app);
    app.update_in(context, |app, window, context| {
        app.demo = true;
        load_demo(app, crate::demo::Variant::Healthy);
        app.open_settings("account:gone", window, context);
        let model = Model {
            snapshot: app.snapshot.clone(),
            snapshot_loaded: true,
            ..Model::default()
        };
        app.copy_model(&model);
        assert!(app.settings_section.starts_with("account:"));
        assert_ne!(app.settings_section, "account:gone");
    });
}
