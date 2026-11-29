//! The Settings dialog: left navigation, right content. One dialog for both modules, drawn in the
//! Calendar settings layout. Accounts and Google access live in `accounts.rs`.

use super::preferences::{MailDensity, ThemeChoice};
use super::*;
use crate::widgets::{
    Tone, banner, chip, eyebrow, heading, icon, isolate, muted_text, segment, segmented,
    setting_row, switch,
};
use brief_platform::{
    settings::Settings,
    vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, Vault},
};

/// Sending stays off until the 1a checklist passes: a build flag, not a user setting.
pub(crate) const SENDING_ENABLED: bool = false;

/// Pages in navigation order; `None` is a divider before the account pages.
const PAGES: [Option<(&str, &str, &str)>; 11] = [
    Some(("general", "General", "icons/settings.svg")),
    Some(("notifications", "Notifications", "icons/bell.svg")),
    Some(("tray", "Tray and startup", "icons/power.svg")),
    Some(("calendar-view", "Calendar view", "icons/calendar-days.svg")),
    Some(("working-hours", "Working hours", "icons/clock.svg")),
    Some(("mail", "Mail", "icons/mail.svg")),
    Some(("privacy", "Privacy and storage", "icons/shield-check.svg")),
    None,
    Some(("accounts", "Accounts", "icons/users-round.svg")),
    Some(("google", "Google access", "icons/key-round.svg")),
    None,
];

