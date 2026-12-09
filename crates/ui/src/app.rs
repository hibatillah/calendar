//! The window's root view. It owns the shell (module switch, Settings page, first-launch setup) and the
//! state of both modules; each `app/` file renders one part of it.
//!
//! Layout follows the "Full app (rail)" canvas: no title bar; a 52 px rail with one icon per app
//! (`modules.rs` is the registry), the open app's sidebar, then the content column whose 50 px
//! header carries the app's controls and the window controls.

mod accounts;
mod agenda;
pub use agenda::flyout_height_for;
mod calendar_page;
mod chrome;
mod colors;
mod commands;
mod compose;
mod consent;
mod controls;
mod delete_confirm;
mod details;
mod event_sheet;
mod form_place;
mod form_time;
mod gestures;
mod mailbox;
mod modules;
mod navigation;
mod notices;
mod overlays;
mod preferences;
mod reader;
mod reminders;
mod selection;
mod settings;
mod setup;
mod sheet_blocks;
mod sheet_extras;
mod sheet_pick;
mod sheet_popover;
mod shell;
mod sidebar;
mod timeline;
mod upcoming;
mod working_hours;
mod writes;
mod zones;

use crate::mail::MailState;
use crate::service::{Handle, Model, SignInState, Snapshot, snapshot::CalendarView};
use crate::theme::p;
use brief_calendar::CalendarEvent;
use brief_calendar::layout::range_layout;
use brief_model::Module;
use chrono::{Datelike, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;
use controls::{button, calendar_row, nav_button, note};
use event_sheet::EventSheet;
use gestures::{Gesture, GestureKind};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};
pub use preferences::Preferences;
use std::sync::Arc;
use writes::InFlight;

const GUTTER: f32 = 56.0;
/// How often the open window re-renders to move the now-line.
const CLOCK_TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// Height of one hour in the week grid and in the day grid (the canvas' `.hl` rows).
const HOUR: f32 = crate::theme::HOUR_HEIGHT;
const DAY_HOUR: f32 = crate::theme::DAY_HOUR_HEIGHT;

/// Which calendar grid is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GridView {
    Day,
    #[default]
    Week,
    Month,
}

/// What the process was asked to show first; set from the command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub module: Module,
    /// Open Settings on this page (`general`, `google`, `accounts`, …).
    pub settings: Option<String>,
    /// Demo only: open Google access in setup mode, as the first launch does. The step follows
    /// the demo's accounts and sign-in state.
    pub setup: Option<String>,
    /// Demo only: open the Turn on Mail step over Google access in this state: `ask`, `waiting`,
    /// `denied` or `busy`.
    pub consent: Option<String>,
    /// Demo only: open the calendar in this view (`day`, `week` or `month`).
    pub view: Option<String>,
    /// The tray menu's New event: the calendar with a fresh draft open.
    pub new_event: bool,
    /// The tray menu's New message: Mail with an empty compose panel.
    pub new_message: bool,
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
    /// Demo only, for reviewing Mail states: the Personal inbox, the three-pane layout, the
    /// reader's More menu and the search bar.
    pub mail_personal: bool,
    pub mail_three_pane: bool,
    pub mail_more: bool,
    pub mail_search: bool,
    /// Demo only, for reviewing Calendar states: the month view, the details popover of the
    /// first event on the selected week's third day, its editor and the event context menu.
    pub calendar_month: bool,
    pub calendar_day: bool,
    pub calendar_event: bool,
    pub calendar_edit: bool,
    pub calendar_menu: bool,
    /// Demo only: open the events panel of this calendar (`main`, `family`, `holidays`, `team`).
    pub calendar_panel: Option<String>,
    /// Demo only: the number of days the week view shows.
    pub calendar_days: Option<i64>,
    /// Open this message (`gmail:<account_id>:<message_id>`) as soon as the cache lists it; set by
    /// a clicked new-mail toast.
    pub mail_message: Option<String>,
}

/// A draft the tray menu asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DraftRequest {
    Event,
    Message,
}

/// Decisions that need the first real snapshot: before it the shell only has the empty start
/// value, which would show "Connect a Google account", "No account can send mail" or the setup
/// page to someone who is already set up.
#[derive(Default)]
struct Startup {
    /// Start setup when no account exists and it was not finished before.
    decide_setup: bool,
    setup_done: bool,
    draft: Option<DraftRequest>,
}

