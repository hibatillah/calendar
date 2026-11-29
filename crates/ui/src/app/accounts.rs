//! Settings pages for Google: the Accounts list (connect, reconnect, disconnect, what each account
//! allows) and Google access (the bring-your-own OAuth client).

use super::*;
use crate::service::AccountView;
use crate::widgets::{
    Tone, avatar, banner, card, chip, danger_button, disabled, eyebrow, heading, icon, muted_text,
    primary_button,
};
use brief_platform::settings::is_client_id;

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
        "Gmail: read and manage mail, send is off"
    } else if account.gmail_modify {
        "Gmail: allowed, turned off for this account"
    } else {
        "Gmail: not allowed yet. Add Gmail access by reconnecting this account."
    }
}

impl Shell {
    pub(super) fn accounts_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let waiting = self.sign_in == SignInState::Waiting;
        let configured = self.snapshot.configured || self.demo;

        content
            .child(heading("Accounts"))
            .child(div().mt_1().mb_4().child(muted_text(
                "Each account has its own Calendar and Mail access. Events and mail are read from a local cache that Google keeps up to date.",
            )))
            .when(!configured, |element| {
                element.child(
                    div().mb_4().child(
                        banner(
                            Tone::Warning,
                            "icons/key-round.svg",
                            "Add your Google OAuth client first. Open Google access to paste the client ID and secret.",
                        ),
                    ),
                )
            })
            .children(self.snapshot.accounts.iter().enumerate().map(|(index, account)| {
                let disconnect_id = account.account_id.clone();
                let reconnect = account.needs_reconnect();

                card()
                    .mb_4()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(avatar(account.color(), brief_model::initials(if account.name.is_empty() { &account.email } else { &account.name }), 32.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(account.email.clone()),
                                    )
                                    .child(muted_text(account.name.clone())),
                            )
                            .when(reconnect, |element| element.child(chip("Needs reconnect")))
                            .when(!reconnect, |element| element.child(chip("Connected"))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon("icons/calendar.svg", 14.0, p().muted))
                                    .child(muted_text(calendar_line(account))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon("icons/mail.svg", 14.0, p().muted))
                                    .child(muted_text(mail_line(account))),
                            ),
                    )
                    .when_some(account.error.clone(), |element, error| {
                        element.child(banner(
                            Tone::Danger,
                            "icons/triangle-alert.svg",
                            format!("Last refresh failed. {error}"),
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(configured && !waiting, |element| {
                                element.child(
                                    if reconnect {
                                        primary_button(
                                            SharedString::from(format!("reconnect-{index}")),
                                            "Reconnect Google",
                                        )
                                    } else {
                                        button(
                                            SharedString::from(format!("reconnect-{index}")),
                                            "Reconnect",
                                        )
                                    }
                                    .on_click(context.listener(|app, _, _, context| {
                                        app.handle.connect();
                                        context.notify();
                                    })),
                                )
                            })
                            .child(
                                danger_button(
                                    SharedString::from(format!("disconnect-{index}")),
                                    "Disconnect",
                                )
                                .on_click(context.listener(move |app, _, _, context| {
                                    app.handle.disconnect(disconnect_id.clone());
                                    context.notify();
                                })),
                            ),
                    )
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(configured && !waiting, |element| {
                        element.child(
                            primary_button("add-google", "Add Google account").on_click(
                                context.listener(|app, _, _, context| {
                                    app.handle.connect();
                                    context.notify();
                                }),
                            ),
                        )
                    })
                    .when(!configured && !waiting, |element| {
                        element.child(disabled(primary_button("add-google", "Add Google account")))
                    })
                    .when(waiting, |element| {
                        element
                            .child(muted_text(
                                "Finish sign-in in your browser. Existing accounts stay connected.",
                            ))
                            .child(button("cancel-sign-in", "Cancel").on_click(
                                context.listener(|app, _, _, context| {
                                    app.handle.cancel_connect();
                                    context.notify();
                                }),
                            ))
                    }),
            )
            .when_some(
                match &self.sign_in {
                    SignInState::Message(message) => Some(message.clone()),
                    _ => None,
                },
                |element, message| element.child(div().mt_3().child(muted_text(message))),
            )
            .when_some(self.store_error.clone(), |element, error| {
                element.child(div().mt_3().child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    error,
                )))
            })
    }

    /// The OAuth client: the id is stored in `settings.json`, the secret in the credential vault.
    pub(super) fn google_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let form = &self.client_form;
        let typed_id = form.client_id.read(context).value().to_string();
        let typed_secret = form.client_secret.read(context).value().to_string();
        let id_valid = is_client_id(&typed_id);
        let can_save = id_valid && !typed_secret.trim().is_empty();
        let configured = self.snapshot.configured;

        let save = primary_button("save-client", "Save client").on_click(context.listener(
            |app, _, window, context| {
                let client_id = app.client_form.client_id.read(context).value().to_string();
                let client_secret = app
                    .client_form
                    .client_secret
                    .read(context)
                    .value()
                    .to_string();
                let result = if app.demo {
                    Err("Demo mode does not save a client.".to_owned())
                } else {
                    app.handle.save_google_client(&client_id, &client_secret)
                };
                match result {
                    Ok(()) => {
                        app.client_form.status =
                            Some(Ok("Saved. Add an account to start syncing.".to_owned()));
                        app.client_form.secret_saved = true;
                        app.client_form
                            .client_secret
                            .update(context, |state, context| {
                                state.set_value(String::new(), window, context)
                            });
                    }
                    Err(message) => app.client_form.status = Some(Err(message)),
                }
                context.notify();
            },
        ));

        content
            .child(heading("Google access"))
            .child(div().mt_1().mb_4().child(muted_text(
                "Brief talks to Google with an OAuth client you create. Nothing passes through a Brief server.",
            )))
            .child(
                card()
                    .p_4()
                    .mb_4()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Create the client once"))
                    .child(muted_text("1. Open Google Cloud Console, create a project and enable the Google Calendar API and the Gmail API."))
                    .child(muted_text("2. Configure the OAuth consent screen and add your Google accounts as test users, or publish it."))
                    .child(muted_text("3. Create an OAuth client of type Desktop app. Copy its client ID and secret into the fields below."))
                    .child(muted_text("Test-mode consent expires after 7 days. A published (even unverified) client lasts longer; the exact refresh-token lifetime is not confirmed yet.")),
            )
            .child(eyebrow("CLIENT ID"))
            .child(Input::new(&form.client_id))
            .when(!typed_id.trim().is_empty() && !id_valid, |element| {
                element.child(div().mt_1().child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    "The client ID ends in .apps.googleusercontent.com.",
                )))
            })
            .child(eyebrow("CLIENT SECRET"))
            .child(Input::new(&form.client_secret))
            .child(div().mt_1().child(muted_text(if form.secret_saved {
                "A secret is stored in Windows Credential Manager. Leave this empty to keep it, or paste a new one."
            } else {
                "Stored in Windows Credential Manager, never in a file."
            })))
            .child(
                div()
                    .mt_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(if can_save { save } else { disabled(save) })
                    .child(chip(if configured { "Client set" } else { "No client yet" })),
            )
            .when_some(form.status.clone(), |element, status| {
                element.child(div().mt_3().child(match status {
                    Ok(message) => banner(Tone::Info, "icons/check.svg", message),
                    Err(message) => banner(Tone::Danger, "icons/triangle-alert.svg", message),
                }))
            })
            .child(div().mt_4().child(muted_text(
                "Changing to a different client ID signs every account out, because refresh tokens belong to one client. Saved calendar data stays; accounts show Reconnect Google.",
            )))
    }
}
