//! Settings pages for Google: one page per account (calendars, access, disconnect), the empty
//! Accounts page, Google access (the bring-your-own OAuth client) and its setup guide.

use super::settings::SENDING_ENABLED;
use super::*;
use crate::service::AccountView;
use crate::service::MailAccountState;
use crate::widgets::{
    PillTone, Tone, banner, banner_with, card, checkbox, danger_button, disabled_because,
    field_shell, icon, muted_text, pill, primary_button, setting_card, setting_group, setting_row,
    small_outline_button, small_primary_button,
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

/// The head card of an account or Google page: a round tile in `color`, the title, a muted line and
/// a status on the right.
fn head_card(color: u32, letter: String, title: String, detail: String, status: Div) -> Div {
    card()
        .mb(px(20.0))
        .p(px(14.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .size(px(40.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(crate::theme::mix(
                    crate::theme::tone(color),
                    p().background,
                    0.35,
                )))
                .text_size(px(15.0))
                .font_weight(FontWeight::MEDIUM)
                .child(letter),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(11.5))
                        .text_color(rgb(p().muted))
                        .child(detail),
                ),
        )
        .child(status)
}

/// A bold lead followed by plain text, for banners.
fn lead_and_text(lead: &str, text: impl Into<SharedString>) -> Div {
    div()
        .child(div().font_weight(FontWeight::MEDIUM).child(lead.to_owned()))
        .child(div().child(text.into()))
}

impl Shell {
    pub(super) fn sign_in_message(&self) -> Option<String> {
        match &self.sign_in {
            SignInState::Message(message) => Some(message.clone()),
            _ => None,
        }
    }

    /// The browser sign-in in progress (with Cancel) or how the last attempt ended.
    fn sign_in_status(&self, context: &mut Context<Self>) -> Option<Div> {
        if self.sign_in == SignInState::Waiting {
            return Some(
                div().mb(px(20.0)).child(banner_with(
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
            .map(|message| div().mb(px(20.0)).child(muted_text(message)))
    }

    /// Signs one account in again (its browser consent, same account only) and shows the wait.
    pub(super) fn reconnect_account(&mut self, account_id: &str, context: &mut Context<Self>) {
        self.handle.reconnect(account_id.to_owned());
        context.notify();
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
            .when_some(self.sign_in_status(context), |element, status| {
                element.child(status)
            })
            .when(!configured, |element| {
                element.child(
                    div().mb(px(20.0)).child(banner_with(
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
                    match sign_in_blocked(waiting, configured) {
                        None => add,
                        Some(reason) => disabled_because(add, reason),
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

        let calendars: Vec<Div> = account
            .calendars
            .iter()
            .map(|calendar| {
                let calendar_key = calendar.key.clone();
                let visible = !self.hidden_calendars.contains(&calendar.key);
                setting_row(
                    calendar.summary.clone(),
                    if calendar.writable { "" } else { "Read-only" },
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
                        .child(checkbox(calendar.color, visible))
                        .on_click(context.listener(move |app, _, _, context| {
                            app.toggle_calendar_visibility(&calendar_key);
                            tracing::info!(action = "calendar_visibility_changed");
                            context.notify();
                        })),
                )
            })
            .chain((calendar_count == 0).then(|| setting_row("No calendars cached yet", "", div())))
            .collect();
        let status = pill(
            if reconnect {
                PillTone::Bad
            } else {
                PillTone::Ok
            },
            if reconnect {
                "Needs sign-in"
            } else {
                "Connected"
            },
        );
        let letter = account
            .name
            .chars()
            .chain(account.email.chars())
            .find(|letter| letter.is_alphanumeric())
            .map_or('?', |letter| letter.to_ascii_uppercase());

        content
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
                    div().mb(px(20.0)).child(banner_with(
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
                                        context.listener({
                                            let account_id = account.account_id.clone();
                                            move |app, _, _, context| {
                                                app.reconnect_account(&account_id, context)
                                            }
                                        }),
                                    ),
                                )
                            }),
                    )),
                )
            })
            .child(head_card(
                account.color(),
                letter.to_string(),
                account.email.clone(),
                detail,
                status,
            ))
            .child(setting_group("Calendars", None, calendars))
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
                                element.child(match sign_in_blocked(waiting, configured) {
                                    None => button.on_click(context.listener(
                                        move |app, _, window, context| {
                                            app.open_mail_consent(mail_account_id.clone(), window, context);
                                        },
                                    )),
                                    Some(reason) => disabled_because(button, reason),
                                })
                            })
                            .when(
                                account.gmail_modify && !account.mail_enabled && !reconnect,
                                |element| {
                                    element.child(disabled_because(
                                        small_outline_button(
                                            SharedString::from(format!("mail-on-{account_id}")),
                                            "Turn on",
                                        ),
                                        "Brief has no setting to turn Mail back on yet",
                                    ))
                                },
                            ),
                    ),
                    setting_row(
                        "Sign in again",
                        "Opens Google in your browser for this account, for example to renew permissions.",
                        match sign_in_blocked(waiting, configured) {
                            None => {
                                small_outline_button(SharedString::from("reconnect"), "Reconnect")
                                    .on_click(context.listener({
                                        let account_id = account.account_id.clone();
                                        move |app, _, _, context| {
                                            app.reconnect_account(&account_id, context)
                                        }
                                    }))
                                    .into_any_element()
                            }
                            Some(reason) => disabled_because(
                                small_outline_button("reconnect", "Reconnect"),
                                reason,
                            )
                            .into_any_element(),
                        },
                    ),
                ],
            ))
            .child(setting_card([setting_row(
                "Remove account",
                "Signs out and deletes the local cache and the saved sign-in for this account. Your data stays in Google.",
                danger_button(
                    SharedString::from(format!("disconnect-{account_id}")),
                    "Disconnect",
                )
                .on_click(context.listener(move |app, _, _, context| {
                    // The page moves to an account that still exists once the snapshot drops this one.
                    app.handle.disconnect(disconnect_id.clone());
                    context.notify();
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
                // Setup saves the client and goes straight on to the browser sign-in.
                if self.setup && self.snapshot.accounts.is_empty() {
                    self.handle.connect();
                }
            }
            Err(message) => self.client_form.status = Some(Err(message)),
        }
        context.notify();
    }

    /// Why the typed client id and secret cannot be saved yet, or `None` when they can.
    pub(super) fn client_form_block(&self, context: &App) -> Option<&'static str> {
        let id = self.client_form.client_id.read(context).value().to_string();
        let secret = self
            .client_form
            .client_secret
            .read(context)
            .value()
            .to_string();

        if self.client_form.saving {
            Some("Saving the client")
        } else if !is_client_id(&id) {
            Some("Enter a client ID that ends in .apps.googleusercontent.com")
        } else if secret.trim().is_empty() {
            Some("Enter the client secret")
        } else {
            None
        }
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
        if self.setup {
            return self.setup_google_section(content, context);
        }
        let form = &self.client_form;
        let typed_id = form.client_id.read(context).value().to_string();
        let id_valid = is_client_id(&typed_id);
        let save_block = self.client_form_block(context);
        let configured = self.snapshot.configured;
        let waiting = self.sign_in == SignInState::Waiting;
        let reconnect_id = self
            .accounts_needing_reconnect()
            .first()
            .map(|account| account.account_id.clone());
        let needs_reconnect = reconnect_id.is_some();

        let save = primary_button("save-client", "Save client").on_click(
            context.listener(|app, _, window, context| app.save_google_client(window, context)),
        );
        let rows = self.client_field_rows(260.0, context);

        let first_without_mail = self
            .snapshot
            .accounts
            .iter()
            .find(|account| !account.mail_active() && !account.needs_reconnect())
            .map(|account| account.account_id.clone());
        let mail_on = !self.snapshot.accounts.is_empty()
            && self
                .snapshot
                .accounts
                .iter()
                .all(|account| account.mail_active());
        let mail_control = match first_without_mail {
            Some(account_id) => {
                let turn_on = small_outline_button("turn-on-mail", "Turn on Mail");
                match sign_in_blocked(waiting, configured || self.demo) {
                    None => turn_on
                        .on_click(context.listener(move |app, _, window, context| {
                            app.open_mail_consent(account_id.clone(), window, context)
                        }))
                        .into_any_element(),
                    Some(reason) => disabled_because(turn_on, reason).into_any_element(),
                }
            }
            None => muted_text(if mail_on { "On" } else { "Off" }).into_any_element(),
        };
        let client_actions = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .px(px(14.0))
            .py(px(10.0))
            .child(pill(
                if configured {
                    PillTone::Ok
                } else {
                    PillTone::Neutral
                },
                if configured {
                    "Client set"
                } else {
                    "No client yet"
                },
            ))
            .child(div().flex_1())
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
            )
            .child(match save_block {
                None => save,
                Some(reason) => disabled_because(save, reason),
            });
        let mut client_rows = rows;
        client_rows.push(client_actions);

        content
            .when(needs_reconnect && configured && !waiting, |element| {
                element.child(
                    div().mb(px(20.0)).child(banner_with(
                        Tone::Danger,
                        "icons/triangle-alert.svg",
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w_0().child(lead_and_text(
                                "Google rejected the saved sign-in.",
                                "Sign in again to keep Calendar and Mail syncing.",
                            )))
                            .child(
                                small_primary_button("reconnect-google", "Reconnect Google")
                                    .on_click(context.listener(move |app, _, _, context| {
                                        if let Some(account_id) = &reconnect_id {
                                            app.reconnect_account(account_id, context);
                                        }
                                    })),
                            ),
                    )),
                )
            })
            .when(!configured, |element| {
                element.child(div().mb(px(20.0)).child(banner(
                    Tone::Info,
                    "icons/lock.svg",
                    "First time? Brief signs in with a Google OAuth client you create. There is no Brief server.",
                )))
            })
            .child(setting_group(
                "OAuth client",
                Some("Set your client to In production so Google does not end your sign-in after 7 days.".into()),
                client_rows,
            ))
            .when(!typed_id.trim().is_empty() && !id_valid, |element| {
                element.child(div().mb(px(20.0)).child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    "The client ID ends in .apps.googleusercontent.com.",
                )))
            })
            .when_some(form.status.clone(), |element, status| {
                element.child(div().mb(px(20.0)).child(match status {
                    Ok(message) => banner(Tone::Accent, "icons/check.svg", message),
                    Err(message) => banner(Tone::Danger, "icons/triangle-alert.svg", message),
                }))
            })
            .child(setting_group(
                "Modules",
                None,
                [
                    setting_row(
                        "Google Calendar",
                        "Events and calendars",
                        muted_text(if configured && !self.snapshot.accounts.is_empty() {
                            "Connected"
                        } else {
                            "Not connected"
                        }),
                    ),
                    setting_row("Gmail", "Read and organize Gmail", mail_control),
                ],
            ))
            .child(muted_text(
                "Changing to a different client ID signs every account out, because refresh tokens belong to one client. Saved calendar data stays; accounts show Reconnect.",
            ))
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
                .rounded(px(crate::theme::RADIUS_LG))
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
                        .font_weight(FontWeight::MEDIUM)
                        .bg(rgb(if highlighted { p().primary } else { p().hover }))
                        .text_color(rgb(if highlighted {
                            p().on_primary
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
                                .font_weight(FontWeight::MEDIUM)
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
                card()
                    .p(px(6.0))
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

/// Why a sign-in or Gmail-access button is off: a browser sign-in is already open, or the build
/// has no Google OAuth client yet.
pub(super) fn sign_in_blocked(waiting: bool, configured: bool) -> Option<&'static str> {
    if waiting {
        Some("Waiting for the Google sign-in in your browser to finish")
    } else if !configured {
        Some("Add your Google OAuth client in Settings first")
    } else {
        None
    }
}

#[cfg(test)]
mod sign_in_tests {
    use super::sign_in_blocked;
    use core::prelude::v1::test;

    #[test]
    fn a_sign_in_button_that_is_off_says_why() {
        assert_eq!(sign_in_blocked(false, true), None);
        assert!(sign_in_blocked(true, true).unwrap().contains("browser"));
        assert!(
            sign_in_blocked(false, false)
                .unwrap()
                .contains("OAuth client")
        );
    }
}
