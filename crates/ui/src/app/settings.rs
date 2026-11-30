//! The Settings dialog: left navigation, right content. One dialog for both modules, drawn in the
//! Calendar settings layout. Accounts and Google access live in `accounts.rs`.

use super::preferences::{MailDensity, ThemeChoice};
use super::*;
use crate::widgets::{
    PillTone, Tone, banner, icon, isolate, kbd, muted_text, nav_button, pill, segment, segmented,
    setting_group, setting_row, switch,
};
use brief_platform::{
    settings::Settings,
    vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, Vault},
};

/// Sending stays off until the 1a checklist passes: a build flag, not a user setting.
pub(crate) const SENDING_ENABLED: bool = false;

/// Navigation entries before the account pages: a heading, or an `(id, label, icon)` page.
enum Entry {
    Heading(&'static str),
    Page(&'static str, &'static str, &'static str),
}

const ENTRIES: [Entry; 10] = [
    Entry::Page("general", "General", "icons/settings.svg"),
    Entry::Page("notifications", "Notifications", "icons/bell.svg"),
    Entry::Page("tray", "Tray and startup", "icons/power.svg"),
    Entry::Heading("Calendar"),
    Entry::Page("calendar-view", "Calendar view", "icons/calendar-days.svg"),
    Entry::Page("working-hours", "Working hours", "icons/clock.svg"),
    Entry::Heading("Mail"),
    Entry::Page("mail", "Reading and writing", "icons/mail.svg"),
    Entry::Page("privacy", "Privacy and storage", "icons/shield-check.svg"),
    Entry::Heading("Accounts"),
];

/// The dialog is the navigation (220) plus a readable content column (about 560 inside the
/// padding); it shrinks to fit a 960 x 600 window with a 24 px margin and never grows past this.
const DIALOG_MAX_WIDTH: f32 = 840.0;
const DIALOG_MAX_HEIGHT: f32 = 680.0;

/// Prefix of the section id of one account's page: `account:<account_id>`.
pub(super) const ACCOUNT_PAGE: &str = "account:";

/// Whether `section` names a page this dialog can show.
fn known_section(section: &str) -> bool {
    section.starts_with(ACCOUNT_PAGE)
        || matches!(section, "accounts" | "google" | "google-guide")
        || ENTRIES
            .iter()
            .any(|entry| matches!(entry, Entry::Page(id, _, _) if *id == section))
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

    /// Closes Settings and releases the page inputs.
    pub(super) fn close_settings(&mut self) {
        self.settings_open = false;
        self.settings_section = "general".into();
        self.working_form = None;
    }

    pub(super) fn choice(
        identifier: &'static str,
        label: &'static str,
        selected: bool,
    ) -> Stateful<Div> {
        segment(identifier, label, selected)
    }

    /// Re-aligns the shown week to the new first day, then remembers the choice.
    pub(super) fn set_week_start(&mut self, sunday_first: bool, context: &mut Context<Self>) {
        if self.preferences.sunday_first == sunday_first {
            return;
        }
        self.preferences.sunday_first = sunday_first;
        if !self.month_view {
            self.date = week_start(self.date, sunday_first);
        }
        self.horizontal_fraction = 0.0;
        self.preferences.save();
        context.notify();
    }

    pub(super) fn set_tray_all_day(&mut self, show: bool, context: &mut Context<Self>) {
        self.save_preferences(context, |preferences| preferences.tray_all_day = show);
    }

    fn save_preferences(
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

    fn page_general(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        let theme = self.preferences.theme;
        let option = |id: &'static str, label: &'static str, choice: ThemeChoice| {
            segment(id, label, theme == choice).on_click(context.listener(
                move |app, _, window, context| {
                    app.save_preferences(context, |preferences| preferences.theme = choice);
                    app.apply_theme(window, context);
                },
            ))
        };
        let keys = |first: &'static str, second: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(kbd(first))
                .child(kbd(second))
        };

        content
            .child(setting_group(
                "Appearance",
                None,
                [
                    setting_row(
                        "Theme",
                        "Match Windows or always use light or dark",
                        segmented()
                            .child(option("theme-system", "System", ThemeChoice::System))
                            .child(option("theme-light", "Light", ThemeChoice::Light))
                            .child(option("theme-dark", "Dark", ThemeChoice::Dark)),
                    ),
                    setting_row(
                        "Display time zone",
                        "Every day boundary uses the Windows time zone",
                        muted_text(format!("{} (system)", self.timezone.name())),
                    ),
                ],
            ))
            .child(setting_group(
                "Apps",
                None,
                [
                    setting_row(
                        "Switch app",
                        "Calendar and Mail share one window",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(keys("Ctrl", "1"))
                            .child(keys("Ctrl", "2")),
                    ),
                    setting_row("Open settings", "From any screen", keys("Ctrl", ",")),
                ],
            ))
            .child(setting_group(
                "About",
                None,
                [
                    setting_row(
                        "Brief",
                        format!("Version {} · Open source (MIT)", env!("CARGO_PKG_VERSION")),
                        crate::brand::mark(24.0, p().foreground),
                    ),
                    setting_row(
                        "No backend",
                        "Brief talks to Google directly with your own OAuth client and keeps a local cache. Nothing is sent anywhere else.",
                        div(),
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
                "Event notifications",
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
                "Mail notifications",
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
        let tray_all_day = self.preferences.tray_all_day;

        content
            .child(setting_group(
                "Tray and startup",
                None,
                [
                    self.preference_switch(
                        "pref-autostart",
                        "Start with Windows",
                        "Start the tray icon when you sign in. The window stays closed until you open it",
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
                        "Closing the window leaves the tray icon running so sync and toasts continue",
                        self.preferences.close_to_tray,
                        false,
                        context,
                        |preferences| preferences.close_to_tray = !preferences.close_to_tray,
                    ),
                    setting_row(
                        "All-day events in the tray list",
                        "Show all-day events in the list that opens from the tray icon",
                        segmented()
                            .child(segment("tray-all-day-on", "Show", tray_all_day).on_click(
                                context.listener(|app, _, _, context| {
                                    app.set_tray_all_day(true, context)
                                }),
                            ))
                            .child(segment("tray-all-day-off", "Hide", !tray_all_day).on_click(
                                context.listener(|app, _, _, context| {
                                    app.set_tray_all_day(false, context)
                                }),
                            )),
                    ),
                ],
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
        let sunday_first = self.preferences.sunday_first;

        content
            .child(setting_group(
                "Calendar view",
                None,
                [setting_row(
                    "Start week on",
                    "First day of the week in every calendar view",
                    segmented()
                        .child(
                            Self::choice("week-start-monday", "Monday", !sunday_first).on_click(
                                context.listener(|app, _, _, context| {
                                    app.set_week_start(false, context)
                                }),
                            ),
                        )
                        .child(
                            Self::choice("week-start-sunday", "Sunday", sunday_first).on_click(
                                context.listener(|app, _, _, context| {
                                    app.set_week_start(true, context)
                                }),
                            ),
                        ),
                )],
            ))
            .child(muted_text(
                "Working hours have their own page. Events are coloured by account; accounts are managed under Accounts.",
            ))
    }

    fn page_mail(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        let density = self.preferences.mail_density;
        let density_option = |id: &'static str, label: &'static str, choice: MailDensity| {
            segment(id, label, density == choice).on_click(context.listener(
                move |app, _, _, context| {
                    app.save_preferences(context, |preferences| preferences.mail_density = choice)
                },
            ))
        };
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
                element.child(div().mb(px(14.0)).child(banner(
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
                        "List density",
                        "Compact fits more rows. Comfortable adds a snippet line.",
                        segmented()
                            .child(density_option("density-compact", "Compact", MailDensity::Compact))
                            .child(density_option(
                                "density-comfortable",
                                "Comfortable",
                                MailDensity::Comfortable,
                            )),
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
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .py(px(9.0))
                        .child(div().w(px(110.0)).flex().child(kbd(keys)))
                        .child(div().text_size(px(13.0)).text_color(rgb(p().muted)).child(label))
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
                        "Remote images",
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
                        "Data folder",
                        folder,
                        div(),
                    ),
                    setting_row(
                        "Logs",
                        "Logs hold identifiers and outcomes only: never tokens, event content or message text.",
                        div(),
                    ),
                ],
            ))
    }

    /// One navigation row; `leading` is the icon or the account ring.
    fn nav_item(
        id: SharedString,
        label: SharedString,
        leading: AnyElement,
        selected: bool,
    ) -> Stateful<Div> {
        let palette = p();
        div()
            .id(SharedString::from(format!("settings-page-{id}")))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .h(px(34.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .rounded(px(8.0))
            .text_size(px(14.0))
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .when(selected, |element| element.bg(rgb(palette.sidebar_accent)))
            .hover(|style| style.bg(rgb(palette.sidebar_accent)))
            .child(leading)
            .child(div().min_w_0().truncate().child(label))
    }

    fn nav_heading(text: &'static str) -> Div {
        div()
            .px(px(10.0))
            .pt(px(12.0))
            .pb(px(6.0))
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(p().muted))
            .child(text)
    }

    fn settings_nav(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let section = self.settings_section.as_str();
        let configured = self.snapshot.configured;
        let page_icon = |path: &'static str, selected: bool| {
            icon(
                path,
                16.0,
                if selected {
                    palette.foreground
                } else {
                    palette.muted
                },
            )
            .into_any_element()
        };

        div()
            .id("settings-nav")
            .w(px(220.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(10.0))
            .py(px(16.0))
            .overflow_y_scroll()
            .bg(rgb(palette.sidebar))
            .border_r_1()
            .border_color(rgb(palette.border_sidebar))
            .child(
                div()
                    .px(px(10.0))
                    .pb(px(6.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.muted))
                    .child("Settings"),
            )
            .children(ENTRIES.iter().map(|entry| match entry {
                Entry::Heading(text) => Self::nav_heading(text).into_any_element(),
                Entry::Page(id, label, icon_path) => {
                    let selected = section == *id;
                    let id = *id;
                    Self::nav_item(
                        id.into(),
                        (*label).into(),
                        page_icon(icon_path, selected),
                        selected,
                    )
                    .on_click(context.listener(move |app, _, window, context| {
                        app.select_settings_section(id, window, context)
                    }))
                    .into_any_element()
                }
            }))
            .children(self.snapshot.accounts.iter().map(|account| {
                let page = format!("{ACCOUNT_PAGE}{}", account.account_id);
                let selected = section == page;
                let ring = div()
                    .size(px(16.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(account.color()))
                    .into_any_element();
                let target = page.clone();
                Self::nav_item(page.into(), account.email.clone().into(), ring, selected)
                    .on_click(context.listener(move |app, _, window, context| {
                        app.select_settings_section(&target, window, context)
                    }))
                    .into_any_element()
            }))
            .child(
                Self::nav_item(
                    "add-google".into(),
                    "Add Google account".into(),
                    page_icon("icons/plus.svg", false),
                    section == "accounts",
                )
                .font_weight(FontWeight::MEDIUM)
                .on_click(context.listener(move |app, _, window, context| {
                    if configured || app.demo {
                        if app.snapshot.accounts.is_empty() {
                            app.select_settings_section("accounts", window, context);
                        }
                        app.handle.connect();
                        context.notify();
                    } else {
                        app.select_settings_section("google", window, context);
                    }
                })),
            )
            .child({
                let selected = matches!(section, "google" | "google-guide");
                Self::nav_item(
                    "google".into(),
                    "Google access".into(),
                    page_icon("icons/key-round.svg", selected),
                    selected,
                )
                .on_click(context.listener(|app, _, window, context| {
                    app.select_settings_section("google", window, context)
                }))
            })
    }

    pub(super) fn settings(&self, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        let content = div()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(28.0))
            .pt(px(40.0))
            .pb(px(24.0))
            .overflow_y_scroll()
            .bg(rgb(palette.background));
        let section = self.settings_section.clone();
        let content = match section.as_str() {
            "notifications" => self.page_notifications(content, context),
            "tray" => self.page_tray(content, context),
            "calendar-view" => self.page_calendar_view(content, context),
            "working-hours" => self.working_hours_section(content, context),
            "mail" => self.page_mail(content, context),
            "privacy" => self.page_privacy(content),
            "accounts" => self.no_account_page(content, context),
            "google" => self.google_section(content, context),
            "google-guide" => self.guide_section(content, context),
            other => match other.strip_prefix(ACCOUNT_PAGE) {
                Some(account_id) => self.account_page(account_id, content, context),
                None => self.page_general(content, context),
            },
        };

        isolate(div().id("settings-overlay").absolute().inset_0())
            .bg(crate::theme::scrim())
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(DIALOG_MAX_WIDTH))
                    .h_full()
                    .max_h(px(DIALOG_MAX_HEIGHT))
                    .relative()
                    .flex()
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .bg(rgb(palette.background))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .shadow(crate::widgets::overlay_shadow())
                    .child(self.settings_nav(context))
                    .child(content)
                    .child(
                        nav_button("close-settings", "icons/x.svg", 14.0)
                            .absolute()
                            .top(px(14.0))
                            .right(px(14.0))
                            .on_click(context.listener(|app, _, window, context| {
                                app.close_settings();
                                app.focus.focus(window, context);
                                context.notify();
                            })),
                    ),
            )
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
    use super::known_section;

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
}
