//! First run: a full-window flow that leads to the OAuth client, then the first account. It
//! appears once, until an account exists or the user skips it.

use super::*;
use crate::brand;
use crate::widgets::{
    PillTone, Tone, banner, banner_with, button, card, disabled, field_shell, ghost_button, icon,
    muted_text, pill, primary_button, small_outline_button,
};

/// Which step of the flow is showing; "Done" is reached by connecting an account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Client,
    SignIn,
}

#[derive(Default)]
pub(super) struct FirstRun {
    pub(super) step: Step,
}

impl FirstRun {
    /// Starts at sign-in when a client is already saved.
    pub(super) fn new(client_saved: bool) -> Self {
        Self {
            step: if client_saved {
                Step::SignIn
            } else {
                Step::Client
            },
        }
    }
}

/// The three numbered steps shown above the content.
fn stepper(current: usize) -> Div {
    let palette = p();
    div().flex().items_center().gap(px(18.0)).children(
        ["Google client", "Sign in", "Done"]
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let done = index < current;
                let on = index == current;
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.5))
                    .font_weight(if on {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if on {
                        palette.foreground
                    } else {
                        palette.muted
                    }))
                    .child(
                        div()
                            .size(px(20.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .bg(if on {
                                rgb(palette.accent).into()
                            } else if done {
                                crate::widgets::accent_subtle()
                            } else {
                                rgb(palette.hover).into()
                            })
                            .text_color(rgb(if on {
                                palette.accent_foreground
                            } else if done {
                                palette.accent
                            } else {
                                palette.muted
                            }))
                            .child(if done {
                                icon("icons/check.svg", 11.0, palette.accent).into_any_element()
                            } else {
                                SharedString::from((index + 1).to_string()).into_any_element()
                            }),
                    )
                    .child(*label)
            }),
    )
}

/// A 40 px action button, the size of the first-run screens.
fn large(element: Stateful<Div>) -> Stateful<Div> {
    element.h(px(40.0)).px(px(18.0)).text_size(px(14.0))
}

fn title(text: &'static str) -> Div {
    div()
        .text_size(px(24.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn lead(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.0))
        .line_height(px(22.0))
        .text_color(rgb(p().muted))
        .child(text.into())
}

fn icon_tile(path: &'static str) -> Div {
    div()
        .size(px(44.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.0))
        .bg(rgb(p().hover))
        .child(icon(path, 22.0, p().foreground))
}

/// A bordered two-column fact line, such as "Returns to 127.0.0.1".
fn fact(label: &'static str, value: &'static str) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_3()
        .text_size(px(12.5))
        .child(div().text_color(rgb(p().muted)).child(label))
        .child(div().child(value))
}

impl Shell {
    /// Marks first run finished so it is not shown again, and closes the flow.
    pub(super) fn finish_first_run(&mut self, context: &mut Context<Self>) {
        self.first_run = None;
        if !self.demo {
            let mut settings = brief_platform::settings::Settings::load();
            settings.first_run_done = true;
            let _ = settings.save();
        }
        context.notify();
    }

    fn set_first_run_step(&mut self, step: Step, context: &mut Context<Self>) {
        if let Some(first) = &mut self.first_run {
            first.step = step;
        }
        context.notify();
    }

    fn first_run_client_step(&self, context: &mut Context<Self>) -> Div {
        let id_handle = self
            .client_form
            .client_id
            .read(context)
            .focus_handle(context);
        let secret_handle = self
            .client_form
            .client_secret
            .read(context)
            .focus_handle(context);
        let typed_id = self.client_form.client_id.read(context).value().to_string();
        let id_invalid =
            !typed_id.trim().is_empty() && !brief_platform::settings::is_client_id(&typed_id);
        let can_save = self.client_form_can_save(context);
        let saved = self.snapshot.configured;
        let label = |text: &'static str| {
            div()
                .mb(px(4.0))
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let save = large(primary_button("first-run-save", "Save client")).on_click(
            context.listener(|app, _, window, context| {
                app.save_google_client(window, context);
                if matches!(app.client_form.status, Some(Ok(_))) {
                    app.set_first_run_step(Step::SignIn, context);
                }
            }),
        );

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(stepper(0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title("Connect your Google account"))
                    .child(lead(
                        "Brief has no server. You sign in with an OAuth client from your own Google Cloud project, so your data goes from Google to this PC and nowhere else.",
                    )),
            )
            .child(div().child(label("Client ID")).child(field_shell(
                "first-run-client-id",
                id_handle,
                Input::new(&self.client_form.client_id).appearance(false),
                520.0,
            )))
            .when(id_invalid, |element| {
                element.child(banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    "The client ID ends in .apps.googleusercontent.com.",
                ))
            })
            .child(
                div()
                    .child(label("Client secret"))
                    .child(field_shell(
                        "first-run-client-secret",
                        secret_handle,
                        Input::new(&self.client_form.client_secret).appearance(false),
                        520.0,
                    ))
                    .child(div().mt(px(4.0)).child(muted_text(
                        if self.client_form.secret_saved {
                            "A secret is saved in Windows Credential Manager. Leave this empty to keep it."
                        } else {
                            "Saved in Windows Credential Manager."
                        },
                    ))),
            )
            .child(banner_with(
                Tone::Accent,
                "icons/info.svg",
                "New to this? The guide takes about 5 minutes. Set your client to In production so Google does not end your sign-in after 7 days.",
            ))
            .when_some(self.client_form.status.clone(), |element, status| {
                element.child(match status {
                    Ok(message) => banner(Tone::Accent, "icons/check.svg", message),
                    Err(message) => banner(Tone::Danger, "icons/triangle-alert.svg", message),
                })
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(if can_save { save } else { disabled(save) })
                    .child(
                        large(button("first-run-guide", "Setup guide")).on_click(context.listener(
                            |app, _, window, context| {
                                app.open_settings("google-guide", window, context)
                            },
                        )),
                    )
                    .when(saved, |element| {
                        element.child(
                            large(ghost_button("first-run-next", "Continue")).on_click(
                                context.listener(|app, _, _, context| {
                                    app.set_first_run_step(Step::SignIn, context)
                                }),
                            ),
                        )
                    }),
            )
    }