pub struct Shell {
    pub(crate) module: Module,
    preferences: Preferences,
    settings_open: bool,
    settings_section: String,
    /// A snapshot read from the cache has arrived.
    snapshot_loaded: bool,
    startup: Option<Startup>,
    /// The Turn on Mail step over the Settings page, while it is open.
    consent: Option<consent::Consent>,
    /// The "Search settings" field above the navigation.
    settings_search: Entity<InputState>,
    working_form: Option<working_hours::WorkingForm>,
    client_form: settings::ClientForm,
    /// First launch: Google access is shown in setup mode and the rail's apps are locked until an
    /// account exists (`app/setup.rs`).
    setup: bool,
    pub(crate) mail: MailState,
    demo: bool,
    snapshot: Arc<Snapshot>,
    syncing: bool,
    sign_in: SignInState,
    store_error: Option<String>,
    handle: Handle,
    date: NaiveDate,
    horizontal_fraction: f32,
    /// Window width at the last render, for what must know how many day columns fit.
    viewport_width: f32,
    view: GridView,
    /// Days the week view shows (2 to 7) and the day view (1 to 5); set from the popover at the
    /// right end of the day header row. Not saved: each start shows seven and one.
    week_days: i64,
    day_view_days: i64,
    day_count_open: bool,
    day_count_input: Option<Entity<InputState>>,
    /// The last request was outside the limits, so the popover stresses its hint.
    zone_menu: Option<zones::ZoneMenu>,
    hover_slot: Option<(i64, u32)>,
    multi_selected: Vec<String>,
    delete_confirm: Option<CalendarEvent>,
    pending_calendar_colors: Vec<colors::PendingCalendarColor>,
    help_menu_open: bool,
    /// The view dropdown (Day, Week, Month) under the top bar's view button.
    view_menu_open: bool,
    /// The sidebar is folded away (Ctrl+\ or its hide button); the content takes the width.
    sidebar_hidden: bool,
    /// Accounts whose calendar list is folded in the sidebar.
    collapsed_accounts: std::collections::HashSet<String>,
    shortcuts_open: bool,
    /// The command bar's search field, while the bar is open.
    command_bar: Option<Entity<InputState>>,
    /// The highlighted row of the command list; Enter runs it.
    command_index: usize,
    /// Wheel pixels in the month view that have not yet added up to a week.
    month_scroll: f32,
    /// The date last picked in the month view; leaving the view goes back to it.
    month_anchor: Option<NaiveDate>,
    /// The "···" menu of a sidebar calendar: its key and where it opened.
    calendar_menu: Option<(String, Point<Pixels>)>,
    /// The swatches under the Color row of the calendar menu are open.
    calendar_menu_colors: bool,
    /// The docked calendar events panel (`upcoming.rs`), while a calendar's row has opened it.
    upcoming_panel: Option<upcoming::UpcomingPanel>,
    /// Where the event form sits (`form_place.rs`): its dock side, a header drag in progress, the
    /// corner it was drawn at and the bounds of its event block from the last frame.
    form_dock: Option<form_place::Side>,
    form_drag: Option<form_place::FormDrag>,
    form_anim: Option<form_place::FormAnim>,
    form_origin: std::cell::Cell<(f32, f32)>,
    form_height: std::rc::Rc<std::cell::Cell<f32>>,
    event_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The right-click menu of an event, with the pointer position it opened at.
    event_menu: Option<details::EventMenu>,
    timezone: Tz,
    selected: Option<CalendarEvent>,
    sheet: Option<EventSheet>,
    gesture: Option<Gesture>,
    /// Writes sent and not finished; see `writes.rs`.
    writes: Vec<InFlight>,
    /// Why the last write without an open form did not finish.
    write_notice: Option<String>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    hidden_calendars: std::collections::HashSet<String>,
    pub agenda_only: bool,
    /// The flyout has been the active window once; only then does losing focus close it, so a
    /// flyout that Windows never activated is not removed before it is seen.
    agenda_was_active: bool,
}

impl Shell {
    /// Opens Settings on `page`; a search typed on an earlier visit is cleared.
    pub fn open_settings(&mut self, page: &str, window: &mut Window, context: &mut Context<Self>) {
        if !self.settings_open {
            self.settings_search.update(context, |state, context| {
                state.set_value(String::new(), window, context)
            });
        }
        self.settings_open = true;
        self.select_settings_section(page, window, context);
    }

    /// Ctrl+, and the rail's Settings item: opens Settings, or leaves the open page as it is.
    pub(super) fn show_settings(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.settings_open {
            self.open_settings("general", window, context);
        }
    }

