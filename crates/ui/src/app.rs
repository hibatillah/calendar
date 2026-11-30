//! The window's root view. It owns the shell (module switch, Settings dialog, first run) and the
//! state of both modules; each `app/` file renders one part of it.
//!
//! Layout follows the approved canvas: no title bar, a sidebar and a content column that both run
//! to the top edge, window controls floating top-right, Settings on the logo button at the
//! sidebar's top-left and the Calendar | Mail tabs at its top-right.

mod accounts;
mod agenda;
mod chrome;
mod compose;
mod controls;
mod details;
mod editor;
mod first_run;
mod gestures;
mod mailbox;
mod navigation;
mod notices;
mod preferences;
mod settings;
mod shell;
mod sidebar;
mod timeline;
mod working_hours;
mod writes;

use crate::mail::MailState;
use crate::service::{Handle, Model, SignInState, Snapshot, snapshot::CalendarView};
use crate::theme::p;
use brief_calendar::CalendarEvent;
use brief_calendar::layout::range_layout;
use brief_model::Module;
use chrono::{Datelike, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use controls::{
    button, calendar_pipe, calendar_toggle, event_hover_surface, event_surface, field, nav_button,
    note, popover,
};
use editor::Editor;
use gestures::{Gesture, GestureKind};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};
pub use preferences::Preferences;
use std::sync::Arc;
use writes::InFlight;

const SIDEBAR: f32 = 248.0;
const GUTTER: f32 = 64.0;
const HOUR: f32 = 52.0;
const RECURRING_NOTE: &str = "Recurring event: changes apply to this occurrence only.";

/// What the process was asked to show first; set from the command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub module: Module,
    /// Open Settings on this page (`general`, `google`, `accounts`, …).
    pub settings: Option<String>,
    /// Show the first-run flow even when an account exists.
    pub first_run: bool,
    pub demo: bool,
    /// Demo only: the Work account's sign-in was rejected.
    pub reconnect: bool,
    /// Demo only: no account is connected yet.
    pub empty: bool,
    /// Demo only: Calendar accounts that have not granted Gmail.
    pub mail_access: bool,
    /// Demo only: open the newest message in the Mail reader.
    pub mail_open: bool,
    /// Demo only: open the compose panel.
    pub mail_compose: bool,
    /// Open this message (`gmail:<account_id>:<message_id>`) as soon as the cache lists it; set by
    /// a clicked new-mail toast.
    pub mail_message: Option<String>,
}

pub struct Shell {
    pub(crate) module: Module,
    preferences: Preferences,
    settings_open: bool,
    settings_section: String,
    working_form: Option<working_hours::WorkingForm>,
    client_form: settings::ClientForm,
    first_run: Option<first_run::FirstRun>,
    pub(crate) mail: MailState,
    demo: bool,
    snapshot: Arc<Snapshot>,
    syncing: bool,
    sign_in: SignInState,
    store_error: Option<String>,
    handle: Handle,
    date: NaiveDate,
    horizontal_fraction: f32,
    month_view: bool,
    view_menu_open: bool,
    timezone: Tz,
    selected: Option<CalendarEvent>,
    editor: Option<Editor>,
    gesture: Option<Gesture>,
    /// Writes sent and not finished; see `writes.rs`.
    writes: Vec<InFlight>,
    /// Why the last write without an open form did not finish.
    write_notice: Option<String>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    hidden_calendars: std::collections::HashSet<String>,
    pub agenda_only: bool,
}

impl Shell {
    pub fn open_settings(&mut self, page: &str, window: &mut Window, context: &mut Context<Self>) {
        self.settings_open = true;
        self.select_settings_section(page, window, context);
    }

    pub fn open_event(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        self.date = event.start.with_timezone(&self.timezone).date_naive();
        self.horizontal_fraction = 0.0;
        self.show_details(event, context);
    }

