#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(all(test, feature = "ui-tests"))]
extern crate gpui_kit as gpui;
mod app;
mod brand;
mod demo;
mod fonts;
mod mail;
mod platform;
mod service;
mod theme;
mod widgets;
use app::{Launch, Preferences, Shell};
use brief_model::Module;
use brief_platform::{
    instance::{self, UI_INSTANCE},
    logging,
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use std::time::Instant;

pub const WINDOW_TITLE: &str = "Brief";

/// What the tray process (or the user) asked this process to show first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Request {
    /// The tray's "coming up" popup instead of the main window.
    agenda: bool,
    launch: Launch,
}

impl Request {
    /// `--agenda`, `--settings[=page]`, `--mail`, `--mail-message=<key>` (a clicked new-mail toast),
    /// `--first-run` and, for reviewing screens without
    /// a Google account, `--demo`, `--demo=reconnect`, `--demo=mail-access` and `--demo=empty` (with `--mail-open` or `--mail-compose` to
    /// start on an open message or the compose panel). Unknown arguments are ignored.
    fn from_arguments(arguments: impl Iterator<Item = String>) -> Self {
        let mut request = Self::default();
        for argument in arguments {
            match argument.as_str() {
                "--agenda" => request.agenda = true,
                "--settings" => request.launch.settings = Some("general".into()),
                "--mail" => request.launch.module = Module::Mail,
                "--mail-open" => {
                    request.launch.module = Module::Mail;
                    request.launch.mail_open = true;
                }
                "--mail-compose" => {
                    request.launch.module = Module::Mail;
                    request.launch.mail_compose = true;
                }
                "--first-run" => request.launch.first_run = true,
                other if other.starts_with("--mail-message=") => {
                    request.launch.module = Module::Mail;
                    request.launch.mail_message = other
                        .strip_prefix("--mail-message=")
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned);
                }
                "--demo" => request.launch.demo = true,
                "--demo=empty" => {
                    request.launch.demo = true;
                    request.launch.empty = true;
                }
                "--demo=mail-access" => {
                    request.launch.demo = true;
                    request.launch.mail_access = true;
                    request.launch.module = Module::Mail;
                }
                "--demo=reconnect" => {
                    request.launch.demo = true;
                    request.launch.reconnect = true;
                }
                other => {
                    if let Some(page) = other.strip_prefix("--settings=") {
                        request.launch.settings = Some(page.to_owned());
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
                // The running process acts on Settings, Mail and message requests itself.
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
        .with_assets(brand::Assets)
        .run(move |context| {
            gpui_kit::init(context);
            fonts::register(context);
            let preferences = Preferences::load_from_data_directory();
            theme::apply(app::prefers_dark(&preferences, context), context);
            let mut initial = service::Model::default();
            if demo {
                let variant = if request.launch.empty {
                    demo::Variant::Empty
                } else if request.launch.mail_access {
                    demo::Variant::MailAccess
                } else if request.launch.reconnect {
                    demo::Variant::Reconnect
                } else {
                    demo::Variant::Healthy
                };
                let today = chrono::Utc::now().with_timezone(&demo::ZONE).date_naive();
                initial.snapshot = Arc::new(demo::snapshot(variant, today));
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
            // Closing the window always ends this process. With "Keep running in the tray" off it
            // also ends the tray; the tray's own agenda popup never does.
            let ends_tray_too = !demo && !request.agenda;
            context
                .on_window_closed(move |context, _| {
                    if context.windows().is_empty() {
                        let keep_tray = Preferences::load_from_data_directory().close_to_tray;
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
/// the tray's agenda popup) and apply the Settings, Mail or message part of it.
fn forwarded_request(arguments: Vec<String>, context: &mut App) {
    let request = Request::from_arguments(arguments.into_iter());
    context.global_mut::<DesktopState>().launch = request.launch.clone();
    open_main(context);
    let handle = context.global::<DesktopState>().main;
    let view = context.global::<DesktopState>().view.clone();
    if let (Some(handle), Some(view)) = (handle, view) {
        let _ = handle.update(context, |_, window, context| {
            view.update(context, |app, context| {
                app.apply_forwarded(&request.launch, window, context)
            })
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
    let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), context);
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

/// The tray's "coming up" popup. It removes itself when it loses focus, so this process ends then.
fn open_agenda(context: &mut App) {
    let (model, service) = {
        let state = context.global::<DesktopState>();
        (state.model.clone(), state.handle.clone())
    };
    service.sync_now();
    let bounds = platform::agenda_bounds(context);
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
            let view = context.new(|context| {
                Shell::new(
                    window,
                    context,
                    true,
                    model,
                    service,
                    Preferences::load_from_data_directory(),
                )
            });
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
    use brief_model::Module;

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
        assert_eq!(request(&["--mail"]).launch.module, Module::Mail);
        let message = request(&["--mail-message=gmail:account:abc"]).launch;
        assert_eq!(message.module, Module::Mail);
        assert_eq!(message.mail_message.as_deref(), Some("gmail:account:abc"));
        assert_eq!(request(&["--mail-message="]).launch.mail_message, None);
        let open = request(&["--mail-open"]).launch;
        assert!(open.mail_open && !open.mail_compose && open.module == Module::Mail);
        let compose = request(&["--mail-compose"]).launch;
        assert!(compose.mail_compose && !compose.mail_open && compose.module == Module::Mail);
        assert!(request(&["--first-run"]).launch.first_run);
        assert_eq!(request(&["--unknown"]), Request::default());
    }

    #[test]
    fn demo_flags_never_leave_demo_half_set() {
        let plain = request(&["--demo"]);
        assert!(plain.launch.demo && !plain.launch.reconnect);
        let access = request(&["--demo=mail-access"]).launch;
        assert!(access.demo && access.mail_access && access.module == Module::Mail);
        let broken = request(&["--demo=reconnect"]);
        assert!(broken.launch.demo && broken.launch.reconnect);
    }
}
