//! The Settings page: the settings menu in the sidebar and one section of grouped cards in the
//! content column, inside the main window next to the rail. Accounts and Google access live in
//! `accounts.rs`; the Turn on Mail consent step is `consent.rs`.

use super::preferences::{ClockFormat, MailDensity, MailLayout, ThemeChoice};
use super::*;
use crate::theme::{CONTROL_HEIGHT, RADIUS_MD, SEARCH_HEIGHT};
use crate::widgets::{
    PillTone, Tone, banner, disabled_because, ghost_button, icon, kbd, micro_label, muted_text,
    pill, segment, segmented, setting_group, setting_row, switch, tip,
};
use brief_platform::{
    settings::Settings,
    vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, Vault},
};
use std::rc::Rc;

/// Sending stays off until the 1a checklist passes: a build flag, not a user setting.
pub(crate) const SENDING_ENABLED: bool = false;

/// Width of the column of cards in the content area.
const PAGE_WIDTH: f32 = 640.0;
/// The Settings dialog: at most 900 x 620, 24 px from the window edges, nav 230 px.
const DIALOG_WIDTH: f32 = 900.0;
const DIALOG_HEIGHT: f32 = 620.0;
const DIALOG_NAV_WIDTH: f32 = 230.0;
const DIALOG_MARGIN: f32 = 24.0;

/// Menu entries before the account pages: a heading, or a page as `(id, label, icon, search
/// words)`.
enum Entry {
    Heading(&'static str),
    Page(&'static str, &'static str, &'static str, &'static str),
}

const ENTRIES: [Entry; 11] = [
    Entry::Heading("App"),
    Entry::Page(
        "general",
        "General",
        "icons/settings.svg",
        "appearance theme dark light time format 12-hour 24-hour zone apps open on start shortcuts keyboard",
    ),
    Entry::Page(
        "notifications",
        "Notifications",
        "icons/bell.svg",
        "toast reminder event mail alert",
    ),
    Entry::Page(
        "tray",
        "Tray and startup",
        "icons/monitor.svg",
        "start with windows autostart keep running close background sync flyout",
    ),
    Entry::Heading("Calendar"),
    Entry::Page(
        "calendar-view",
        "Calendar view",
        "icons/calendar.svg",
        "week start monday sunday navigation keys",
    ),
    Entry::Page(
        "working-hours",
        "Working hours",
        "icons/clock.svg",
        "schedule hours marker",
    ),
    Entry::Heading("Mail"),
    Entry::Page(
        "mail",
        "Reading and writing",
        "icons/mail.svg",
        "reading layout density compact comfortable mark read shortcuts",
    ),
    Entry::Page(
        "privacy",
        "Privacy and storage",
        "icons/shield-check.svg",
        "remote images network encryption data folder logs cache",
    ),
    Entry::Heading("Accounts"),
];

/// Prefix of the section id of one account's page: `account:<account_id>`.
pub(super) const ACCOUNT_PAGE: &str = "account:";

/// Whether `section` names a page the Settings page can show.
fn known_section(section: &str) -> bool {
    section.starts_with(ACCOUNT_PAGE)
        || matches!(section, "accounts" | "google" | "google-guide")
        || ENTRIES
            .iter()
            .any(|entry| matches!(entry, Entry::Page(id, ..) if *id == section))
}

/// The section to show once an account may have been removed: its page stays while the account
/// exists, otherwise the first remaining account, otherwise the empty Accounts page.
pub(super) fn section_after_removal<'a>(
    section: &str,
    mut account_ids: impl Iterator<Item = &'a str> + Clone,
) -> String {
    let Some(removed) = section.strip_prefix(ACCOUNT_PAGE) else {
        return section.to_owned();
    };
    if account_ids.clone().any(|account_id| account_id == removed) {
        return section.to_owned();
    }

    account_ids.next().map_or_else(
        || "accounts".to_owned(),
        |first| format!("{ACCOUNT_PAGE}{first}"),
    )
}