    pub fn new(
        window: &mut Window,
        context: &mut Context<Self>,
        agenda_only: bool,
        model: Entity<Model>,
        handle: Handle,
        preferences: Preferences,
    ) -> Self {
        // Until the first snapshot arrives with the cache's zone.
        let timezone = brief_sync::system_zone().unwrap_or(Tz::UTC);
        let today = Utc::now().with_timezone(&timezone).date_naive();
        let date = week_start(today, preferences.sunday_first);
        let focus = context.focus_handle();
        focus.focus(window, context);
        let scroll = ScrollHandle::new();
        scroll.set_offset(point(px(0.0), px(-7.0 * HOUR + 10.0)));
        context
            .observe(&model, |app, model, context| {
                let finished = model.update(context, |model, _| {
                    std::mem::take(&mut model.finished_writes)
                });
                let mail_events =
                    model.update(context, |model, _| std::mem::take(&mut model.mail_events));
                app.copy_model(model.read(context));
                app.handle_mail_events(mail_events, context);
                for result in finished {
                    app.finish_write(result, context);
                }
                app.settle_writes();
                context.notify();
            })
            .detach();
        context
            .observe_window_activation(window, |app, window, _| {
                if app.agenda_only && !window.is_window_active() {
                    window.remove_window();
                } else if !app.agenda_only && window.is_window_active() {
                    app.handle.sync_now();
                }
            })
            .detach();
        let client_form = settings::ClientForm::new(window, context);
        let mail = MailState::new(window, context, handle.clone());

        let mut app = Self {
            module: Module::Calendar,
            preferences,
            settings_open: false,
            settings_section: "general".into(),
            working_form: None,
            client_form,
            first_run: None,
            mail,
            demo: false,
            snapshot: Arc::default(),
            syncing: false,
            sign_in: SignInState::Idle,
            store_error: None,
            handle,
            date,
            horizontal_fraction: 0.0,
            month_view: false,
            view_menu_open: false,
            timezone,
            selected: None,
            editor: None,
            gesture: None,
            writes: Vec::new(),
            write_notice: None,
            scroll,
            focus,
            hidden_calendars: Default::default(),
            agenda_only,
        };
        app.copy_model(model.read(context));

        app
    }

    /// Applies the command-line request after the window exists.
    pub fn launch(&mut self, launch: &Launch, window: &mut Window, context: &mut Context<Self>) {
        self.demo = launch.demo;
        self.module = launch.module;
        if launch.demo {
            self.mail.use_demo(Utc::now());
        }
        let needs_first_run = launch.first_run
            || (!launch.demo
                && !brief_platform::settings::Settings::load().first_run_done
                && self.snapshot.accounts.is_empty());
        if needs_first_run {
            self.first_run = Some(first_run::FirstRun::new(self.snapshot.configured));
        }
        if let Some(page) = &launch.settings {
            self.open_settings(page, window, context);
        }
        if launch.demo && launch.mail_open {
            let newest = self
                .mail
                .visible("")
                .first()
                .map(|message| message.message_key.clone());
            if let Some(message_key) = newest {
                self.mail.select(&message_key, false);
            }
        }
        if let Some(key) = &launch.mail_message {
            self.module = Module::Mail;
            self.mail.pending_open = Some(key.clone());
            self.mail.open_pending();
        }
        if launch.demo && launch.mail_compose {
            self.open_compose(None, window, context);
        }
        context.notify();
    }

    /// A request from a later UI process: the Settings page, Mail or one message it names. Leaves
    /// everything else as the user has it.
    pub fn apply_forwarded(
        &mut self,
        launch: &Launch,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if launch.module == Module::Mail || launch.mail_message.is_some() {
            self.switch_module(Module::Mail, context);
        }
        if let Some(page) = &launch.settings {
            self.open_settings(page, window, context);
        }
        if let Some(key) = &launch.mail_message {
            self.mail.pending_open = Some(key.clone());
            self.mail.open_pending();
        }
        context.notify();
    }

    fn copy_model(&mut self, model: &Model) {
        self.snapshot = model.snapshot.clone();
        if let Some(zone) = self.snapshot.zone {
            self.timezone = zone;
        }
        self.syncing = model.syncing;
        self.sign_in = model.sign_in.clone();
        self.store_error = model.error.clone();
        self.mail.snapshot_changed(&self.snapshot);
    }

    fn calendar_visible(&self, event: &CalendarEvent) -> bool {
        !self.hidden_calendars.contains(&event.calendar_id)
    }

    /// Accounts whose credential or last refresh failed; the banner names them.
    fn accounts_needing_reconnect(&self) -> Vec<&crate::service::AccountView> {
        self.snapshot
            .accounts
            .iter()
            .filter(|account| account.needs_reconnect())
            .collect()
    }

    pub(crate) fn switch_module(&mut self, module: Module, context: &mut Context<Self>) {
        if self.module != module {
            self.module = module;
            self.selected = None;
            self.editor = None;
            self.view_menu_open = false;
            tracing::info!(action = "module_switched", module = module.label());
            context.notify();
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod mail_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod tests;
#[cfg(all(test, feature = "ui-tests"))]
mod working_hours_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod write_tests;

/// Whether the saved theme choice resolves to dark right now (`System` follows the OS).
pub fn prefers_dark(preferences: &Preferences, context: &App) -> bool {
    match preferences.theme {
        preferences::ThemeChoice::Dark => true,
        preferences::ThemeChoice::Light => false,
        preferences::ThemeChoice::System => matches!(
            context.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

fn week_start(date: NaiveDate, sunday_first: bool) -> NaiveDate {
    let offset = if sunday_first {
        date.weekday().num_days_from_sunday()
    } else {
        date.weekday().num_days_from_monday()
    };
    date - Duration::days(i64::from(offset))
}

/// The working-hours marker bar: the accent at 60 % over the background.
fn working_marker_color() -> u32 {
    let palette = p();

    crate::theme::mix(palette.accent, palette.background, 0.6)
}