/// Inputs of the Google access page.
pub(super) struct ClientForm {
    pub(super) client_id: Entity<InputState>,
    pub(super) client_secret: Entity<InputState>,
    /// The last Save: `Ok` with a note, or why it failed.
    pub(super) status: Option<Result<String, String>>,
    pub(super) secret_saved: bool,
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
        }
    }

    /// Fills the id from `settings.json` and notes whether a secret is stored.
    pub(super) fn reload(&mut self, window: &mut Window, context: &mut Context<Shell>) {
        let settings = Settings::load();
        self.client_id.update(context, |state, context| {
            state.set_value(settings.google_client_id.clone(), window, context)
        });
        self.client_secret.update(context, |state, context| {
            state.set_value(String::new(), window, context)
        });
        self.secret_saved = Vault::new(CLIENT_SERVICE)
            .load_text(CLIENT_SECRET_KEY)
            .ok()
            .flatten()
            .is_some();
        self.status = None;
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
        let section = if PAGES.iter().flatten().any(|(id, _, _)| *id == section) {
            section
        } else {
            "general"
        };
        self.settings_section = section.into();
        self.working_form =
            (section == "working-hours").then(|| self.new_working_form(window, context));
        if section == "google" {
            self.client_form.reload(window, context);
        }
        context.notify();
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

    pub(super) fn setting_row(
        title: &'static str,
        description: &'static str,
        control: impl IntoElement,
    ) -> Div {
        setting_row(title, description, control)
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
        change(&mut self.preferences);
        self.preferences.save();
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
                .when(soon, |element| element.child(chip("Not active yet")))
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

        content
            .child(heading("General"))
            .child(setting_row(
                "Appearance",
                "System follows the Windows light or dark setting",
                segmented()
                    .child(option("theme-system", "System", ThemeChoice::System))
                    .child(option("theme-light", "Light", ThemeChoice::Light))
                    .child(option("theme-dark", "Dark", ThemeChoice::Dark)),
            ))
            .child(setting_row(
                "Display time zone",
                "Every day boundary uses the Windows time zone",
                muted_text(format!("{} (system)", self.timezone.name())),
            ))
            .child(eyebrow("ABOUT"))
            .child(
                crate::widgets::card()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Brief"))
                    .child(muted_text(format!("Version {}", env!("CARGO_PKG_VERSION"))))
                    .child(muted_text(
                        "Open source (MIT). No backend: Brief talks to Google directly with your own OAuth client and keeps a local cache. Nothing is sent anywhere else.",
                    )),
            )
    }

    fn page_notifications(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        content
            .child(heading("Notifications"))
            .child(self.preference_switch(
                "pref-reminders",
                "Event reminders",
                "A toast at the reminder time of each cached event",
                self.preferences.reminders,
                true,
                context,
                |preferences| preferences.reminders = !preferences.reminders,
            ))
            .child(self.preference_switch(
                "pref-mail-toasts",
                "New mail",
                "A toast with sender and subject for each new Inbox message; clicking it opens the message",
                self.preferences.mail_toasts,
                true,
                context,
                |preferences| preferences.mail_toasts = !preferences.mail_toasts,
            ))
            .child(
                div().pt_4().child(muted_text(
                    "Toasts come from the tray process, so they work while the window is closed. They need the notification milestone and the installed shortcut.",
                )),
            )
    }

    fn page_tray(&self, content: Stateful<Div>, context: &mut Context<Self>) -> Stateful<Div> {
        let tray_all_day = self.preferences.tray_all_day;

        content
            .child(heading("Tray and startup"))
            .child(self.preference_switch(
                "pref-autostart",
                "Start with Windows",
                "Start the tray icon when you sign in. The window stays closed until you open it",
                self.preferences.start_with_windows,
                true,
                context,
                |preferences| preferences.start_with_windows = !preferences.start_with_windows,
            ))
            .child(self.preference_switch(
                "pref-close-to-tray",
                "Keep running in the tray",
                "Closing the window leaves the tray icon running so sync and toasts continue",
                self.preferences.close_to_tray,
                true,
                context,
                |preferences| preferences.close_to_tray = !preferences.close_to_tray,
            ))
            .child(setting_row(
                "All-day events in the tray list",
                "Show all-day events in the list that opens from the tray icon",
                segmented()
                    .child(segment("tray-all-day-on", "Show", tray_all_day).on_click(
                        context.listener(|app, _, _, context| app.set_tray_all_day(true, context)),
                    ))
                    .child(segment("tray-all-day-off", "Hide", !tray_all_day).on_click(
                        context.listener(|app, _, _, context| app.set_tray_all_day(false, context)),
                    )),
            ))
            .child(
                div().pt_4().child(muted_text(
                    "While the tray runs alone it checks Calendar about every 5 minutes and Mail about every minute.",
                )),
            )
    }

    fn page_calendar_view(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let sunday_first = self.preferences.sunday_first;

        content
            .child(heading("Calendar view"))
            .child(setting_row(
                "Start week on",
                "First day of the week in every view",
                segmented()
                    .child(Self::choice("week-start-monday", "Monday", !sunday_first).on_click(
                        context.listener(|app, _, _, context| app.set_week_start(false, context)),
                    ))
                    .child(Self::choice("week-start-sunday", "Sunday", sunday_first).on_click(
                        context.listener(|app, _, _, context| app.set_week_start(true, context)),
                    )),
            ))
            .child(
                div().pt_4().child(muted_text(
                    "Working hours have their own page. Events are coloured by account; accounts are managed under Accounts.",
                )),
            )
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
            .child(heading("Mail"))
            .when(!SENDING_ENABLED, |element| {
                element.child(div().mt_2().child(banner(
                    Tone::Warning,
                    "icons/lock.svg",
                    "Sending is turned off in this build, so Send stays disabled until the first release checks pass.",
                )))
            })
            .child(setting_row(
                "List density",
                "Row height in the message list",
                segmented()
                    .child(density_option("density-compact", "Compact", MailDensity::Compact))
                    .child(density_option("density-comfortable", "Comfortable", MailDensity::Comfortable)),
            ))
            .child(self.preference_switch(
                "pref-mark-read",
                "Mark as read when opened",
                "Opening a message marks it read in Gmail",
                self.preferences.mark_read_on_open,
                false,
                context,
                |preferences| preferences.mark_read_on_open = !preferences.mark_read_on_open,
            ))
            .child(eyebrow("KEYBOARD SHORTCUTS"))
            .child(div().flex().flex_col().gap_2().children(shortcuts.into_iter().map(
                |(keys, label)| {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().w(px(110.0)).child(crate::widgets::kbd(keys)))
                        .child(muted_text(label))
                },
            )))
    }

    fn page_privacy(&self, content: Stateful<Div>) -> Stateful<Div> {
        let folder = brief_platform::paths::data_directory()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "No data folder: LOCALAPPDATA is not set".into());

        content
            .child(heading("Privacy and storage"))
            .child(setting_row(
                "Remote images",
                "Always blocked, so senders cannot see when you open mail. Mail never fetches sender icons either",
                div().flex().items_center().gap_3().child(chip("Always on")).child(switch(true)),
            ))
            .child(setting_row(
                "Network",
                "Brief only contacts Google. No analytics, no remote logging",
                chip("Google only"),
            ))
            .child(setting_row(
                "Database encryption",
                "Planned: SQLCipher with a key protected by Windows DPAPI. The cache is a plain SQLite file today",
                chip("Not active yet"),
            ))
            .child(eyebrow("YOUR DATA"))
            .child(muted_text(format!("Data folder: {folder}")))
            .child(
                div().pt_2().child(muted_text(
                    "Logs hold identifiers and outcomes only: never tokens, event content or message text.",
                )),
            )
    }

    pub(super) fn settings(&self, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        let content = div()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .h_full()
            .px_8()
            .py_6()
            .overflow_y_scroll()
            .bg(rgb(palette.background));
        let content = match self.settings_section.as_str() {
            "notifications" => self.page_notifications(content, context),
            "tray" => self.page_tray(content, context),
            "calendar-view" => self.page_calendar_view(content, context),
            "working-hours" => self.working_hours_section(content, context),
            "mail" => self.page_mail(content, context),
            "privacy" => self.page_privacy(content),
            "accounts" => self.accounts_section(content, context),
            "google" => self.google_section(content, context),
            _ => self.page_general(content, context),
        };
        let nav = div()
            .id("settings-nav")
            .w(px(240.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p_3()
            .overflow_y_scroll()
            .bg(rgb(palette.sidebar))
            .border_r_1()
            .border_color(rgb(palette.border_sidebar))
            .child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(palette.muted))
                    .child("Settings"),
            )
            .children(PAGES.iter().map(|page| match page {
                None => crate::widgets::rule().my_2().into_any_element(),
                Some((id, label, icon_path)) => {
                    let selected = self.settings_section == *id;
                    let id = *id;
                    div()
                        .id(SharedString::from(format!("settings-page-{id}")))
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, context| {
                            context.stop_propagation()
                        })
                        .cursor_pointer()
                        .h(px(32.0))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(8.0))
                        .text_size(px(13.0))
                        .when(selected, |element| {
                            element
                                .bg(rgb(palette.sidebar_accent))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .hover(|style| style.bg(rgb(palette.sidebar_accent)))
                        .child(icon(
                            icon_path,
                            15.0,
                            if selected {
                                palette.foreground
                            } else {
                                palette.muted
                            },
                        ))
                        .child(*label)
                        .on_click(context.listener(move |app, _, window, context| {
                            app.select_settings_section(id, window, context)
                        }))
                        .into_any_element()
                }
            }));

        isolate(div().id("settings-overlay").absolute().inset_0())
            .bg(rgb(0x000000).opacity(0.35))
            .child(
                div()
                    .absolute()
                    .left(px(36.0))
                    .right(px(36.0))
                    .top(px(20.0))
                    .bottom(px(20.0))
                    .flex()
                    .rounded(px(14.0))
                    .overflow_hidden()
                    .bg(rgb(palette.background))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .shadow_lg()
                    .child(nav)
                    .child(content)
                    .child(
                        icon_button("close-settings", "icons/x.svg")
                            .absolute()
                            .top(px(10.0))
                            .right(px(10.0))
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