    fn first_run_sign_in_step(&self, context: &mut Context<Self>) -> Div {
        let waiting = self.sign_in == SignInState::Waiting;
        let message = match &self.sign_in {
            SignInState::Message(message) => Some(message.clone()),
            _ => None,
        };
        let back = ghost_button("first-run-back", "Back").on_click(
            context.listener(|app, _, _, context| app.set_first_run_step(Step::Client, context)),
        );

        if waiting {
            return div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(stepper(1))
                .child(icon_tile("icons/key-round.svg"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Finish signing in in your browser"),
                        )
                        .child(lead(
                            "Brief opened Google in your default browser. Choose your account and allow access, then come back. This window updates by itself.",
                        )),
                )
                .child(banner_with(
                    Tone::Warning,
                    "icons/triangle-alert.svg",
                    "Google may say \"Google hasn't verified this app\". For your own client that is expected. Choose Advanced, then Go to Brief (unsafe).",
                ))
                .child(
                    card()
                        .px(px(14.0))
                        .py(px(12.0))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(fact("Permission asked", "Google Calendar"))
                        .child(fact("Returns to", "127.0.0.1 (this PC only)")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(button("first-run-cancel", "Cancel").on_click(
                            context.listener(|app, _, _, context| {
                                app.handle.cancel_connect();
                                context.notify();
                            }),
                        )),
                );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(stepper(1))
            .child(icon_tile("icons/key-round.svg"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title("Sign in with Google"))
                    .child(lead(
                        "Your browser opens Google's consent page. Calendar access is requested first; Gmail access is a separate, optional grant per account.",
                    )),
            )
            .when_some(message, |element, message| {
                element.child(banner(Tone::Info, "icons/info.svg", message))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        large(primary_button("first-run-connect", "Connect Google")).on_click(
                            context.listener(|app, _, _, context| {
                                app.handle.connect();
                                context.notify();
                            }),
                        ),
                    )
                    .child(back),
            )
    }

    fn first_run_done_step(&self, context: &mut Context<Self>) -> Div {
        let account = self.snapshot.accounts.first();
        let email = account
            .map(|account| account.email.clone())
            .unwrap_or_default();
        let mail_on = account.is_some_and(|account| account.mail_active());
        let module = |icon_path: &'static str, name: &'static str, detail: &str, status: Div| {
            card()
                .flex()
                .items_center()
                .gap(px(14.0))
                .px(px(16.0))
                .py(px(14.0))
                .child(icon(icon_path, 20.0, p().foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(muted_text(detail)),
                )
                .child(status)
        };

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(stepper(2))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title("You are connected"))
                    .child(lead(format!(
                        "Signed in as {email}. You can manage accounts later in Settings."
                    ))),
            )
            .child(module(
                "icons/calendar.svg",
                "Calendar",
                "Events and calendars from Google Calendar",
                pill(PillTone::Ok, "On"),
            ))
            .child(module(
                "icons/mail.svg",
                "Mail",
                if mail_on {
                    "Gmail access is granted"
                } else {
                    "Gmail needs its own permission from Google"
                },
                pill(
                    if mail_on {
                        PillTone::Ok
                    } else {
                        PillTone::Neutral
                    },
                    if mail_on { "On" } else { "Off" },
                ),
            ))
            .child(
                div().flex().items_center().gap_3().child(
                    large(primary_button("first-run-done", "Open Brief")).on_click(
                        context.listener(|app, _, _, context| app.finish_first_run(context)),
                    ),
                ),
            )
    }

    pub(super) fn first_run_view(&self, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        let step = self
            .first_run
            .as_ref()
            .map(|first| first.step)
            .unwrap_or_default();
        let connected = !self.snapshot.accounts.is_empty();
        let body = if connected && step == Step::SignIn {
            self.first_run_done_step(context)
        } else if step == Step::Client {
            self.first_run_client_step(context)
        } else {
            self.first_run_sign_in_step(context)
        };

        div()
            .id("first-run")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(rgb(palette.background))
            .child(
                div()
                    .id("first-run-column")
                    .w(px(520.0))
                    .max_w_full()
                    .max_h_full()
                    .py(px(48.0))
                    .overflow_y_scroll()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .child(
                        div()
                            .mb(px(28.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(brand::mark(40.0, palette.foreground))
                            .when(!(connected && step == Step::SignIn), |element| {
                                element.child(
                                    small_outline_button("first-run-skip", "Skip for now")
                                        .on_click(context.listener(|app, _, _, context| {
                                            app.finish_first_run(context)
                                        })),
                                )
                            }),
                    )
                    .child(body),
            )
            .child(self.window_controls())
    }
}

#[cfg(test)]
mod tests {
    use super::{FirstRun, Step};

    #[test]
    fn first_run_starts_at_sign_in_only_when_a_client_is_saved() {
        assert_eq!(FirstRun::new(false).step, Step::Client);
        assert_eq!(FirstRun::new(true).step, Step::SignIn);
    }
}