/// The header's title and one-line description of a section; `email` names an account page.
pub(super) fn section_heading(section: &str, email: Option<&str>) -> (String, &'static str) {
    let (title, meta) = match section {
        "notifications" => (
            "Notifications",
            "Windows notifications for Calendar and Mail",
        ),
        "tray" => ("Tray and startup", "How Brief runs in the background"),
        "calendar-view" => ("Calendar view", "Week, day and month layout"),
        "working-hours" => (
            "Working hours",
            "Marked in the time gutter of day and week views",
        ),
        "mail" => ("Reading and writing", "Mail layout and composing"),
        "privacy" => (
            "Privacy and storage",
            "What Mail loads and keeps on this PC",
        ),
        "accounts" => ("Google accounts", "No account is connected yet"),
        "google" => ("Google access", "Your OAuth client and what Brief may use"),
        "google-guide" => ("Set up your Google client", "About 5 minutes, done once"),
        other if other.starts_with(ACCOUNT_PAGE) => {
            return (
                email.unwrap_or("Google account").to_owned(),
                "Google account",
            );
        }
        _ => ("General", "Appearance, time and apps"),
    };

    (title.to_owned(), meta)
}

/// Inputs of the Google access page.
pub(super) struct ClientForm {
    pub(super) client_id: Entity<InputState>,
    pub(super) client_secret: Entity<InputState>,
    /// The last Save: `Ok` with a note, or why it failed.
    pub(super) status: Option<Result<String, String>>,
    pub(super) secret_saved: bool,
    /// A save is running on a background thread.
    pub(super) saving: bool,
}

impl ClientForm {
    pub(super) fn new(window: &mut Window, context: &mut Context<Shell>) -> Self {
        let client_id = context.new(|context| {
            InputState::new(window, context).placeholder("123456-abc.apps.googleusercontent.com")
        });
        let client_secret = context.new(|context| {
            InputState::new(window, context)
                .placeholder("Client secret")
                .masked(true)
        });

        Self {
            client_id,
            client_secret,
            status: None,
            secret_saved: false,
            saving: false,
        }
    }
}

impl Shell {
    /// Opens a settings page. The working-hours and Google inputs exist only while shown.
    pub(super) fn select_settings_section(
        &mut self,
        section: &str,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let section = if !known_section(section) {
            "general".to_owned()
        } else if section == "accounts" {
            // The list page of earlier builds: land on the first account, or the empty page.
            self.snapshot
                .accounts
                .first()
                .map(|account| format!("{ACCOUNT_PAGE}{}", account.account_id))
                .unwrap_or_else(|| "accounts".to_owned())
        } else {
            section.to_owned()
        };
        // Choosing the page that is already open keeps what was typed on it.
        if self.settings_open
            && section == self.settings_section
            && (section != "working-hours" || self.working_form.is_some())
        {
            return context.notify();
        }
        self.working_form =
            (section == "working-hours").then(|| self.new_working_form(window, context));
        // Coming back from the setup guide keeps what was typed; any other way in starts from
        // what is saved.
        if section == "google"
            && !matches!(self.settings_section.as_str(), "google" | "google-guide")
        {
            self.reload_client_form(window, context);
        }
        self.settings_section = section;
        context.notify();
    }

