//! First run: a full-window welcome that leads to the OAuth client and then the first account.
//! It appears once, until an account exists or the user skips it.

use super::*;
use crate::{
    brand,
    theme::SUNLIGHT,
    widgets::{
        Tone, banner, button, card, chip, ghost_button, heading, icon, muted_text, primary_button,
    },
};

/// Which step of the welcome is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Welcome,
    Client,
    Account,
}

#[derive(Default)]
pub(super) struct FirstRun {
    pub(super) step: Step,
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

    pub(super) fn first_run_view(&self, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        let step = self
            .first_run
            .as_ref()
            .map(|first| first.step)
            .unwrap_or_default();
        let configured = self.snapshot.configured;
        let connected = !self.snapshot.accounts.is_empty();

        let mark = div()
            .relative()
            .size(px(56.0))
            .child(
                svg()
                    .path(brand::TILE)
                    .size(px(56.0))
                    .text_color(rgb(palette.foreground)),
            )
            .child(
                svg()
                    .path(brand::SUN)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(56.0))
                    .text_color(rgb(SUNLIGHT)),
            );

        let steps = ["Welcome", "Google client", "Account"];
        let current = match step {
            Step::Welcome => 0,
            Step::Client => 1,
            Step::Account => 2,
        };
        let progress = div()
            .flex()
            .items_center()
            .gap_2()
            .children(steps.iter().enumerate().map(|(index, label)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .bg(rgb(if index <= current {
                                palette.foreground
                            } else {
                                palette.border
                            })),
                    )
                    .child(muted_text(*label))
            }));

        let body = match step {
            Step::Welcome => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("Calendar and Mail, on your desktop"))
                .child(muted_text(
                    "Brief reads and manages your Google Calendar and Gmail from a local cache. It talks to Google directly with your own OAuth client: no Brief server, no analytics.",
                ))
                .child(
                    div()
                        .mt_2()
                        .flex()
                        .gap_2()
                        .child(chip("Local cache"))
                        .child(chip("Remote images blocked"))
                        .child(chip("Open source (MIT)")),
                )
                .child(
                    div().mt_4().flex().gap_2().child(
                        primary_button("first-run-start", "Get started").on_click(context.listener(
                            |app, _, _, context| {
                                if let Some(first) = &mut app.first_run {
                                    first.step = if app.snapshot.configured {
                                        Step::Account
                                    } else {
                                        Step::Client
                                    };
                                }
                                context.notify();
                            },
                        )),
                    ),
                ),
            Step::Client => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("Add your Google OAuth client"))
                .child(muted_text(
                    "Create a Desktop app client in Google Cloud Console with the Calendar and Gmail APIs enabled, then paste its ID and secret in Settings. Setup steps are listed there.",
                ))
                .when(configured, |element| {
                    element.child(banner(Tone::Info, "icons/check.svg", "A client is saved."))
                })
                .child(
                    div()
                        .mt_4()
                        .flex()
                        .gap_2()
                        .child(
                            primary_button("first-run-open-google", "Open Google access").on_click(
                                context.listener(|app, _, window, context| {
                                    app.open_settings("google", window, context);
                                }),
                            ),
                        )
                        .when(configured, |element| {
                            element.child(button("first-run-next", "Continue").on_click(
                                context.listener(|app, _, _, context| {
                                    if let Some(first) = &mut app.first_run {
                                        first.step = Step::Account;
                                    }
                                    context.notify();
                                }),
                            ))
                        }),
                ),
            Step::Account => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(heading("Connect a Google account"))
                .child(muted_text(
                    "Your browser opens Google's consent page. Calendar access is requested first; Gmail access is a separate, optional grant per account.",
                ))
                .when(connected, |element| {
                    element.child(banner(Tone::Info, "icons/check.svg", "Account connected."))
                })
                .when_some(
                    match &self.sign_in {
                        SignInState::Message(message) => Some(message.clone()),
                        _ => None,
                    },
                    |element, message| element.child(muted_text(message)),
                )
                .child(
                    div()
                        .mt_4()
                        .flex()
                        .gap_2()
                        .when(!connected, |element| {
                            element.child(
                                primary_button("first-run-connect", "Connect Google").on_click(
                                    context.listener(|app, _, _, context| {
                                        app.handle.connect();
                                        context.notify();
                                    }),
                                ),
                            )
                        })
                        .when(connected, |element| {
                            element.child(primary_button("first-run-done", "Open Brief").on_click(
                                context.listener(|app, _, _, context| app.finish_first_run(context)),
                            ))
                        }),
                ),
        };

        div()
            .id("first-run")
            .absolute()
            .inset_0()
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(palette.background))
            .child(
                card()
                    .w(px(520.0))
                    .p_8()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(mark)
                            .child(progress),
                    )
                    .child(body)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon("icons/lock.svg", 13.0, palette.muted))
                            .child(muted_text(
                                "Tokens and the client secret stay in Windows Credential Manager.",
                            ))
                            .child(div().flex_1())
                            .child(
                                ghost_button("first-run-skip", "Skip for now").on_click(
                                    context.listener(|app, _, _, context| {
                                        app.finish_first_run(context)
                                    }),
                                ),
                            ),
                    ),
            )
            .child(self.window_controls())
    }
}
