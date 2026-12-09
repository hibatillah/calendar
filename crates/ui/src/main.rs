#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(all(test, feature = "ui-tests"))]
extern crate gpui_kit as gpui;
mod app;
mod demo;
mod fonts;
mod platform;
mod service;
mod theme;
mod widgets;
use app::{Launch, Preferences, Shell};
use brief_platform::{
    instance::{self, UI_INSTANCE},
    logging,
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const WINDOW_TITLE: &str = "Brief";

/// What the tray process (or the user) asked this process to show first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Request {
    /// The tray's "coming up" popup instead of the main window.
    agenda: bool,
    launch: Launch,
}

impl Request {
    /// `--agenda`, `--settings[=page]` and `--new-event` (the tray menu),
    /// `--setup=client|signing-in|done` (first launch, demo data) and, for reviewing screens
    /// without a Google account, `--demo`, `--demo=reconnect`, `--demo=empty` and, with `--agenda`, `--demo=quiet` and
    /// `--demo=signed-out`. Unknown
    /// arguments are ignored.
    fn from_arguments(arguments: impl Iterator<Item = String>) -> Self {
        let mut request = Self::default();
        for argument in arguments {
            match argument.as_str() {
                "--agenda" => request.agenda = true,
                "--settings" => request.launch.settings = Some("general".into()),
                "--setup=client" | "--setup=signing-in" | "--setup=done" => {
                    request.launch.demo = true;
                    request.launch.setup = argument.strip_prefix("--setup=").map(str::to_owned);
                }
                "--new-event" => request.launch.new_event = true,
                "--calendar-month" => request.launch.calendar_month = true,
                "--calendar-day" => request.launch.calendar_day = true,
                "--calendar-event" => request.launch.calendar_event = true,
                "--calendar-edit" => request.launch.calendar_edit = true,
                "--calendar-menu" => request.launch.calendar_menu = true,
                other if other.starts_with("--calendar-panel=") => {
                    request.launch.demo = true;
                    request.launch.calendar_panel =
                        other.strip_prefix("--calendar-panel=").map(str::to_owned);
                }
                other if other.starts_with("--calendar-days=") => {
                    request.launch.demo = true;
                    request.launch.calendar_days = other
                        .strip_prefix("--calendar-days=")
                        .and_then(|days| days.parse().ok());
                }
                "--demo" => request.launch.demo = true,
                "--demo=empty" => {
                    request.launch.demo = true;
                    request.launch.empty = true;
                }
                "--demo=quiet" => {
                    request.launch.demo = true;
                    request.launch.quiet = true;
                }
                "--demo=signed-out" => {
                    request.launch.demo = true;
                    request.launch.signed_out = true;
                }
                "--demo=reconnect" => {
                    request.launch.demo = true;
                    request.launch.reconnect = true;
                }
                other => {
                    if let Some(page) = other.strip_prefix("--settings=") {
                        request.launch.settings = Some(page.to_owned());
                    } else if let Some(view) = other.strip_prefix("--demo-view=") {
                        request.launch.demo = true;
                        request.launch.view = Some(view.to_owned());
                    }
                }
            }
        }

        request
    }
}

struct DesktopState {
    main: Option<WindowHandle<base::Root>>,
    view: Option<Entity<Shell>>,
    handle: service::Handle,
    model: Entity<service::Model>,
    launch: Launch,
}

impl Global for DesktopState {}

