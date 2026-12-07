//! The Turn on Mail step: a modal over the Settings page (also during setup) that explains
//! the extra Google permission, hands over to the browser and shows how it ended. Gmail access is a
//! separate grant per account. The service tags every attempt with a [`ConsentAttemptId`]; the
//! modal follows only its own attempt, so a late update of an earlier one is ignored.

use super::accounts::sign_in_blocked;
use super::*;
use crate::service::{ConsentAttemptId, ConsentOutcome, ConsentProgress, ConsentUpdate};
use crate::theme::{HEADER_HEIGHT, RADIUS_XL};
use crate::widgets::{
    button, disabled_because, ghost_button, isolate, overlay_shadow, primary_button,
};

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Ask,
    /// Continue was pressed; the browser step is running or about to open.
    Waiting,
    /// The attempt ended without Mail turning on; the text says why.
    Denied(String),
    /// Another sign-in holds the browser step; nothing was started.
    Busy,
}

/// One open consent step for one account.
pub(super) struct Consent {
    pub(super) account_id: String,
    /// The attempt this step started; `None` until Continue is pressed.
    pub(super) attempt: Option<ConsentAttemptId>,
    pub(super) stage: Stage,
}

/// What an update does to the open step.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Show(Stage),
    Close,
}

/// How a progress report of the step's own attempt changes the dialog.
pub(super) fn next_for(progress: &ConsentProgress) -> Next {
    match progress {
        ConsentProgress::Waiting => Next::Show(Stage::Waiting),
        ConsentProgress::Finished(ConsentOutcome::Granted(_)) => Next::Close,
        ConsentProgress::Finished(ConsentOutcome::Failed(text)) => {
            Next::Show(Stage::Denied(text.clone()))
        }
        ConsentProgress::Finished(ConsentOutcome::Busy) => Next::Show(Stage::Busy),
    }
}

impl Shell {
    /// Opens the Turn on Mail step for `account_id` and moves the keyboard to the window, so Escape
    /// reaches it from whatever had the focus.
    pub(super) fn open_mail_consent(
        &mut self,
        account_id: String,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.consent = Some(Consent {
            account_id,
            attempt: None,
            stage: Stage::Ask,
        });
        self.focus.focus(window, context);
        context.notify();
    }

    /// Demo only: the step over the first account in the stage a screenshot needs.
    pub(super) fn open_demo_consent(
        &mut self,
        stage: &str,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let account_id = self
            .snapshot
            .accounts
            .iter()
            .find(|account| !account.mail_active())
            .or(self.snapshot.accounts.first())
            .map(|account| account.account_id.clone())
            .unwrap_or_default();
        self.open_mail_consent(account_id, window, context);
        if let Some(consent) = &mut self.consent {
            consent.stage = match stage {
                "waiting" => Stage::Waiting,
                "denied" => Stage::Denied("Google did not grant Gmail access.".into()),
                "busy" => Stage::Busy,
                _ => Stage::Ask,
            };
        }
    }

    /// Closes the step; a browser sign-in it started is cancelled first.
    pub(super) fn cancel_consent(&mut self) {
        if let Some(consent) = self.consent.take()
            && consent.attempt.is_some()
            && consent.stage == Stage::Waiting
        {
            self.handle.cancel_connect();
        }
    }

    /// Applies the service's tagged updates: only the open step's own attempt counts.
    pub(super) fn handle_consent_updates(
        &mut self,
        updates: Vec<ConsentUpdate>,
        context: &mut Context<Self>,
    ) {
        for update in updates {
            let Some(consent) = &mut self.consent else {
                continue;
            };
            if consent.attempt != Some(update.attempt) {
                continue;
            }
            match next_for(&update.progress) {
                Next::Show(stage) => consent.stage = stage,
                Next::Close => self.consent = None,
            }
            context.notify();
        }
    }

    /// Sends the account to Google for the Gmail grant.
    pub(super) fn continue_consent(&mut self, context: &mut Context<Self>) {
        if let Some(consent) = &mut self.consent {
            consent.attempt = Some(self.handle.connect_mail_attempt(consent.account_id.clone()));
            consent.stage = Stage::Waiting;
        }
        context.notify();
    }

