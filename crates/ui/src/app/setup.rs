//! First launch: the Settings dialog on Google access in setup mode. There is no separate window;
//! a welcome card with two steps leads from the OAuth client through the browser sign-in to the
//! calendar, which stays locked behind the dialog until an account exists.

use super::*;
use crate::widgets::{
    Tone, banner, banner_with, card, disabled_because, icon, muted_text, primary_button,
    setting_group, setting_row, small_outline_button, small_primary_button,
};
use brief_platform::settings::Settings;

/// The step setup is at, derived from what the service reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SetupStep {
    /// No account and no browser sign-in running: add the OAuth client.
    Client,
    /// The browser consent page is open.
    SigningIn,
    /// An account exists: the calendar can be opened.
    Done,
}

impl SetupStep {
    fn index(self) -> usize {
        match self {
            Self::Client => 0,
            Self::SigningIn => 1,
            Self::Done => 2,
        }
    }
}

/// The step for an account list and sign-in state.
pub(super) fn step_for(has_account: bool, signing_in: bool) -> SetupStep {
    if has_account {
        SetupStep::Done
    } else if signing_in {
        SetupStep::SigningIn
    } else {
        SetupStep::Client
    }
}

impl Shell {
    pub(super) fn setup_step(&self) -> SetupStep {
        step_for(
            !self.snapshot.accounts.is_empty(),
            self.sign_in == SignInState::Waiting,
        )
    }

    /// The calendar cannot be opened yet: setup is on and no account exists.
    pub(super) fn setup_locked(&self) -> bool {
        self.setup && self.snapshot.accounts.is_empty()
    }

    /// Ends setup and remembers it, so the next start opens the normal window.
    pub(super) fn finish_setup(&mut self) {
        if !self.setup {
            return;
        }
        self.setup = false;
        if !self.demo {
            let mut settings = Settings::load();
            settings.first_run_done = true;
            let _ = settings.save();
        }
    }

