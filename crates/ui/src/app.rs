//! The window's root view. It owns the shell (Settings dialog, first-launch setup) and the calendar
//! state; each `app/` file renders one part of it.
//!
//! Layout: no title bar; the sidebar, then the content column whose 50 px header carries the
//! calendar's controls and the window controls.

mod accounts;
mod agenda;
pub use agenda::flyout_height_for;
mod calendar_page;
mod chrome;
mod colors;
mod commands;
mod controls;
mod delete_confirm;
mod details;
mod event_sheet;
mod form_place;
mod form_time;
mod gestures;
mod navigation;
mod notices;
mod overlays;
mod preferences;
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

use crate::service::{Handle, Model, SignInState, Snapshot, snapshot::CalendarView};
use crate::theme::p;
use brief_calendar::CalendarEvent;
use brief_calendar::layout::range_layout;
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
    /// Open Settings on this page (`general`, `google`, `accounts`, …).
    pub settings: Option<String>,
    /// Demo only: open Google access in setup mode, as the first launch does. The step follows
    /// the demo's accounts and sign-in state.
    pub setup: Option<String>,
    /// Demo only: open the calendar in this view (`day`, `week` or `month`).
    pub view: Option<String>,
    /// The tray menu's New event: the calendar with a fresh draft open.
    pub new_event: bool,
    pub demo: bool,
    /// Demo only: the Work account's sign-in was rejected.
    pub reconnect: bool,
    /// Demo only: no account is connected yet.
    pub empty: bool,
    /// Demo only, with `--agenda`: nothing left today, tomorrow has events.
    pub quiet: bool,
    /// Demo only, with `--agenda`: no account is signed in (the flyout offers Connect Google).
    pub signed_out: bool,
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
}

/// Decisions that need the first real snapshot: before it the shell only has the empty start
/// value, which would show "Connect a Google account" or the setup page to someone who is already
/// set up.
#[derive(Default)]
struct Startup {
    /// Start setup when no account exists and it was not finished before.
    decide_setup: bool,
    setup_done: bool,
    /// The tray menu's New event: open a fresh draft.
    new_event: bool,
}

pub struct Shell {
    preferences: Preferences,
    settings_open: bool,
    settings_section: String,
    /// A snapshot read from the cache has arrived.
    snapshot_loaded: bool,
    startup: Option<Startup>,
    /// The "Search settings" field above the navigation.
    settings_search: Entity<InputState>,
    working_form: Option<working_hours::WorkingForm>,
    client_form: settings::ClientForm,
    /// First launch: Google access is shown in setup mode and the calendar is locked until an
    /// account exists (`app/setup.rs`).
    setup: bool,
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
    /// The colours shown for calendars that have no colour of their own in Brief, by calendar key;
    /// rebuilt with every snapshot (`colors::derived_calendar_colors`).
    derived_calendar_colors: std::collections::HashMap<String, u32>,
    /// Calendar key to (Google's colour, shown colour) for the calendars shown in another colour
    /// (`Shell::event_color`).
    shown_calendar_colors: std::collections::HashMap<String, (u32, u32)>,
    /// The decoded profile photo of each account that has one, by account id. The picture bytes are
    /// shared with the snapshot, so an unchanged photo (`Arc::ptr_eq`) keeps its `Image`.
    account_photos: std::collections::HashMap<String, (Arc<[u8]>, Arc<gpui::Image>)>,
    help_menu_open: bool,
    /// The bounds of the sidebar footer's "···" button from the last frame; its menu opens beside it.
    help_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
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

    /// Ctrl+, and the help menu's Settings item: opens Settings, or leaves the open page as it is.
    pub(super) fn show_settings(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if !self.settings_open {
            self.open_settings("general", window, context);
        }
    }

    /// An event of the tray flyout: the Calendar, out of Settings, with the event selected.
    pub fn open_event(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        self.show_calendar(context);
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
                app.copy_model(model.read(context));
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
                } else {
                    // A dropdown does not outlive the window's focus, nor does the place card.
                    if app.floating_open() {
                        app.dismiss_floating(window, context);
                    }
                    app.close_location_card(window, context);
                }
            })
            .detach();
        let client_form = settings::ClientForm::new(window, context);
        let settings_search =
            context.new(|context| InputState::new(window, context).placeholder("Search settings"));
        context
            .observe(&settings_search, |_, _, context| context.notify())
            .detach();

        let mut app = Self {
            preferences,
            settings_open: false,
            settings_section: "general".into(),
            snapshot_loaded: false,
            startup: None,
            settings_search,
            working_form: None,
            client_form,
            setup: false,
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
            derived_calendar_colors: Default::default(),
            shown_calendar_colors: Default::default(),
            account_photos: Default::default(),
            help_menu_open: false,
            help_anchor: Default::default(),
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
        if launch.setup.is_some() {
            self.setup = true;
            self.open_settings("google", window, context);
        }
        // Without a real snapshot yet, whether setup is due and which draft to open wait for it.
        self.startup = Some(Startup {
            decide_setup: !launch.demo,
            setup_done: launch.demo || brief_platform::settings::Settings::load().first_run_done,
            new_event: launch.new_event,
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
        if launch.demo {
            // The design's Team events calendar starts switched off.
            self.hidden_calendars
                .insert(format!("{}/team", crate::demo::WORK));
            self.launch_calendar_states(launch, window, context);
        }
        context.notify();
    }

    /// Applies what waited for the first real snapshot: the setup decision, then the draft the
    /// tray menu asked for (not while the calendar is locked, where nothing could be saved).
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
        if startup.new_event {
            self.open_new_event(window, context);
        }
    }

    /// Demo only: the flyout no longer closes on focus loss, so it can be captured.
    pub fn use_demo(&mut self) {
        self.demo = true;
    }

    /// New event from the tray flyout: the calendar with a fresh draft open.
    pub fn open_new_event(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.show_calendar(context);
        self.new_event(window, context);
    }

    /// A request from a later UI process: a Settings page or a new event. Leaves everything else as
    /// the user has it.
    pub fn apply_forwarded(
        &mut self,
        launch: &Launch,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if let Some(page) = &launch.settings {
            self.open_settings(page, window, context);
        }
        if launch.new_event {
            self.startup.get_or_insert_with(Startup::default).new_event = true;
            self.settle_startup(window, context);
        }
        context.notify();
    }

    fn copy_model(&mut self, model: &Model) {
        self.snapshot_loaded = model.snapshot_loaded;
        self.snapshot = model.snapshot.clone();
        self.refresh_derived_colors();
        self.refresh_account_photos();
        if let Some(zone) = self.snapshot.zone {
            self.timezone = zone;
        }
        self.syncing = model.syncing;
        self.sign_in = model.sign_in.clone();
        self.store_error = model.error.clone();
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

    /// Brings the calendar forward: closes the Settings dialog, unless setup still needs it.
    pub(crate) fn show_calendar(&mut self, context: &mut Context<Self>) {
        if self.setup_locked() {
            return;
        }
        if self.settings_open {
            self.close_settings(context);
            context.notify();
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod chrome_tests;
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