    fn fact(label: &'static str, value: SharedString) -> Div {
        div()
            .flex()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(96.0))
                    .flex_shrink_0()
                    .text_color(rgb(p().muted))
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(value))
    }

    /// The modal over the page, or nothing while no step is open.
    pub(super) fn consent_view(&self, context: &mut Context<Self>) -> Option<AnyElement> {
        let consent = self.consent.as_ref()?;
        let palette = p();
        let email = self
            .snapshot
            .accounts
            .iter()
            .find(|account| account.account_id == consent.account_id)
            .map(|account| account.email.clone())
            .unwrap_or_default();
        let configured = self.snapshot.configured || self.demo;
        let title = |text: &'static str| {
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        let body = |text: SharedString| {
            div()
                .mt(px(6.0))
                .line_height(px(20.0))
                .text_color(rgb(palette.muted))
                .child(text)
        };
        let actions = || div().mt(px(18.0)).flex().justify_end().gap(px(8.0));
        let close = |id: &'static str| {
            button(id, "Close").on_click(context.listener(|app, _, _, context| {
                app.cancel_consent();
                context.notify();
            }))
        };
        let retry = primary_button("consent-retry", "Try again")
            .on_click(context.listener(|app, _, _, context| app.continue_consent(context)));
        let content = match &consent.stage {
            Stage::Ask => {
                let go = primary_button("consent-continue", "Continue in browser");
                let go = match sign_in_blocked(self.sign_in == SignInState::Waiting, configured) {
                    None => go.on_click(
                        context.listener(|app, _, _, context| app.continue_consent(context)),
                    ),
                    Some(reason) => disabled_because(go, reason),
                };
                div()
                    .child(title("Turn on Mail?"))
                    .child(body(
                        "Google asks you to allow one more permission in your browser.".into(),
                    ))
                    .child(
                        div()
                            .mt(px(14.0))
                            .px(px(14.0))
                            .py(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .rounded(px(RADIUS_XL))
                            .border_1()
                            .border_color(rgb(palette.border_subtle))
                            .text_size(px(12.5))
                            .child(Self::fact("Permission", "Read and organize Gmail".into()))
                            .child(Self::fact("Account", email.into())),
                    )
                    .child(
                        actions()
                            .child(
                                button("consent-cancel", "Cancel").on_click(context.listener(
                                    |app, _, _, context| {
                                        app.cancel_consent();
                                        context.notify();
                                    },
                                )),
                            )
                            .child(go),
                    )
            }
            Stage::Waiting => div()
                .child(title("Finish in your browser"))
                .child(body(
                    "Choose your account and allow Gmail access. This updates by itself.".into(),
                ))
                .child(
                    div()
                        .mt(px(10.0))
                        .text_size(px(12.0))
                        .text_color(rgb(palette.muted))
                        .child("Returns to 127.0.0.1 (this PC only)"),
                )
                .child(
                    actions().child(ghost_button("consent-cancel", "Cancel").on_click(
                        context.listener(|app, _, _, context| {
                            app.cancel_consent();
                            context.notify();
                        }),
                    )),
                ),
            Stage::Denied(message) => div()
                .child(title("Mail wasn't turned on"))
                .child(body(message.clone().into()))
                .child(actions().child(close("consent-close")).child(retry)),
            Stage::Busy => div()
                .child(title("Another sign-in is in progress"))
                .child(body(
                    "Finish or cancel the sign-in that is open in your browser, then try again."
                        .into(),
                ))
                .child(actions().child(close("consent-close")).child(retry)),
        };

        Some(
            isolate(div().id("consent-overlay").absolute().inset_0())
                .bg(crate::theme::scrim())
                .pt(px(HEADER_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("consent-dialog")
                        .debug_selector(|| "consent-dialog".into())
                        .occlude()
                        .w(px(440.0))
                        .max_w_full()
                        .p(px(20.0))
                        .rounded(px(RADIUS_XL))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.popover))
                        .shadow(overlay_shadow())
                        .text_size(px(13.0))
                        .child(content),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Next, Stage, next_for};
    use crate::service::{ConsentOutcome, ConsentProgress};
    use core::prelude::v1::test;

    #[test]
    fn each_progress_report_maps_to_one_dialog_state() {
        assert_eq!(
            next_for(&ConsentProgress::Waiting),
            Next::Show(Stage::Waiting)
        );
        assert_eq!(
            next_for(&ConsentProgress::Finished(ConsentOutcome::Granted(
                "ok".into()
            ))),
            Next::Close
        );
        assert_eq!(
            next_for(&ConsentProgress::Finished(ConsentOutcome::Failed(
                "no".into()
            ))),
            Next::Show(Stage::Denied("no".into()))
        );
        assert_eq!(
            next_for(&ConsentProgress::Finished(ConsentOutcome::Busy)),
            Next::Show(Stage::Busy)
        );
    }
}