    /// An event of the tray flyout: the Calendar, out of Settings, with the event selected.
    pub fn open_event(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        self.switch_module(Module::Calendar, context);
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
        // The canvas opens the grid at 6 AM, its label half under the all-day row.
        scroll.set_offset(point(px(0.0), px(-6.0 * HOUR)));
        context
            .observe_in(&model, window, |app, model, window, context| {
                let finished = model.update(context, |model, _| {
                    std::mem::take(&mut model.finished_writes)
                });
                let finished_colors = model.update(context, |model, _| {
                    std::mem::take(&mut model.finished_calendar_colors)
                });
                let mail_events =
                    model.update(context, |model, _| std::mem::take(&mut model.mail_events));
                let consent_updates = model.update(context, |model, _| {
                    std::mem::take(&mut model.consent_updates)
                });
                app.copy_model(model.read(context));
                app.handle_mail_events(mail_events, context);
                app.handle_consent_updates(consent_updates, context);
                for result in finished {
                    app.finish_write(result, context);
                }
                for result in finished_colors {
                    app.finish_calendar_color(result, context);
                }
                app.settle_writes();
                app.settle_startup(window, context);
                context.notify();
            })
            .detach();
        context
            .observe_window_activation(window, |app, window, context| {
                if app.agenda_only {
                    if window.is_window_active() {
                        app.agenda_was_active = true;
                    } else if app.agenda_was_active && !app.demo {
                        // The demo flyout stays open so it can be captured for review.
                        window.remove_window();
                    }
                } else if window.is_window_active() {
                    app.handle.sync_now();
                } else if app.floating_open() {
                    // A dropdown does not outlive the window's focus.
                    app.dismiss_floating(window, context);
                }
            })
            .detach();
        let client_form = settings::ClientForm::new(window, context);
        let settings_search =
            context.new(|context| InputState::new(window, context).placeholder("Search settings"));
        context
            .observe(&settings_search, |_, _, context| context.notify())
            .detach();
        let mail = MailState::new(window, context, handle.clone());

        let mut app = Self {
            module: Module::Calendar,
            preferences,
            settings_open: false,
            settings_section: "general".into(),
            snapshot_loaded: false,
            startup: None,
            consent: None,
            settings_search,
            working_form: None,
            client_form,
            setup: false,
            mail,
            demo: false,
            snapshot: Arc::default(),
            syncing: false,
            sign_in: SignInState::Idle,
            store_error: None,
            handle,
            date,
            horizontal_fraction: 0.0,
            viewport_width: 1280.0,
            view: GridView::Week,
            week_days: 7,
            day_view_days: 1,
            day_count_open: false,
            day_count_input: None,
            zone_menu: None,
            hover_slot: None,
            multi_selected: Vec::new(),
            delete_confirm: None,
            pending_calendar_colors: Vec::new(),
            help_menu_open: false,
            view_menu_open: false,
            sidebar_hidden: false,
            collapsed_accounts: Default::default(),
            shortcuts_open: false,
            command_bar: None,
            command_index: 0,
            month_scroll: 0.0,
            month_anchor: None,
            calendar_menu: None,
            calendar_menu_colors: false,
            upcoming_panel: None,
            form_dock: None,
            form_drag: None,
            form_anim: None,
            form_origin: Default::default(),
            form_height: Default::default(),
            event_anchor: Default::default(),
            event_menu: None,
            timezone,
            selected: None,
            sheet: None,
            gesture: None,
            writes: Vec::new(),
            write_notice: None,
            scroll,
            focus,
            hidden_calendars: Default::default(),
            agenda_only,
            agenda_was_active: false,
        };
        app.copy_model(model.read(context));
        if !agenda_only {
            app.start_clock(window, context);
        }

        app
    }