    /// The "Welcome to Brief" card with the two steps, each done, current or pending.
    fn setup_steps_card(current: SetupStep) -> Div {
        let palette = p();
        let steps = [
            (
                "Add your Google client",
                "Client ID and secret from Google Cloud",
            ),
            ("Sign in", "Allow Calendar access in your browser"),
        ];
        let cells = steps
            .into_iter()
            .enumerate()
            .map(|(index, (name, detail))| {
                let done = index < current.index();
                let active = index == current.index();
                let mark = div()
                    .size(px(20.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(done || active, |element| {
                        element
                            .bg(rgb(palette.primary))
                            .text_color(rgb(palette.on_primary))
                    })
                    .when(!done && !active, |element| {
                        element
                            .border_1()
                            .border_color(rgb(palette.border))
                            .text_color(rgb(palette.muted))
                    })
                    .child(if done {
                        icon("icons/check.svg", 11.0, palette.on_primary).into_any_element()
                    } else {
                        (index + 1).to_string().into_any_element()
                    });
                div()
                    .id(SharedString::from(format!("setup-step-{index}")))
                    .debug_selector(move || format!("setup-step-{index}"))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .when(index > 0, |element| {
                        element
                            .border_l_1()
                            .border_color(rgb(palette.border_subtle))
                    })
                    .child(mark)
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(rgb(if done || active {
                                        palette.foreground
                                    } else {
                                        palette.muted
                                    }))
                                    .child(name),
                            )
                            .child(
                                div()
                                    .mt(px(2.0))
                                    .text_size(px(11.5))
                                    .text_color(rgb(palette.muted))
                                    .child(detail),
                            ),
                    )
            });

        card()
            .mb(px(20.0))
            .child(
                div()
                    .px(px(16.0))
                    .pt(px(16.0))
                    .pb(px(14.0))
                    .border_b_1()
                    .border_color(rgb(palette.border_subtle))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Welcome to Brief"),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .line_height(px(20.0))
                            .text_color(rgb(palette.muted))
                            .child("Brief talks to Google directly with an OAuth client you create. There is no Brief server. You do this once."),
                    ),
            )
            .child(div().flex().children(cells))
    }

    /// The OAuth client group of the setup page: the fields and `actions` under them.
    /// `sign_in_note` is the outcome of the last sign-in; with the field and save notices it forms
    /// one block under the group, 8 px apart, as on the other Settings pages.
    fn setup_client_group(
        &self,
        actions: Div,
        sign_in_note: Option<String>,
        context: &mut Context<Self>,
    ) -> Div {
        let mut rows = self.client_field_rows(260.0, context);
        rows.push(actions);
        let typed_id = self.client_form.client_id.read(context).value().to_string();
        let id_valid = brief_platform::settings::is_client_id(&typed_id);

        let mut notices: Vec<AnyElement> = Vec::new();
        if let Some(message) = sign_in_note {
            notices.push(banner(Tone::Info, "icons/info.svg", message).into_any_element());
        }
        if !typed_id.trim().is_empty() && !id_valid {
            notices.push(
                banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    "The client ID ends in .apps.googleusercontent.com.",
                )
                .into_any_element(),
            );
        }
        if let Some(status) = self.client_form.status.clone() {
            notices.push(
                match status {
                    Ok(message) => banner(Tone::Accent, "icons/check.svg", message),
                    Err(message) => banner(Tone::Danger, "icons/triangle-alert.svg", message),
                }
                .into_any_element(),
            );
        }

        notices.push(
            crate::widgets::settings_alert(
                "client-publish-alert",
                "Publishing status",
                "Set the client to In production so Google does not end your sign-in after 7 days.",
            )
            .mb_0()
            .into_any_element(),
        );

        div().child(setting_group("OAuth client", None, rows)).when(
            !notices.is_empty(),
            |element| {
                element.child(
                    div()
                        .mb(px(16.0))
                        .child(super::accounts::notices_block(notices)),
                )
            },
        )
    }

    fn setup_actions(&self, content: Div) -> Div {
        content
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .px(px(14.0))
            .py(px(10.0))
    }

    fn setup_guide_button(context: &mut Context<Self>) -> Stateful<Div> {
        small_outline_button(
            "open-guide",
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon("icons/external-link.svg", 13.0, p().foreground))
                .child("Setup guide"),
        )
        .debug_selector(|| "open-guide".into())
        .on_click(context.listener(|app, _, window, context| {
            app.select_settings_section("google-guide", window, context)
        }))
    }

    /// Step 1: paste the client; saving it starts the sign-in.
    fn setup_client_step(&self, context: &mut Context<Self>) -> Div {
        let configured = self.snapshot.configured;
        let block = self.client_form_block(context);
        let save_label = if configured {
            "Save client"
        } else {
            "Save and sign in"
        };
        // A saved client signs in at once, so saving it again is the lesser action.
        let save = if configured {
            small_outline_button("save-client", save_label)
        } else {
            small_primary_button("save-client", save_label)
        };
        let save = match block {
            None => save.on_click(
                context.listener(|app, _, window, context| app.save_google_client(window, context)),
            ),
            Some(reason) => disabled_because(save, reason),
        };
        let sign_in = small_primary_button("setup-sign-in", "Sign in with Google").on_click(
            context.listener(|app, _, _, context| {
                app.handle.connect();
                context.notify();
            }),
        );
        let actions = self
            .setup_actions(div())
            .child(Self::setup_guide_button(context));
        // A saved client signs in at once; a new one is saved first and then signs in.
        let actions = if configured {
            actions
                .when(block.is_none(), |element| element.child(save))
                .child(sign_in)
        } else {
            actions.child(save)
        };

        div().child(self.setup_client_group(actions, self.sign_in_message(), context))
    }

    /// Step 2: the browser holds the consent page; this page updates by itself.
    fn setup_signing_in_step(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let fact = |label: &'static str, value: &'static str| {
            div()
                .flex()
                .gap(px(12.0))
                .child(
                    div()
                        .w(px(120.0))
                        .text_color(rgb(palette.muted))
                        .child(label),
                )
                .child(div().flex_1().child(value))
        };
        let waiting = card()
            .id("setup-signing-in")
            .debug_selector(|| "setup-signing-in".into())
            .mb(px(20.0))
            .flex()
            .gap(px(14.0))
            .p(px(16.0))
            .child(
                div()
                    .size(px(28.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(palette.sidebar))
                    .child(icon("icons/key-round.svg", 15.0, palette.foreground)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Finish signing in in your browser"),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .line_height(px(20.0))
                            .text_color(rgb(palette.muted))
                            .child("Brief opened Google in your default browser. Choose your account and allow access. This page updates by itself."),
                    )
                    .child(div().mt(px(12.0)).child(banner_with(
                        Tone::Warning,
                        "icons/triangle-alert.svg",
                        "Google may say \"Google hasn't verified this app\". For your own client that is expected. Choose Advanced, then Go to Brief.",
                    )))
                    .child(
                        div()
                            .mt(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .text_size(px(12.5))
                            .child(fact("Permission asked", "Google Calendar"))
                            .child(fact("Returns to", "127.0.0.1 (this PC only)")),
                    )
                    .child(
                        div()
                            .mt(px(14.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(small_outline_button("setup-cancel", "Cancel").on_click(
                                context.listener(|app, _, _, context| {
                                    app.handle.cancel_connect();
                                    context.notify();
                                }),
                            ))
                            .child(div().flex_1())
                            .child(
                                small_primary_button("setup-open-again", "Open browser again")
                                    .on_click(context.listener(|app, _, _, context| {
                                        // A new attempt replaces the one that is waiting.
                                        app.handle.cancel_connect();
                                        app.handle.connect();
                                        context.notify();
                                    })),
                            ),
                    ),
            );
        let change = setting_row(
            "Change client",
            "Only needed if you create a new client in Google Cloud",
            small_outline_button("setup-change-client", "Edit").on_click(context.listener(
                |app, _, _, context| {
                    app.handle.cancel_connect();
                    context.notify();
                },
            )),
        );
        let mut rows = self.client_field_rows(260.0, context);
        rows.push(change);

        div()
            .child(waiting)
            .child(setting_group("OAuth client", None, rows))
    }

    /// Step 3: signed in; Open Calendar ends setup.
    fn setup_done_step(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let email = self
            .snapshot
            .accounts
            .first()
            .map(|account| account.email.clone())
            .unwrap_or_default();
        let open = primary_button("setup-open-calendar", "Open Calendar")
            .debug_selector(|| "setup-open-calendar".into())
            .on_click(context.listener(|app, _, _, context| app.show_calendar(context)));
        let actions = self
            .setup_actions(div())
            .child(Self::setup_guide_button(context));

        div()
            .child(
                div()
                    .mb(px(20.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(rgb(palette.muted))
                            .child(muted_text(format!(
                                "Signed in as {email}. Calendar is syncing your events."
                            ))),
                    )
                    .child(open),
            )
            .child(self.setup_client_group(actions, None, context))
    }

    /// Google access while setup runs: the welcome card, then the content of the current step.
    pub(super) fn setup_google_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let step = self.setup_step();

        content
            .child(Self::setup_steps_card(step))
            .child(match step {
                SetupStep::Client => self.setup_client_step(context),
                SetupStep::SigningIn => self.setup_signing_in_step(context),
                SetupStep::Done => self.setup_done_step(context),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{SetupStep, step_for};
    use core::prelude::v1::test;

    #[test]
    fn the_step_follows_the_account_and_the_browser_sign_in() {
        assert_eq!(step_for(false, false), SetupStep::Client);
        assert_eq!(step_for(false, true), SetupStep::SigningIn);
        assert_eq!(step_for(true, false), SetupStep::Done);
        assert_eq!(
            step_for(true, true),
            SetupStep::Done,
            "an added account wins"
        );
    }
}
