//! Settings pages for Google: one page per account (calendars, access, disconnect), the empty
//! Accounts page, Google access (the bring-your-own OAuth client) and its setup guide.

use super::settings::{ACCOUNT_PAGE, SENDING_ENABLED};
use super::*;
use crate::service::AccountView;
use crate::service::MailAccountState;
use crate::widgets::{
    PillTone, Tone, banner, banner_with, checkbox, danger_button, disabled, field_shell, icon,
    muted_text, page_header, pill, primary_button, section_label, setting_group, setting_row,
    setting_rows, small_outline_button, small_primary_button,
};
use brief_platform::{
    settings::is_client_id,
    vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, Vault},
};

/// "Calendar list", "Event reading" and "Event editing" are separate grants, shown separately.
fn calendar_line(account: &AccountView) -> String {
    let Some(permissions) = account.permissions else {
        return "Credentials unavailable. Reconnect this account.".into();
    };
    let state = |granted: bool| if granted { "allowed" } else { "not allowed" };

    format!(
        "Calendar list: {} · Event reading: {} · Event editing: {}",
        state(permissions.calendar_list),
        state(permissions.read_events),
        state(permissions.write_events)
    )
}

fn mail_line(account: &AccountView) -> &'static str {
    if account.mail_active() {
        if SENDING_ENABLED {
            "Gmail: read and send mail"
        } else {
            "Gmail: read mail, sending is turned off in this build"
        }
    } else if account.gmail_modify {
        "Gmail: allowed, turned off for this account"
    } else {
        "Gmail: not allowed yet. Add Gmail access to read mail here."
    }
}