    /// Fills the id from `settings.json` and notes whether a secret is stored. The file and the
    /// credential vault are read on a background thread, never on the UI thread.
    fn reload_client_form(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.client_form.status = None;
        context
            .spawn_in(window, async move |this, cx| {
                let (client_id, secret_saved) = cx
                    .background_executor()
                    .spawn(async {
                        (
                            Settings::load().google_client_id,
                            Vault::new(CLIENT_SERVICE)
                                .load_text(CLIENT_SECRET_KEY)
                                .ok()
                                .flatten()
                                .is_some(),
                        )
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, context| {
                    app.client_form.client_id.update(context, |state, context| {
                        state.set_value(client_id, window, context)
                    });
                    app.client_form
                        .client_secret
                        .update(context, |state, context| {
                            state.set_value(String::new(), window, context)
                        });
                    app.client_form.secret_saved = secret_saved;
                    context.notify();
                });
            })
            .detach();
    }

    /// Leaves the Settings page and releases the page inputs.
    pub(super) fn close_settings(&mut self) {
        self.settings_open = false;
        // Leaving for Calendar with an account ends setup for good.
        if !self.snapshot.accounts.is_empty() {
            self.finish_setup();
        }
        self.settings_section = "general".into();
        self.working_form = None;
    }

    /// Re-aligns the shown week to the new first day, then remembers the choice.
    pub(super) fn set_week_start(&mut self, sunday_first: bool, context: &mut Context<Self>) {
        if self.preferences.sunday_first == sunday_first {
            return;
        }
        self.preferences.sunday_first = sunday_first;
        if self.view == GridView::Week {
            self.date = week_start(self.date, sunday_first);
        }
        self.horizontal_fraction = 0.0;
        self.preferences.save();
        context.notify();
    }

    pub(super) fn save_preferences(
        &mut self,
        context: &mut Context<Self>,
        change: impl FnOnce(&mut Preferences),
    ) {
        let autostart = self.preferences.start_with_windows;
        change(&mut self.preferences);
        self.preferences.save();
        // The Run entry belongs to the tray executable; the demo never touches the machine.
        if self.preferences.start_with_windows != autostart && !self.demo {
            crate::platform::tray_command(if self.preferences.start_with_windows {
                "--autostart=on"
            } else {
                "--autostart=off"
            });
        }
        context.notify();
    }

    /// A switch row that flips one boolean preference.
    #[allow(clippy::too_many_arguments)]
    fn preference_switch(
        &self,
        id: &'static str,
        title: &'static str,
        description: &'static str,
        value: bool,
        soon: bool,
        context: &mut Context<Self>,
        flip: fn(&mut Preferences),
    ) -> Div {
        let toggle = div()
            .id(id)
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(switch(value))
            .on_click(
                context.listener(move |app, _, _, context| app.save_preferences(context, flip)),
            );

        setting_row(
            title,
            description,
            div()
                .flex()
                .items_center()
                .gap_3()
                .when(soon, |element| {
                    element.child(pill(PillTone::Neutral, "Not active yet"))
                })
                .child(toggle),
        )
    }

    /// A segmented choice of two or three values; `pick` gets the index of the chosen one.
    fn choice(
        &self,
        id: &'static str,
        current: usize,
        labels: &'static [&'static str],
        context: &mut Context<Self>,
        pick: impl Fn(&mut Self, usize, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        let pick = Rc::new(pick);

        segmented().children(labels.iter().enumerate().map(|(index, label)| {
            let pick = pick.clone();
            let selector = format!("{id}-{index}");
            segment(
                SharedString::from(selector.clone()),
                *label,
                index == current,
            )
            .debug_selector(move || selector.clone())
            .on_click(context.listener(move |app, _, window, context| {
                pick(app, index, window, context);
                context.notify();
            }))
        }))
    }

    /// Shortcut keys drawn as one keycap each.
    fn keys(keys: &[&'static str]) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(keys.iter().map(|key| kbd(*key)))
    }

    fn page_general(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        let theme = match self.preferences.theme {
            ThemeChoice::System => 0,
            ThemeChoice::Light => 1,
            ThemeChoice::Dark => 2,
        };

        content
            .child(setting_group(
                "Appearance",
                None,
                [
                    setting_row(
                        "Theme",
                        "Follow Windows, or always use light or dark",
                        self.choice(
                            "theme",
                            theme,
                            &["System", "Light", "Dark"],
                            context,
                            |app, index, window, context| {
                                let choice =
                                    [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
                                        [index];
                                app.save_preferences(context, |preferences| {
                                    preferences.theme = choice
                                });
                                app.apply_theme(window, context);
                            },
                        ),
                    ),
                    setting_row(
                        "Time format",
                        "How times appear in Calendar, Mail and the tray",
                        self.choice(
                            "clock",
                            usize::from(self.preferences.clock == ClockFormat::Hours24),
                            &["12-hour", "24-hour"],
                            context,
                            |app, index, _, context| {
                                let clock = [ClockFormat::Hours12, ClockFormat::Hours24][index];
                                app.save_preferences(context, |preferences| {
                                    preferences.clock = clock
                                });
                            },
                        ),
                    ),
                    setting_row(
                        "Time zone",
                        "Detected from Windows",
                        muted_text(self.timezone.name()),
                    ),
                ],
            ))
            .child(setting_group(
                "Apps",
                None,
                [
                    setting_row(
                        "Open settings",
                        "From any screen",
                        Self::keys(&["Ctrl", ","]),
                    ),
                    setting_row(
                        "Keyboard shortcuts",
                        "Mail shortcuts are listed under Reading and writing",
                        ghost_button("shortcut-list-link", "Show all").on_click(context.listener(
                            |app, _, window, context| {
                                app.select_settings_section("mail", window, context)
                            },
                        )),
                    ),
                ],
            ))
    }

    fn page_notifications(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        content
            .child(setting_group(
                "Events",
                Some("Shown as Windows notifications, also while the app is closed to the tray.".into()),
                [self.preference_switch(
                    "pref-reminders",
                    "Event reminders",
                    "A toast 10 minutes before each timed event in the cache",
                    self.preferences.reminders,
                    false,
                    context,
                    |preferences| preferences.reminders = !preferences.reminders,
                )],
            ))
            .child(setting_group(
                "Mail",
                Some("Alerts only for new unread mail in Inbox. They show sender and subject.".into()),
                [self.preference_switch(
                    "pref-mail-toasts",
                    "New mail",
                    "A toast with sender and subject for each new Inbox message; clicking it opens the message",
                    self.preferences.mail_toasts,
                    false,
                    context,
                    |preferences| preferences.mail_toasts = !preferences.mail_toasts,
                )],
            ))
            .child(muted_text(
                "Toasts come from the tray process, so they work while the window is closed. New-mail toasts appear only while the window is closed, because the window itself syncs while it is open. Reminders use one lead time for every event; the reminder times set in Google Calendar are not read yet.",
            ))
    }

    fn page_tray(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        content
            .child(setting_group(
                "Startup",
                None,
                [
                    self.preference_switch(
                        "pref-autostart",
                        "Start with Windows",
                        "Launch the app when you sign in. The window stays closed until you open it",
                        self.preferences.start_with_windows,
                        false,
                        context,
                        |preferences| {
                            preferences.start_with_windows = !preferences.start_with_windows
                        },
                    ),
                    self.preference_switch(
                        "pref-close-to-tray",
                        "Keep running in the tray",
                        "Closing the window keeps reminders and mail alerts on",
                        self.preferences.close_to_tray,
                        false,
                        context,
                        |preferences| preferences.close_to_tray = !preferences.close_to_tray,
                    ),
                ],
            ))
            .child(setting_group(
                "Tray icon",
                None,
                [self.preference_switch(
                    "pref-tray-all-day",
                    "All-day events in the tray list",
                    "Show all-day events in the list that opens from the tray icon",
                    self.preferences.tray_all_day,
                    false,
                    context,
                    |preferences| preferences.tray_all_day = !preferences.tray_all_day,
                )],
            ))
            .child(setting_group(
                "Background sync",
                Some("While the tray runs alone it fetches changes by polling.".into()),
                [
                    setting_row(
                        "Calendar while idle in the tray",
                        "How often changes are fetched from Google Calendar",
                        muted_text("About every 5 minutes"),
                    ),
                    setting_row(
                        "Mail while idle in the tray",
                        "How often new mail is checked",
                        muted_text("About every 5 minutes"),
                    ),
                ],
            ))
    }

    fn page_calendar_view(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row =
            |title: &'static str, keys: &[&'static str]| setting_row(title, "", Self::keys(keys));

        content
            .child(setting_group(
                "Layout",
                None,
                [setting_row(
                    "Start week on",
                    "First day in every calendar view",
                    self.choice(
                        "week-start",
                        usize::from(self.preferences.sunday_first),
                        &["Monday", "Sunday"],
                        context,
                        |app, index, _, context| app.set_week_start(index == 1, context),
                    ),
                )],
            ))
            .child(setting_group(
                "Navigation",
                None,
                [
                    row("Go to today", &["T"]),
                    row("Day, week, month", &["D", "W", "M"]),
                    row("New event", &["N"]),
                ],
            ))
    }

    fn page_mail(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        let shortcuts = [
            ("j / k", "Next / previous message"),
            ("e", "Archive"),
            ("#", "Move to Trash"),
            ("u", "Mark as unread"),
            ("s", "Star"),
            ("r / a / f", "Reply / reply all / forward"),
            ("c", "New message"),
            ("/", "Search"),
        ];

        content
            .when(!SENDING_ENABLED, |element| {
                element.child(div().mb(px(20.0)).child(banner(
                    Tone::Warning,
                    "icons/lock.svg",
                    "Sending and saving drafts are turned off in this build until the first release checks pass.",
                )))
            })
            .child(setting_group(
                "Reading",
                None,
                [
                    setting_row(
                        "Reading layout",
                        "Focused opens a message over the list",
                        self.choice(
                            "mail-layout",
                            usize::from(self.preferences.mail_layout == MailLayout::ThreePane),
                            &["Focused", "Three-pane"],
                            context,
                            |app, index, _, context| {
                                app.set_mail_layout(
                                    [MailLayout::Focused, MailLayout::ThreePane][index],
                                    context,
                                )
                            },
                        ),
                    ),
                    setting_row(
                        "List density",
                        "Comfortable adds a snippet line",
                        self.choice(
                            "mail-density",
                            usize::from(self.preferences.mail_density == MailDensity::Comfortable),
                            &["Compact", "Comfortable"],
                            context,
                            |app, index, _, context| {
                                let density = [MailDensity::Compact, MailDensity::Comfortable][index];
                                app.save_preferences(context, |preferences| {
                                    preferences.mail_density = density
                                });
                            },
                        ),
                    ),
                    self.preference_switch(
                        "pref-mark-read",
                        "Mark as read when opened",
                        "Opening a message marks it read. Not synced to Gmail yet, so real mail stays unread",
                        self.preferences.mark_read_on_open,
                        true,
                        context,
                        |preferences| preferences.mark_read_on_open = !preferences.mark_read_on_open,
                    ),
                ],
            ))
            .child(setting_group(
                "Keyboard shortcuts",
                None,
                shortcuts.into_iter().map(|(keys, label)| {
                    setting_row(label, "", div().flex().child(kbd(keys)))
                }),
            ))
    }

    fn page_privacy(&self, content: Stateful<Div>) -> Stateful<Div> {
        let folder = brief_platform::paths::data_directory()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "No data folder: LOCALAPPDATA is not set".into());

        content
            .child(setting_group(
                "Privacy",
                None,
                [
                    setting_row(
                        "Load remote images",
                        "Always blocked, so senders cannot see when you open mail. Mail never fetches sender icons either",
                        pill(PillTone::Ok, "Always on"),
                    ),
                    setting_row(
                        "Network",
                        "Brief only contacts Google. No analytics, no remote logging",
                        pill(PillTone::Neutral, "Google only"),
                    ),
                ],
            ))
            .child(setting_group(
                "Storage on this PC",
                None,
                [
                    setting_row(
                        "Database encryption",
                        if self.snapshot.cache_encrypted {
                            "SQLCipher, with a key protected by Windows DPAPI. The cache file cannot be read without your Windows account"
                        } else {
                            "This build keeps the cache as a plain SQLite file. Builds with the sqlcipher feature encrypt it with a key protected by Windows DPAPI"
                        },
                        if self.snapshot.cache_encrypted {
                            pill(PillTone::Ok, "On")
                        } else {
                            pill(PillTone::Neutral, "Not active in this build")
                        },
                    ),
                    setting_row(
                        "Cache size limit",
                        "How much mail Brief keeps on this PC",
                        disabled_because(
                            crate::widgets::button("cache-limit", "No limit"),
                            "Not available yet: the cache has no size limit",
                        ),
                    ),
                    setting_row("Data folder", folder, div()),
                    setting_row(
                        "Logs",
                        "Logs hold identifiers and outcomes only: never tokens, event content or message text.",
                        div(),
                    ),
                ],
            ))
    }

    /// One menu row: the leading mark, the label and an optional trailing mark.
    fn menu_row(
        id: SharedString,
        label: SharedString,
        leading: AnyElement,
        trailing: Option<AnyElement>,
        selected: bool,
    ) -> Stateful<Div> {
        let palette = p();
        let selector = format!("settings-page-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .h(px(CONTROL_HEIGHT))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(RADIUS_MD))
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .when(selected, |element| {
                element.bg(rgb(palette.sidebar_selected))
            })
            .when(!selected, |element| {
                element.hover(|style| style.bg(rgb(palette.sidebar_hover)))
            })
            .child(leading)
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(trailing)
    }

    fn menu_heading(text: &'static str) -> Div {
        div()
            .h(px(26.0))
            .mt(px(6.0))
            .pl(px(8.0))
            .flex()
            .items_center()
            .child(micro_label(text))
    }

    /// The "Search settings" field: filters the menu by page name and the words on the page.
    fn settings_search_field(&self) -> Div {
        let palette = p();

        div().px(px(12.0)).pt(px(10.0)).pb(px(4.0)).child(
            div()
                .h(px(SEARCH_HEIGHT))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .rounded(px(crate::theme::RADIUS_LG))
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.surface))
                .text_size(px(13.0))
                .child(icon("icons/search.svg", 14.0, palette.muted))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&self.settings_search).appearance(false)),
                ),
        )
    }

    /// The Settings sidebar (224 px): search, the App, Calendar and Mail pages, then the accounts
    /// with their colour dot and a mark when one needs signing in, Google access and a plus to add
    /// an account.
    pub(super) fn settings_sidebar(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let section = self.settings_section.as_str();
        let configured = self.snapshot.configured;
        let query = self
            .settings_search
            .read(context)
            .value()
            .trim()
            .to_lowercase();
        let matches = |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
        let page_icon = |path: &'static str, selected: bool| {
            icon(
                path,
                15.0,
                if selected {
                    palette.foreground
                } else {
                    palette.muted
                },
            )
            .into_any_element()
        };
        // A heading shows when its section has a page to show.
        let mut elements: Vec<AnyElement> = Vec::new();
        let mut pending_heading: Option<&'static str> = None;
        for entry in &ENTRIES {
            match entry {
                Entry::Heading(text) => pending_heading = Some(text),
                Entry::Page(id, label, icon_path, words) => {
                    if !(matches(label) || matches(words)) {
                        continue;
                    }
                    if let Some(heading) = pending_heading.take() {
                        elements.push(Self::menu_heading(heading).into_any_element());
                    }
                    let selected = section == *id;
                    let id = *id;
                    elements.push(
                        Self::menu_row(
                            id.into(),
                            (*label).into(),
                            page_icon(icon_path, selected),
                            None,
                            selected,
                        )
                        .on_click(context.listener(move |app, _, window, context| {
                            app.select_settings_section(id, window, context)
                        }))
                        .into_any_element(),
                    );
                }
            }
        }
        let accounts: Vec<AnyElement> = self
            .snapshot
            .accounts
            .iter()
            .filter(|account| matches(&account.email))
            .map(|account| {
                let page = format!("{ACCOUNT_PAGE}{}", account.account_id);
                let selected = section == page;
                let dot = div()
                    .size(px(10.0))
                    .flex_shrink_0()
                    .rounded(px(3.0))
                    .bg(rgb(account.color()))
                    .into_any_element();
                let warning = account.needs_reconnect().then(|| {
                    tip(
                        div().id(SharedString::from(format!("needs-sign-in-{page}"))),
                        "Needs sign-in",
                    )
                    .child(icon("icons/triangle-alert.svg", 13.0, palette.destructive))
                    .into_any_element()
                });
                let target = page.clone();
                Self::menu_row(
                    page.into(),
                    account.email.clone().into(),
                    dot,
                    warning,
                    selected,
                )
                .on_click(context.listener(move |app, _, window, context| {
                    app.select_settings_section(&target, window, context)
                }))
                .into_any_element()
            })
            .collect();
        let show_accounts = query.is_empty() || !accounts.is_empty() || matches("google access");
        let show_access = matches("google access oauth client");
        let nothing_matches =
            !query.is_empty() && elements.is_empty() && accounts.is_empty() && !show_access;

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.settings_search_field())
            .child(
                div()
                    .id("settings-menu")
                    .debug_selector(|| "settings-menu".into())
                    .flex_1()
                    .min_h_0()
                    .px(px(10.0))
                    .pb(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .overflow_y_scroll()
                    .children(elements)
                    .when(nothing_matches, |element| {
                        element.child(
                            div()
                                .id("settings-no-match")
                                .debug_selector(|| "settings-no-match".into())
                                .px(px(8.0))
                                .py(px(10.0))
                                .child(muted_text("No matching settings")),
                        )
                    })
                    .when(show_accounts && !nothing_matches, |element| {
                        element.child(
                            div()
                                .h(px(26.0))
                                .mt(px(6.0))
                                .pl(px(8.0))
                                .flex()
                                .items_center()
                                .child(div().flex_1().child(micro_label("Accounts")))
                                .child(
                                    crate::widgets::nav_button(
                                        "add-settings-account",
                                        "icons/plus.svg",
                                        13.0,
                                    )
                                    .size(px(22.0))
                                    .on_click(
                                        context.listener(move |app, _, window, context| {
                                            if configured || app.demo {
                                                if app.snapshot.accounts.is_empty() {
                                                    app.select_settings_section(
                                                        "accounts", window, context,
                                                    );
                                                }
                                                app.handle.connect();
                                                context.notify();
                                            } else {
                                                app.select_settings_section(
                                                    "google", window, context,
                                                );
                                            }
                                        }),
                                    ),
                                ),
                        )
                    })
                    .when(
                        self.snapshot.accounts.is_empty() && query.is_empty(),
                        |element| {
                            element.child(
                                div()
                                    .id("settings-no-accounts")
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .child(muted_text("No accounts yet")),
                            )
                        },
                    )
                    .children(accounts)
                    .when(show_access, |element| {
                        let selected = matches!(section, "google" | "google-guide");
                        element.child(
                            Self::menu_row(
                                "google".into(),
                                "Google access".into(),
                                page_icon("icons/key-round.svg", selected),
                                None,
                                selected,
                            )
                            .on_click(context.listener(
                                |app, _, window, context| {
                                    app.select_settings_section("google", window, context)
                                },
                            )),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(36.0))
                    .px(px(16.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(palette.border_subtle))
                    .text_size(px(11.5))
                    .text_color(rgb(palette.muted))
                    .child(concat!("Version ", env!("CARGO_PKG_VERSION"))),
            )
    }

    /// The header of the open section: its title and description; the setup guide adds Back.
    pub(super) fn settings_header(&self, context: &mut Context<Self>) -> super::modules::AppHeader {
        let email = self
            .settings_section
            .strip_prefix(ACCOUNT_PAGE)
            .and_then(|account_id| {
                self.snapshot
                    .accounts
                    .iter()
                    .find(|account| account.account_id == account_id)
            })
            .map(|account| account.email.as_str());
        let (title, meta) = section_heading(&self.settings_section, email);
        let meta = if self.setup && self.settings_section == "google" {
            "Connect Google to start using Brief"
        } else {
            meta
        };
        let controls = (self.settings_section == "google-guide")
            .then(|| {
                ghost_button("guide-back", "Back")
                    .debug_selector(|| "guide-back".into())
                    .on_click(context.listener(|app, _, window, context| {
                        app.select_settings_section("google", window, context)
                    }))
                    .into_any_element()
            })
            .into_iter()
            .collect();

        super::modules::AppHeader {
            leading: None,
            title,
            meta: Some(meta.to_owned()),
            controls,
            primary: None,
        }
    }

    /// Settings as a centred dialog over the open app: the section nav on the left, the open
    /// section's title bar and grouped cards on the right. Outside it the scrim closes the
    /// dialog, except while setup has nowhere else to go.
    pub(super) fn settings_dialog(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let viewport = window.viewport_size();
        let width = DIALOG_WIDTH.min(f32::from(viewport.width) - 2.0 * DIALOG_MARGIN);
        // Never into the header strip, which `modal_chrome` keeps usable above the dim layer.
        let height = DIALOG_HEIGHT
            .min(f32::from(viewport.height) - 2.0 * DIALOG_MARGIN.max(crate::theme::HEADER_HEIGHT));
        let locked = self.setup_locked();
        let header = self.settings_header(context);
        let card = div()
            .id("settings-dialog")
            .debug_selector(|| "settings-dialog".into())
            .w(px(width))
            .h(px(height))
            .flex()
            .overflow_hidden()
            .rounded(px(crate::theme::RADIUS_DIALOG))
            .bg(rgb(palette.background))
            .border_1()
            .border_color(rgb(palette.border))
            .shadow(crate::widgets::overlay_shadow())
            .text_color(rgb(palette.foreground))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .w(px(DIALOG_NAV_WIDTH))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .bg(rgb(palette.sidebar))
                    .border_r_1()
                    .border_color(rgb(palette.border))
                    .child(self.settings_sidebar(context)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(56.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .pl(px(20.0))
                            .pr(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(super::chrome::title_block(header.title, header.meta)),
                            )
                            .children(header.controls)
                            .when(!locked, |bar| {
                                bar.child(
                                    crate::widgets::nav_button(
                                        "close-settings",
                                        "icons/x.svg",
                                        16.0,
                                    )
                                    .debug_selector(|| "close-settings".into())
                                    .on_click(
                                        context.listener(|app, _, window, context| {
                                            app.leave_settings(window, context)
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(self.settings_content(context)),
            );

        Self::centered_dialog(
            "settings-dialog-layer",
            card,
            context,
            |app, window, context| app.leave_settings(window, context),
        )
    }

    /// The scrolling content of the open section: a centred 680 px column of grouped cards.
    pub(super) fn settings_content(&self, context: &mut Context<Self>) -> AnyElement {
        let column = div()
            .id("settings-page")
            .debug_selector(|| "settings-page".into())
            .w(px(PAGE_WIDTH))
            .max_w_full()
            .flex()
            .flex_col();
        let section = self.settings_section.clone();
        let column = match section.as_str() {
            "notifications" => self.page_notifications(column, context),
            "tray" => self.page_tray(column, context),
            "calendar-view" => self.page_calendar_view(column, context),
            "working-hours" => self.working_hours_section(column, context),
            "mail" => self.page_mail(column, context),
            "privacy" => self.page_privacy(column),
            "accounts" => self.no_account_page(column, context),
            "google" => self.google_section(column, context),
            "google-guide" => self.guide_section(column, context),
            other => match other.strip_prefix(ACCOUNT_PAGE) {
                Some(account_id) => self.account_page(account_id, column, context),
                None => self.page_general(column, context),
            },
        };

        div()
            .id("settings-content")
            .flex_1()
            .min_h_0()
            .px(px(16.0))
            .pt(px(8.0))
            .pb(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .overflow_y_scroll()
            .child(column)
            .into_any_element()
    }

    /// Applies the saved theme choice; `System` follows the window's current appearance.
    pub(super) fn apply_theme(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let dark = match self.preferences.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        crate::theme::apply(dark, context);
        context.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::{known_section, section_after_removal, section_heading};

    #[test]
    fn a_removed_accounts_page_moves_to_one_that_still_exists() {
        let accounts = ["a", "b"];
        assert_eq!(
            section_after_removal("account:b", accounts.into_iter()),
            "account:b"
        );
        assert_eq!(
            section_after_removal("account:gone", accounts.into_iter()),
            "account:a"
        );
        assert_eq!(
            section_after_removal("account:gone", std::iter::empty()),
            "accounts"
        );
        assert_eq!(section_after_removal("mail", std::iter::empty()), "mail");
    }

    #[test]
    fn account_google_and_guide_pages_are_known_and_others_are_not() {
        for section in [
            "general",
            "mail",
            "accounts",
            "google",
            "google-guide",
            "account:abc",
        ] {
            assert!(known_section(section), "{section}");
        }
        assert!(!known_section("billing") && !known_section(""));
    }

    #[test]
    fn every_section_has_a_title_and_a_one_line_description() {
        assert_eq!(
            section_heading("tray", None),
            (
                "Tray and startup".to_owned(),
                "How Brief runs in the background"
            )
        );
        assert_eq!(
            section_heading("account:a", Some("me@example.com")).0,
            "me@example.com"
        );
        assert_eq!(section_heading("unknown", None).0, "General");
        for section in [
            "general",
            "notifications",
            "tray",
            "calendar-view",
            "working-hours",
            "mail",
            "privacy",
            "accounts",
            "google",
            "google-guide",
        ] {
            let (title, meta) = section_heading(section, None);
            assert!(!title.is_empty() && !meta.is_empty() && !meta.contains('\n'));
        }
    }
}