fn main() {
    let started = Instant::now();
    let request = Request::from_arguments(std::env::args().skip(1));
    let demo = request.launch.demo;
    if demo {
        // The demo never touches the real data folder, settings or credentials.
        // SAFETY: nothing else has started, so no other thread reads the environment yet.
        unsafe { std::env::set_var("BRIEF_DATA_DIR", std::env::temp_dir().join("brief-demo")) };
    }
    // A second UI process only brings the first one forward; closing the last window ends a process.
    let _instance = if demo {
        None
    } else {
        match instance::acquire(UI_INSTANCE) {
            Ok(instance) => instance,
            Err(_) => {
                // The running process acts on Settings and new-event requests itself.
                let arguments: Vec<String> = std::env::args().skip(1).collect();
                platform::forward_arguments(&arguments);
                return platform::focus_existing_window();
            }
        }
    };
    if !demo {
        logging::init("ui");
    }
    let (handle, updates) = if demo {
        (service::Handle::disconnected(), None)
    } else {
        let (handle, updates) = service::start();
        (handle, Some(updates))
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |context| {
            gpui_kit::init(context);
            fonts::register(context);
            let preferences = Preferences::load_from_data_directory();
            theme::apply(app::prefers_dark(&preferences, context), context);
            let mut initial = service::Model::default();
            if demo {
                let setup = request.launch.setup.as_deref();
                // The flyout's "nothing planned" has accounts but no events, so `--demo=empty
                // --agenda` keeps the healthy accounts and clears the events below.
                let no_accounts = (request.launch.empty && !request.agenda)
                    || request.launch.signed_out
                    || matches!(setup, Some("client" | "signing-in"));
                let variant = if no_accounts {
                    demo::Variant::Empty
                } else if request.launch.reconnect {
                    demo::Variant::Reconnect
                } else {
                    demo::Variant::Healthy
                };
                let today = chrono::Utc::now().with_timezone(&demo::ZONE).date_naive();
                let mut snapshot = demo::snapshot_for(variant, today, preferences.sunday_first);
                if request.agenda && variant == demo::Variant::Healthy {
                    if request.launch.empty || request.launch.quiet {
                        snapshot.events.clear();
                    }
                    if !request.launch.empty {
                        snapshot.events.extend(demo::flyout_events(
                            chrono::Utc::now(),
                            request.launch.quiet,
                        ));
                    }
                }
                initial.snapshot = Arc::new(snapshot);
                initial.snapshot_loaded = true;
                if setup == Some("signing-in") {
                    initial.sign_in = service::SignInState::Waiting;
                }
            }
            let model = context.new(|_| initial);
            if let Some(updates) = updates {
                let feed = model.clone();
                context
                    .spawn(async move |context| {
                        while let Ok(update) = updates.recv().await {
                            feed.update(context, |model, context| {
                                model.apply(update);
                                context.notify();
                            });
                        }
                    })
                    .detach();
            }
            context.set_global(DesktopState {
                main: None,
                view: None,
                handle,
                model,
                launch: request.launch.clone(),
            });
            // Closing the last window always ends this process. With "Keep running in the tray" off
            // it also ends the tray, but only once the main window was shown by this process: a
            // process that only ever showed the flyout never does. Decided when the window closes,
            // since the flyout can open the main window later.
            context
                .on_window_closed(move |context, _| {
                    if context.windows().is_empty() {
                        let keep_tray = Preferences::load_from_data_directory().close_to_tray;
                        let ends_tray_too =
                            !demo && context.global::<DesktopState>().main.is_some();
                        tracing::info!(action = "last_window_closed", keep_tray);
                        if ends_tray_too && !keep_tray {
                            platform::tray_command("--quit");
                        }
                        context.quit();
                    }
                })
                .detach();
            if !demo {
                // Later UI processes (a toast click, the tray menu) hand their request over here.
                let (sender, requests) = async_channel::unbounded();
                platform::listen(sender);
                context
                    .spawn(async move |context| {
                        while let Ok(arguments) = requests.recv().await {
                            context.update(|context| forwarded_request(arguments, context));
                        }
                    })
                    .detach();
            }
            if request.agenda {
                open_agenda(context);
            } else {
                open_main(context);
            }
            context.activate(true);
            tracing::info!(
                action = "ui_ready",
                elapsed_ms = started.elapsed().as_millis() as u64
            );
        });
}

/// A request from a later UI process: show the main window (also when this process only shows
/// the tray's agenda popup) and apply the Settings or new-event part of it.
fn forwarded_request(arguments: Vec<String>, context: &mut App) {
    let request = Request::from_arguments(arguments.into_iter());
    if request.agenda {
        // A tray left click: the flyout, not the main window.
        return open_agenda(context);
    }
    apply_to_main(request.launch, context);
}

/// Shows the main window and applies the Settings or new-event part of `launch` to it.
fn apply_to_main(launch: Launch, context: &mut App) {
    context.global_mut::<DesktopState>().launch = launch.clone();
    open_main(context);
    let handle = context.global::<DesktopState>().main;
    let view = context.global::<DesktopState>().view.clone();
    if let (Some(handle), Some(view)) = (handle, view) {
        let _ = handle.update(context, |_, window, context| {
            view.update(context, |app, context| {
                app.apply_forwarded(&launch, window, context)
            })
        });
    }
}

/// Settings of the flyout (the gear, Connect Google): the main window opened on `page`.
pub fn open_settings(page: &str, context: &mut App) {
    let launch = Launch {
        settings: Some(page.to_owned()),
        demo: context.global::<DesktopState>().launch.demo,
        ..Launch::default()
    };
    apply_to_main(launch, context);
}

/// "New event" of the flyout: the main window with an empty event form.
pub fn open_new_event(context: &mut App) {
    open_main(context);
    let handle = context.global::<DesktopState>().main;
    let view = context.global::<DesktopState>().view.clone();
    if let (Some(handle), Some(view)) = (handle, view) {
        let _ = handle.update(context, |_, window, context| {
            view.update(context, |app, context| app.open_new_event(window, context))
        });
    }
}