/// The 44 px "G" tile of the Google pages, in `color`.
fn google_tile(color: u32) -> Div {
    div()
        .text_size(px(18.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child("G")
}

/// A bold lead followed by plain text, for banners.
fn lead_and_text(lead: &str, text: impl Into<SharedString>) -> Div {
    div()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(lead.to_owned()),
        )
        .child(div().child(text.into()))
}

impl Shell {
    fn sign_in_message(&self) -> Option<String> {
        match &self.sign_in {
            SignInState::Message(message) => Some(message.clone()),
            _ => None,
        }
    }

    /// The browser sign-in in progress (with Cancel) or how the last attempt ended.
    fn sign_in_status(&self, context: &mut Context<Self>) -> Option<Div> {
        if self.sign_in == SignInState::Waiting {
            return Some(
                div().mb(px(14.0)).child(banner_with(
                    Tone::Accent,
                    "icons/info.svg",
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w_0().child(lead_and_text(
                            "Finish signing in in your browser.",
                            "Existing accounts stay connected. This page updates by itself.",
                        )))
                        .child(small_outline_button("cancel-sign-in", "Cancel").on_click(
                            context.listener(|app, _, _, context| {
                                app.handle.cancel_connect();
                                context.notify();
                            }),
                        )),
                )),
            );
        }
        self.sign_in_message()
            .map(|message| div().mb(px(14.0)).child(muted_text(message)))
    }

    /// The Accounts page while no account is connected.
    pub(super) fn no_account_page(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let waiting = self.sign_in == SignInState::Waiting;
        let configured = self.snapshot.configured || self.demo;
        let add = primary_button("add-google", "Add Google account").on_click(context.listener(
            |app, _, _, context| {
                app.handle.connect();
                context.notify();
            },
        ));

        content
            .child(page_header(
                google_tile(p().muted),
                "Google accounts",
                "No account is connected yet",
            ))
            .child(div().h(px(14.0)))
            .when_some(self.sign_in_status(context), |element, status| {
                element.child(status)
            })
            .when(!configured, |element| {
                element.child(
                    div().mb(px(14.0)).child(banner_with(
                        Tone::Warning,
                        "icons/key-round.svg",
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w_0().child(
                                "Add your Google OAuth client first. Open Google access to paste the client ID and secret.",
                            ))
                            .child(
                                small_outline_button("open-google-access", "Google access")
                                    .on_click(context.listener(|app, _, window, context| {
                                        app.select_settings_section("google", window, context)
                                    })),
                            ),
                    )),
                )
            })
            .child(setting_group(
                "Add an account",
                None,
                [setting_row(
                    "Google account",
                    "Your browser opens Google's consent page. Each account has its own Calendar and Mail access, read from a local cache that Google keeps up to date.",
                    if configured && !waiting {
                        add
                    } else {
                        disabled(add)
                    },
                )],
            ))
            .when_some(self.store_error.clone(), |element, error| {
                element.child(banner(Tone::Danger, "icons/triangle-alert.svg", error))
            })
    }

    /// One account: its calendars, what Google allows, reconnect and disconnect.
    pub(super) fn account_page(
        &self,
        account_id: &str,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(account) = self
            .snapshot
            .accounts
            .iter()
            .find(|account| account.account_id == account_id)
        else {
            return self.no_account_page(content, context);
        };
        let waiting = self.sign_in == SignInState::Waiting;
        let configured = self.snapshot.configured || self.demo;
        let reconnect = account.needs_reconnect();
        let mail_ended = self
            .snapshot
            .mail
            .status(&account.account_id)
            .is_some_and(|status| status.state == MailAccountState::NeedsReconnect);
        // Gmail has its own consent step: add it, or renew it once Google ended it.
        let mail_action = if mail_ended {
            Some("Reconnect Gmail")
        } else if !account.gmail_modify && !reconnect {
            Some("Add Gmail access")
        } else {
            None
        };
        let disconnect_id = account.account_id.clone();
        let calendar_count = account.calendars.len();
        let access = if account.mail_active() {
            "Google account · Calendar and Mail"
        } else {
            "Google account · Calendar"
        };
        let detail = if account.name.is_empty() {
            access.to_owned()
        } else {
            format!("{} · {access}", account.name)
        };

        let calendars = div()
            .mb(px(12.0))
            .px(px(14.0))
            .py(px(6.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(p().border))
            .child(
                div()
                    .h(px(36.0))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(p().divider))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p().muted))
                    .child("Calendars"),
            )
            .children(account.calendars.iter().map(|calendar| {
                let calendar_key = calendar.key.clone();
                let visible = !self.hidden_calendars.contains(&calendar.key);
                div()
                    .id(SharedString::from(format!(
                        "settings-calendar-{}",
                        calendar.key
                    )))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .cursor_pointer()
                    .h(px(38.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(div().min_w_0().truncate().child(calendar.summary.clone()))
                            .when(!calendar.writable, |element| {
                                element.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.0))
                                        .text_color(rgb(p().muted))
                                        .child("Read-only"),
                                )
                            }),
                    )
                    .child(checkbox(calendar.color, visible))
                    .on_click(context.listener(move |app, _, _, context| {
                        if !app.hidden_calendars.remove(&calendar_key) {
                            app.hidden_calendars.insert(calendar_key.clone());
                        }
                        tracing::info!(action = "calendar_visibility_changed");
                        context.notify();
                    }))
            }))
            .when(calendar_count == 0, |element| {
                element.child(
                    div()
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .child(muted_text("No calendars cached yet")),
                )
            });

        content
            .child(page_header(
                google_tile(account.color()),
                account.email.clone(),
                detail,
            ))
            .child(div().h(px(14.0)))
            .when_some(self.sign_in_status(context), |element, status| {
                element.child(status)
            })
            .when(reconnect, |element| {
                let lead = if account.permissions.is_none() {
                    "Needs sign-in."
                } else {
                    "Last refresh failed."
                };
                let reason = account.error.clone().unwrap_or_else(|| {
                    "Google ended this sign-in.".to_owned()
                });
                element.child(
                    div().mb(px(14.0)).child(banner_with(
                        Tone::Danger,
                        "icons/triangle-alert.svg",
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w_0().child(lead_and_text(
                                lead,
                                format!(
                                    "{reason} Saved events stay on this PC. Sign in again to resume syncing."
                                ),
                            )))
                            .when(configured && !waiting, |element| {
                                element.child(
                                    small_primary_button("reconnect-banner", "Reconnect").on_click(
                                        context.listener(|app, _, _, context| {
                                            app.handle.connect();
                                            context.notify();
                                        }),
                                    ),
                                )
                            }),
                    )),
                )
            })
            .child(calendars)
            .child(setting_group(
                "Access",
                None,
                [
                    setting_row(
                        "Calendar",
                        calendar_line(account),
                        pill(
                            if reconnect {
                                PillTone::Bad
                            } else {
                                PillTone::Ok
                            },
                            if reconnect { "Needs reconnect" } else { "Connected" },
                        ),
                    ),
                    setting_row(
                        "Mail",
                        mail_line(account),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(pill(
                                if mail_ended {
                                    PillTone::Bad
                                } else if account.mail_active() {
                                    PillTone::Ok
                                } else {
                                    PillTone::Neutral
                                },
                                if mail_ended {
                                    "Needs reconnect"
                                } else if account.mail_active() {
                                    "On"
                                } else {
                                    "Off"
                                },
                            ))
                            .when(mail_action.is_some(), |element| {
                                let label = mail_action.unwrap_or_default();
                                let button = small_primary_button(
                                    SharedString::from(format!("mail-access-{account_id}")),
                                    label,
                                );
                                let mail_account_id = account_id.to_owned();
                                element.child(if configured && !waiting {
                                    button.on_click(context.listener(
                                        move |app, _, _, context| {
                                            app.handle.connect_mail(mail_account_id.clone());
                                            context.notify();
                                        },
                                    ))
                                } else {
                                    disabled(button)
                                })
                            }),
                    ),
                    setting_row(
                        "Sign in again",
                        "Opens Google in your browser for this account, for example to renew permissions.",
                        if configured && !waiting {
                            small_outline_button(SharedString::from("reconnect"), "Reconnect")
                                .on_click(context.listener(|app, _, _, context| {
                                    app.handle.connect();
                                    context.notify();
                                }))
                                .into_any_element()
                        } else {
                            disabled(small_outline_button("reconnect", "Reconnect"))
                                .into_any_element()
                        },
                    ),
                ],
            ))
            .child(setting_rows([setting_row(
                "Remove account",
                "Signs out and deletes the local cache and the saved sign-in for this account. Your data stays in Google.",
                danger_button(
                    SharedString::from(format!("disconnect-{account_id}")),
                    "Disconnect",
                )
                .on_click(context.listener(move |app, _, window, context| {
                    app.handle.disconnect(disconnect_id.clone());
                    app.select_settings_section("accounts", window, context);
                })),
            )]))
            .when_some(self.store_error.clone(), |element, error| {
                element.child(div().mt_3().child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    error,
                )))
            })
    }

    /// Stores the typed client id and secret; the secret field is emptied on success.
    pub(super) fn save_google_client(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let client_id = self.client_form.client_id.read(context).value().to_string();
        let client_secret = self
            .client_form
            .client_secret
            .read(context)
            .value()
            .to_string();
        if self.client_form.saving {
            return;
        }
        if self.demo {
            self.client_form.status = Some(Err("Demo mode does not save a client.".to_owned()));
            return context.notify();
        }
        if !is_client_id(&client_id) || client_secret.trim().is_empty() {
            self.client_form.status =
                Some(Err("Enter the client ID and the client secret.".to_owned()));
            return context.notify();
        }
        self.client_form.saving = true;
        self.client_form.status = None;
        let handle = self.handle.clone();
        context
            .spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        // The secret goes to the vault first, so a failure here never leaves a
                        // saved client ID without its secret.
                        Vault::new(CLIENT_SERVICE)
                            .save_text(CLIENT_SECRET_KEY, client_secret.trim())
                            .map_err(|error| error.to_string())?;
                        handle.save_google_client(&client_id, &client_secret)
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, context| {
                    app.finish_save_google_client(result, window, context)
                });
            })
            .detach();
        context.notify();
    }

    fn finish_save_google_client(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.client_form.saving = false;
        match result {
            Ok(()) => {
                self.client_form.status =
                    Some(Ok("Saved. Add an account to start syncing.".to_owned()));
                self.client_form.secret_saved = true;
                self.client_form
                    .client_secret
                    .update(context, |state, context| {
                        state.set_value(String::new(), window, context)
                    });
                if let Some(first) = &mut self.first_run
                    && first.step == first_run::Step::Client
                {
                    first.step = first_run::Step::SignIn;
                }
            }
            Err(message) => self.client_form.status = Some(Err(message)),
        }
        context.notify();
    }

    /// Whether the typed client id and secret can be saved.
    pub(super) fn client_form_can_save(&self, context: &App) -> bool {
        let id = self.client_form.client_id.read(context).value().to_string();
        let secret = self
            .client_form
            .client_secret
            .read(context)
            .value()
            .to_string();

        is_client_id(&id) && !secret.trim().is_empty() && !self.client_form.saving
    }

    /// The Client ID and Client secret fields as settings rows of `width` px.
    pub(super) fn client_field_rows(&self, width: f32, context: &mut Context<Self>) -> Vec<Div> {
        let form = &self.client_form;
        let id_handle = form.client_id.read(context).focus_handle(context);
        let secret_handle = form.client_secret.read(context).focus_handle(context);
        let secret_note = if form.secret_saved {
            "Stored in Windows Credential Manager. Leave this empty to keep it, or paste a new one."
        } else {
            "Stored in Windows Credential Manager, never in a file."
        };

        vec![
            setting_row(
                "Client ID",
                "From Credentials in your Google Cloud project",
                field_shell(
                    "client-id-field",
                    id_handle,
                    Input::new(&form.client_id).appearance(false),
                    width,
                ),
            ),
            setting_row(
                "Client secret",
                secret_note,
                field_shell(
                    "client-secret-field",
                    secret_handle,
                    Input::new(&form.client_secret).appearance(false),
                    width,
                ),
            ),
        ]
    }

    /// The OAuth client: the id is stored in `settings.json`, the secret in the credential vault.
    pub(super) fn google_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let form = &self.client_form;
        let typed_id = form.client_id.read(context).value().to_string();
        let id_valid = is_client_id(&typed_id);
        let can_save = self.client_form_can_save(context);
        let configured = self.snapshot.configured;
        let waiting = self.sign_in == SignInState::Waiting;
        let needs_reconnect = !self.accounts_needing_reconnect().is_empty();

        let save = primary_button("save-client", "Save client").on_click(
            context.listener(|app, _, window, context| app.save_google_client(window, context)),
        );
        let rows = self.client_field_rows(340.0, context);

        content
            .child(page_header(
                google_tile(p().foreground),
                "Google access",
                "Brief signs in with a Google OAuth client you create. There is no Brief server.",
            ))
            .when(needs_reconnect && configured && !waiting, |element| {
                element.child(
                    div().mt(px(14.0)).child(banner_with(
                        Tone::Danger,
                        "icons/triangle-alert.svg",
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w_0().child(lead_and_text(
                                "Google rejected the saved sign-in.",
                                "Saved calendar events stay on this PC. Reconnect to keep syncing.",
                            )))
                            .child(
                                small_primary_button("reconnect-google", "Reconnect Google")
                                    .on_click(context.listener(|app, _, _, context| {
                                        app.handle.connect();
                                        context.notify();
                                    })),
                            ),
                    )),
                )
            })
            .child(section_label("OAuth client"))
            .child(setting_rows(rows))
            .when(!typed_id.trim().is_empty() && !id_valid, |element| {
                element.child(div().mt_1().child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    "The client ID ends in .apps.googleusercontent.com.",
                )))
            })
            .child(
                div().mt(px(12.0)).child(banner_with(
                    Tone::Accent,
                    "icons/info.svg",
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w_0().child(
                            "Set your client to In production in Google Cloud. In Testing, Google may end the sign-in after 7 days.",
                        ))
                        .child(
                            small_outline_button(
                                "open-guide",
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(icon("icons/external-link.svg", 13.0, p().foreground))
                                    .child("Setup guide"),
                            )
                            .on_click(context.listener(|app, _, window, context| {
                                app.select_settings_section("google-guide", window, context)
                            })),
                        ),
                )),
            )
            .child(
                div()
                    .pt(px(12.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(12.0))
                    .child(pill(
                        if configured {
                            PillTone::Ok
                        } else {
                            PillTone::Neutral
                        },
                        if configured { "Client set" } else { "No client yet" },
                    ))
                    .child(if can_save { save } else { disabled(save) }),
            )
            .when_some(form.status.clone(), |element, status| {
                element.child(div().mt_3().child(match status {
                    Ok(message) => banner(Tone::Accent, "icons/check.svg", message),
                    Err(message) => banner(Tone::Danger, "icons/triangle-alert.svg", message),
                }))
            })
            .when(!self.snapshot.accounts.is_empty(), |element| {
                element
                    .child(section_label("Accounts"))
                    .child(setting_rows(self.snapshot.accounts.iter().map(|account| {
                        let page = format!("{ACCOUNT_PAGE}{}", account.account_id);
                        let reconnect = account.needs_reconnect();
                        setting_row(
                            account.email.clone(),
                            format!("{}\n{}", calendar_line(account), mail_line(account)),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(pill(
                                    if reconnect {
                                        PillTone::Bad
                                    } else {
                                        PillTone::Ok
                                    },
                                    if reconnect { "Sign-in ended" } else { "Connected" },
                                ))
                                .child(
                                    small_outline_button(
                                        SharedString::from(format!("manage-{page}")),
                                        "Manage",
                                    )
                                    .on_click(context.listener(
                                        move |app, _, window, context| {
                                            app.select_settings_section(&page, window, context)
                                        },
                                    )),
                                ),
                        )
                    })))
            })
            .child(
                div().pt(px(16.0)).child(muted_text(
                    "Changing to a different client ID signs every account out, because refresh tokens belong to one client. Saved calendar data stays; accounts show Reconnect.",
                )),
            )
    }

    /// The Google setup guide: six steps, the publishing step highlighted.
    pub(super) fn guide_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let step = |number: &'static str,
                    title: &'static str,
                    text: &'static str,
                    highlighted: bool,
                    action: Option<Stateful<Div>>| {
            div()
                .flex()
                .gap(px(14.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .when(highlighted, |element| {
                    element.bg(crate::widgets::accent_subtle())
                })
                .child(
                    div()
                        .mt(px(1.0))
                        .size(px(24.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(rgb(if highlighted { p().accent } else { p().hover }))
                        .text_color(rgb(if highlighted {
                            p().accent_foreground
                        } else {
                            p().foreground
                        }))
                        .child(number),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .text_size(px(13.0))
                                .line_height(px(19.0))
                                .text_color(rgb(p().muted))
                                .child(text),
                        )
                        .when_some(action, |element, action| {
                            element.child(div().mt(px(6.0)).flex().child(action))
                        }),
                )
        };

        content
            .child(
                div()
                    .pb(px(10.0))
                    .child(
                        div()
                            .text_size(px(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Set up your Google client"),
                    )
                    .child(muted_text(
                        "About 5 minutes in Google Cloud Console. You do this once.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(step(
                        "1",
                        "Create a project",
                        "Open Google Cloud Console and create a project, for example Brief.",
                        false,
                        Some(
                            small_outline_button(
                                "open-cloud-console",
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(icon("icons/external-link.svg", 13.0, p().foreground))
                                    .child("Open Cloud Console"),
                            )
                            .on_click(context.listener(|_, _, _, context| {
                                context.open_url("https://console.cloud.google.com/")
                            })),
                        ),
                    ))
                    .child(step(
                        "2",
                        "Turn on the APIs",
                        "Enable the Google Calendar API. Enable the Gmail API too if you will use Mail.",
                        false,
                        None,
                    ))
                    .child(step(
                        "3",
                        "Set up the consent screen",
                        "Choose External and add your own Google account as a user.",
                        false,
                        None,
                    ))
                    .child(step(
                        "4",
                        "Publish the app",
                        "Set the publishing status to In production so Google does not end your sign-in after 7 days in Testing. When you sign in, Google shows \"Google hasn't verified this app\". For your own client that is expected: choose Advanced, then Go to Brief (unsafe).",
                        true,
                        None,
                    ))
                    .child(step(
                        "5",
                        "Create the client",
                        "Under Credentials choose Create credentials, OAuth client ID, and set Application type to Desktop app. Copy the client ID and client secret.",
                        false,
                        None,
                    ))
                    .child(step(
                        "6",
                        "Paste them in Brief",
                        "Back in Google access, paste both and choose Save client. Then add an account and Brief opens Google in your browser.",
                        false,
                        Some(
                            small_primary_button("back-to-google-access", "Back to Google access")
                                .on_click(context.listener(|app, _, window, context| {
                                    app.select_settings_section("google", window, context)
                                })),
                        ),
                    )),
            )
    }
}