    /// Re-renders once a minute so the now-line, the past hatch and today's marks follow the
    /// clock. The task belongs to the window: when it closes to the tray the view is dropped, the
    /// next update fails and the loop ends, so nothing ticks while only the tray runs.
    fn start_clock(&self, window: &Window, context: &mut Context<Self>) {
        context
            .spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(CLOCK_TICK).await;
                    if this.update(cx, |_, context| context.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
    }

    /// Applies the command-line request after the window exists.
    pub fn launch(&mut self, launch: &Launch, window: &mut Window, context: &mut Context<Self>) {
        self.demo = launch.demo;
        // Mail is frozen: only the demo screens may start in it.
        self.module = if launch.demo {
            launch.module
        } else {
            Module::Calendar
        };
        if launch.demo {
            self.mail.use_demo(Utc::now());
        }
        if launch.setup.is_some() {
            self.setup = true;
            self.open_settings("google", window, context);
        }
        // Without a real snapshot yet, whether setup is due and which draft to open wait for it.
        self.startup = Some(Startup {
            decide_setup: !launch.demo,
            setup_done: launch.demo || brief_platform::settings::Settings::load().first_run_done,
            draft: Self::requested_draft(launch),
        });
        self.settle_startup(window, context);
        if launch.demo
            && let Some(view) = launch.view.as_deref()
        {
            self.view = match view {
                "day" => GridView::Day,
                "month" => GridView::Month,
                _ => GridView::Week,
            };
        }
        if let Some(page) = &launch.settings {
            self.open_settings(page, window, context);
        }
        if launch.demo
            && let Some(stage) = &launch.consent
        {
            self.open_settings("google", window, context);
            self.open_demo_consent(stage, window, context);
        }
        if launch.demo {
            if launch.mail_personal {
                self.mail.scope = brief_mail::Scope::Inbox {
                    account_id: crate::demo::PERSONAL.into(),
                };
            }
            if launch.mail_three_pane {
                self.preferences.mail_layout = preferences::MailLayout::ThreePane;
            }
            if launch.mail_search {
                self.open_search(window, context);
            }
            // The design's Team events calendar starts switched off.
            self.hidden_calendars
                .insert(format!("{}/team", crate::demo::WORK));
            self.launch_calendar_states(launch, window, context);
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
        if launch.demo && launch.mail_more && self.mail.selected.is_some() {
            self.mail.more_open = true;
        }
        if launch.demo && launch.mail_compose {
            self.open_compose(None, window, context);
        }
        context.notify();
    }

    fn requested_draft(launch: &Launch) -> Option<DraftRequest> {
        if launch.new_event {
            Some(DraftRequest::Event)
        } else if launch.new_message {
            Some(DraftRequest::Message)
        } else {
            None
        }
    }

    /// Applies what waited for the first real snapshot: the setup decision, then the draft the
    /// tray menu asked for (not while the rail is locked, where nothing could be saved).
    fn settle_startup(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.snapshot_loaded {
            return;
        }
        let Some(startup) = self.startup.take() else {
            return;
        };
        if startup.decide_setup && !startup.setup_done && self.snapshot.accounts.is_empty() {
            self.setup = true;
            self.open_settings("google", window, context);
        }
        if self.setup_locked() {
            return;
        }
        match startup.draft {
            Some(DraftRequest::Event) => self.open_new_event(window, context),
            Some(DraftRequest::Message) => {
                self.switch_module(Module::Mail, context);
                self.open_compose(None, window, context);
            }
            None => (),
        }
    }

    /// The tray flyout in the demo shows the sample inbox too.
    /// Demo only: the flyout's sample mail, and it no longer closes on focus loss.
    pub fn use_demo_mail(&mut self) {
        self.demo = true;
        self.mail.use_demo(Utc::now());
    }

    /// New event from the tray flyout: the calendar with a fresh draft open.
    pub fn open_new_event(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.switch_module(Module::Calendar, context);
        self.new_event(window, context);
    }

    /// A request from a later UI process: the Settings page, Mail or one message it names. Leaves
    /// everything else as the user has it.
    pub fn apply_forwarded(
        &mut self,
        launch: &Launch,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if let Some(page) = &launch.settings {
            self.open_settings(page, window, context);
        }
        if let Some(key) = &launch.mail_message {
            self.mail.pending_open = Some(key.clone());
            self.mail.open_pending();
        }
        if let Some(draft) = Self::requested_draft(launch) {
            self.startup.get_or_insert_with(Startup::default).draft = Some(draft);
            self.settle_startup(window, context);
        }
        context.notify();
    }

    fn copy_model(&mut self, model: &Model) {
        self.snapshot_loaded = model.snapshot_loaded;
        self.snapshot = model.snapshot.clone();
        if let Some(zone) = self.snapshot.zone {
            self.timezone = zone;
        }
        self.syncing = model.syncing;
        self.sign_in = model.sign_in.clone();
        self.store_error = model.error.clone();
        self.mail.snapshot_changed(&self.snapshot);
        if self.snapshot_loaded {
            self.settings_section = settings::section_after_removal(
                &self.settings_section,
                self.snapshot
                    .accounts
                    .iter()
                    .map(|account| account.account_id.as_str()),
            );
        }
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
        // Mail is frozen, and nothing opens before an account exists.
        if module == Module::Mail || self.setup_locked() {
            return;
        }
        if self.settings_open {
            self.close_settings();
            context.notify();
        }
        if self.module != module {
            self.module = module;
            let remembered = match module {
                Module::Calendar => preferences::StartModule::Calendar,
                Module::Mail => preferences::StartModule::Mail,
            };
            if self.preferences.last_module != remembered && !self.demo {
                self.preferences.last_module = remembered;
                self.preferences.save();
            }
            self.selected = None;
            self.sheet = None;
            self.event_menu = None;
            self.reset_overlays();
            tracing::info!(action = "module_switched", module = module.label());
            context.notify();
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod chrome_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod mail_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod panel_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod polish_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod review_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod sheet_tests;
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