pub fn open_main(context: &mut App) {
    if let Some(handle) = context.global::<DesktopState>().main
        && handle
            .update(context, |_, window, _| window.activate_window())
            .is_ok()
    {
        context.activate(true);
        context.global::<DesktopState>().handle.sync_now();
        return;
    }
    // The demo opens at the design canvas size (1280 x 800) so screens can be compared 1:1.
    let window_size = if context.global::<DesktopState>().launch.demo {
        size(px(1280.0), px(800.0))
    } else {
        size(px(1180.0), px(760.0))
    };
    let bounds = Bounds::centered(None, window_size, context);
    let handle = context
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.0), px(600.0))),
                window_background: platform::backdrop(),
                // No title bar: the shell draws its own top row and window controls.
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(9.0), px(9.0))),
                }),
                window_decorations: Some(WindowDecorations::Client),
                app_id: Some("app.brief.ui".into()),
                ..Default::default()
            },
            |window, context| {
                let (model, handle, launch) = {
                    let state = context.global::<DesktopState>();
                    (
                        state.model.clone(),
                        state.handle.clone(),
                        state.launch.clone(),
                    )
                };
                let view = context.new(|context| {
                    Shell::new(
                        window,
                        context,
                        false,
                        model,
                        handle,
                        Preferences::load_from_data_directory(),
                    )
                });
                view.update(context, |app, context| app.launch(&launch, window, context));
                context.global_mut::<DesktopState>().view = Some(view.clone());
                context
                    .new(|context| base::Root::new(view, window, context).bg(transparent_black()))
            },
        )
        .expect("Open Brief window");
    context.global_mut::<DesktopState>().main = Some(handle);
    context.global::<DesktopState>().handle.sync_now();
    tracing::info!(action = "main_window_opened");
}

pub fn show_event(event: brief_calendar::CalendarEvent, context: &mut App) {
    open_main(context);
    let handle = context.global::<DesktopState>().main;
    let view = context.global::<DesktopState>().view.clone();
    if let (Some(handle), Some(view)) = (handle, view) {
        let _ = handle.update(context, |_, _, context| {
            view.update(context, |app, context| app.open_event(event, context))
        });
    }
}

/// The tray flyout (left click). It removes itself once it has been active and loses focus; the
/// process ends with it only when nothing else is open. A process that has not read the cache yet
/// waits (at most 0.6 s) for the first snapshot, so the window opens at the height of its content
/// and is not resized after it is shown.
fn open_agenda(context: &mut App) {
    let (model, demo) = {
        let state = context.global::<DesktopState>();
        (state.model.clone(), state.launch.demo)
    };
    if demo || model.read(context).snapshot_loaded {
        return show_agenda(context);
    }
    context
        .spawn(async move |context| {
            for _ in 0..40 {
                if context.update(|context| model.read(context).snapshot_loaded) {
                    break;
                }
                context
                    .background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
            }
            context.update(show_agenda);
        })
        .detach();
}

fn show_agenda(context: &mut App) {
    let (model, service, demo) = {
        let state = context.global::<DesktopState>();
        (state.model.clone(), state.handle.clone(), state.launch.demo)
    };
    service.sync_now();
    let preferences = Preferences::load_from_data_directory();
    let height = app::flyout_height_for(model.read(context), &preferences);
    let bounds = platform::agenda_bounds(context, !demo, height);
    let opened = context.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: platform::backdrop(),
            titlebar: None,
            is_resizable: false,
            kind: WindowKind::PopUp,
            focus: true,
            ..Default::default()
        },
        |window, context| {
            platform::round_flyout_corners(window);
            let view = context
                .new(|context| Shell::new(window, context, true, model, service, preferences));
            if demo {
                view.update(context, |app, _| app.use_demo());
            }
            window.activate_window();
            context.new(|context| base::Root::new(view, window, context).bg(transparent_black()))
        },
    );
    match opened {
        Ok(_) => tracing::info!(action = "tray_agenda_opened"),
        Err(error) => tracing::error!(%error, "Could not open tray agenda"),
    }
}

#[cfg(test)]
mod tests {
    use super::Request;

    fn request(arguments: &[&str]) -> Request {
        Request::from_arguments(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn arguments_choose_the_first_window() {
        assert_eq!(request(&[]), Request::default());
        assert!(request(&["--agenda"]).agenda);
        assert_eq!(
            request(&["--settings"]).launch.settings.as_deref(),
            Some("general")
        );
        assert_eq!(
            request(&["--settings=google"]).launch.settings.as_deref(),
            Some("google")
        );
        assert!(request(&["--new-event"]).launch.new_event);
        let setup = request(&["--setup=signing-in"]).launch;
        assert!(setup.demo && setup.setup.as_deref() == Some("signing-in"));
        assert_eq!(request(&["--setup=other"]), Request::default());
        // The removed Mail arguments are ignored like any unknown one.
        for old in [
            "--mail",
            "--mail-message=x",
            "--new-message",
            "--demo=mail-access",
            "--demo-consent=ask",
            "--setup=apps",
        ] {
            assert_eq!(request(&[old]), Request::default(), "{old}");
        }
        assert_eq!(request(&["--unknown"]), Request::default());
    }

    #[test]
    fn demo_flags_never_leave_demo_half_set() {
        let plain = request(&["--demo"]);
        assert!(plain.launch.demo && !plain.launch.reconnect);
        let broken = request(&["--demo=reconnect"]);
        assert!(broken.launch.demo && broken.launch.reconnect);
    }
}
