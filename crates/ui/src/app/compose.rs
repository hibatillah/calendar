//! The compose panel: new message, reply, reply all and forward, and what comes back from the
//! service (a body, a send, a draft). Send and Save draft stay disabled until the first-release
//! checks pass (`SENDING_ENABLED`); everything else in the form works.

use super::mailbox::plain_text;
use super::settings::SENDING_ENABLED;
use super::*;
use crate::mail::Compose;
use crate::service::MailEvent;
use crate::theme::{HEADER_HEIGHT, RADIUS_XL};
use crate::widgets::{
    Tone, banner, chip, disabled_because, ghost_button, icon, icon_button_tinted, muted_text,
    nav_button, overlay_shadow, primary_button_with,
};
use brief_mail::ComposeDraft;
use brief_sync::{SendError, SendRequest};
use gpui_kit::component::input::{Textarea, TextareaState};

impl Shell {
    /// Opens the panel with `draft` filled in, or empty from the first account with Mail on.
    pub(super) fn open_compose(
        &mut self,
        draft: Option<ComposeDraft>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if self.mail.compose.is_some() && !self.compose_is_empty(context) {
            self.mail.notice =
                Some("Send or discard the message you are writing before starting another.".into());
            return context.notify();
        }
        // A reply or forward is written from the account that received the message; it never
        // quietly switches to another sender.
        if let Some(requested) = draft
            .as_ref()
            .filter(|draft| !draft.from_account_id.is_empty())
            && !self
                .mail
                .account(&requested.from_account_id)
                .is_some_and(|account| account.can_send())
        {
            let email = self
                .mail
                .account(&requested.from_account_id)
                .map_or("that account", |account| account.email.as_str())
                .to_owned();
            self.mail.notice = Some(format!(
                "Reconnect {email} before writing from it. Mail is not sent from another account."
            ));
            return context.notify();
        }
        let default_account = self
            .mail
            .accounts
            .iter()
            .find(|account| account.can_send())
            .map(|account| account.account_id.clone());
        let Some(default_account) = default_account else {
            self.mail.notice = Some(
                "No account can send mail yet. Add Gmail access or reconnect an account in Settings."
                    .into(),
            );
            return context.notify();
        };
        let draft = draft.unwrap_or_else(|| ComposeDraft {
            from_account_id: default_account.clone(),
            ..ComposeDraft::default()
        });
        let input = |window: &mut Window,
                     context: &mut Context<Self>,
                     placeholder: &'static str,
                     value: String| {
            context.new(|context| {
                let mut state = InputState::new(window, context).placeholder(placeholder);
                state.set_value(value, window, context);
                state
            })
        };
        let to = input(window, context, "name@example.com", draft.to.join(", "));
        let cc = input(window, context, "Cc", draft.cc.join(", "));
        let subject = input(window, context, "Subject", draft.subject.clone());
        let body = context.new(|context| {
            let mut state = TextareaState::new(window, context).rows(12);
            state.set_value(draft.body.clone(), window, context);
            state
        });
        for input in [&to, &cc, &subject] {
            context
                .observe(input, |_, _, context| context.notify())
                .detach();
        }
        context
            .observe(&body, |_, _, context| context.notify())
            .detach();
        let show_cc = !draft.cc.is_empty();
        self.mail.compose = Some(Compose {
            from_account_id: if draft.from_account_id.is_empty() {
                default_account
            } else {
                draft.from_account_id
            },
            to: to.clone(),
            cc,
            subject,
            body,
            show_cc,
            reply_to: None,
            in_flight: None,
            unknown_send: false,
            confirm_discard: false,
            notice: None,
        });
        to.focus_handle(context).focus(window, context);
        context.notify();
    }

    pub(super) fn compose_reply(
        &mut self,
        all: bool,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let Some(message) = self.mail.selected_message().cloned() else {
            return;
        };
        let mut draft =
            ComposeDraft::reply(&message.from_address, &message.subject, &message.account_id);
        let reply_to = message.message_key.clone();
        if all && self.mail.ready_body().is_none() {
            // The Cc list is in the body; replying to everyone without it would drop people.
            self.mail.notice =
                Some("The message is still loading. Try Reply all again in a moment.".into());
            return context.notify();
        }
        if all && let Some(body) = self.mail.ready_body() {
            draft.cc = body
                .cc
                .split([',', ';'])
                .map(|address| address.trim().to_owned())
                .filter(|address| !address.is_empty())
                .collect();
        }
        self.open_compose(Some(draft), window, context);
        if let Some(compose) = &mut self.mail.compose {
            compose.reply_to = Some(reply_to);
        }
    }

    pub(super) fn compose_forward(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let (Some(message), Some(body)) = (
            self.mail.selected_message().cloned(),
            self.mail.ready_body().cloned(),
        ) else {
            self.mail.notice =
                Some("The message is still loading. Try Forward again in a moment.".into());
            return context.notify();
        };
        let subject = if message.subject.to_lowercase().starts_with("fwd:") {
            message.subject.clone()
        } else {
            format!("Fwd: {}", message.subject)
        };
        let draft = ComposeDraft {
            from_account_id: message.account_id.clone(),
            subject,
            body: format!(
                "\n\n---------- Forwarded message ----------\nFrom: {} <{}>\nSubject: {}\n\n{}",
                message.from_name,
                message.from_address,
                message.subject,
                plain_text(&body)
            ),
            ..ComposeDraft::default()
        };
        self.open_compose(Some(draft), window, context);
    }

    pub(super) fn compose_view(&self, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        let Some(compose) = self.mail.compose.as_ref() else {
            return div().into_any_element();
        };
        let draft = self.mail.draft(context).unwrap_or_default();
        let sender_ready = self
            .mail
            .account(&compose.from_account_id)
            .is_some_and(|account| account.can_send());
        let idle = compose.in_flight.is_none();
        let send_blocked = blocked_reason(
            (SENDING_ENABLED, idle, sender_ready),
            (draft.can_send(), "Add a valid recipient first"),
        );
        let save_blocked = blocked_reason(
            (SENDING_ENABLED, idle, sender_ready),
            (
                !draft.to.is_empty()
                    || !draft.subject.trim().is_empty()
                    || !draft.body.trim().is_empty(),
                "Write something first",
            ),
        );
        let send_label = if !idle {
            "Sending…"
        } else if compose.unknown_send {
            "Send again"
        } else {
            "Send"
        };
        let senders: Vec<_> = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.can_send())
            .collect();
        let row = |label: &'static str, content: AnyElement| {
            div()
                .min_h(px(36.0))
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .border_b_1()
                .border_color(rgb(palette.border))
                .text_size(px(13.0))
                .child(
                    div()
                        .w(px(52.0))
                        .flex_shrink_0()
                        .text_color(rgb(palette.muted))
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let send = primary_button_with(
            "compose-send",
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon("icons/send.svg", 14.0, palette.on_primary))
                .child(send_label),
        );

        let dialog = div()
            .debug_selector(|| "compose-dialog".into())
            .w(px(680.0))
            .max_w_full()
            .h(px(580.0))
            .max_h_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_XL))
            .overflow_hidden()
            .bg(rgb(palette.popover))
            .border_1()
            .border_color(rgb(palette.border))
            .shadow(overlay_shadow())
            .child(
                div()
                    .h(px(48.0))
                    .pl(px(16.0))
                    .pr(px(12.0))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(if draft.subject.trim().is_empty() {
                                "New message".to_owned()
                            } else {
                                draft.subject.clone()
                            }),
                    )
                    .child(nav_button("compose-close", "icons/x.svg", 14.0).on_click(
                        context.listener(|app, _, window, context| {
                            app.request_discard(window, context)
                        }),
                    )),
            )
            .child(row(
                "From",
                div()
                    .flex()
                    .gap_2()
                    .children(senders.iter().map(|account| {
                        let account_id = account.account_id.clone();
                        let selected = compose.from_account_id == account.account_id;
                        crate::widgets::segment(
                            SharedString::from(format!("from-{}", account.account_id)),
                            account.email.clone(),
                            selected,
                        )
                        .when(selected, |element| {
                            element.border_1().border_color(rgb(account.color))
                        })
                        .on_click(context.listener(
                            move |app, _, _, context| {
                                if let Some(compose) = &mut app.mail.compose {
                                    compose.from_account_id = account_id.clone();
                                }
                                context.notify();
                            },
                        ))
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "To",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&compose.to).appearance(false)),
                    )
                    .when(!compose.show_cc, |element| {
                        element.child(ghost_button("compose-add-cc", "Cc").on_click(
                            context.listener(|app, _, _, context| {
                                if let Some(compose) = &mut app.mail.compose {
                                    compose.show_cc = true;
                                }
                                context.notify();
                            }),
                        ))
                    })
                    .into_any_element(),
            ))
            .when(compose.show_cc, |element| {
                element.child(row(
                    "Cc",
                    div()
                        .child(Input::new(&compose.cc).appearance(false))
                        .into_any_element(),
                ))
            })
            .child(row(
                "Subject",
                div()
                    .child(Input::new(&compose.subject).appearance(false))
                    .into_any_element(),
            ))
            .child(
                div()
                    .id("compose-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .py_2()
                    .child(Textarea::new(&compose.body).appearance(false).h_full()),
            )
            .when(!SENDING_ENABLED, |element| {
                element.child(div().px_4().pb_2().child(banner(
                    Tone::Warning,
                    "icons/lock.svg",
                    "Sending and saving drafts are turned off in this build. Nothing leaves this screen.",
                )))
            })
            .child(
                div()
                    .h(px(52.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .child(disabled_because(
                        icon_button_tinted("compose-attach", "icons/paperclip.svg", palette.muted),
                        "Attachments are not supported yet",
                    ))
                    .child(
                        div()
                            .h(px(18.0))
                            .px(px(6.0))
                            .flex()
                            .items_center()
                            .rounded(px(4.0))
                            .bg(rgb(crate::theme::mix(
                                crate::theme::SUNLIGHT,
                                palette.background,
                                0.4,
                            )))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.foreground))
                            .child("1b"),
                    )
                    .when(draft.to.is_empty(), |element| {
                        element.child(chip("Add a recipient"))
                    })
                    .when_some(compose.notice.clone(), |element, notice| {
                        element.child(muted_text(notice))
                    })
                    .child(div().flex_1())
                    .child(match save_blocked {
                        None => ghost_button("compose-save-draft", "Save draft").on_click(
                            context.listener(|app, _, _, context| app.compose_save_draft(context)),
                        ),
                        Some(reason) => disabled_because(
                            ghost_button("compose-save-draft", "Save draft"),
                            reason,
                        ),
                    })
                    .child(
                        ghost_button(
                            "compose-discard",
                            if compose.confirm_discard {
                                "Discard draft?"
                            } else {
                                "Discard"
                            },
                        )
                        .on_click(context.listener(|app, _, window, context| {
                            app.request_discard(window, context)
                        })),
                    )
                    .child(match send_blocked {
                        None => send.on_click(
                            context.listener(|app, _, _, context| app.compose_send(context)),
                        ),
                        Some(reason) => disabled_because(send, reason),
                    }),
            );

        div()
            .id("compose")
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .absolute()
            .inset_0()
            // The header band stays clear: the shell draws the drag strip and window controls there.
            .pt(px(HEADER_HEIGHT + 8.0))
            .px(px(12.0))
            .pb(px(12.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(crate::theme::scrim())
            .child(dialog)
            .into_any_element()
    }
}

/// Why a compose action is off, for its tooltip: the build, a send in flight, an account that
/// cannot send, then the action's own `(ready, reason)`.
fn blocked_reason(
    (enabled, idle, sender_ready): (bool, bool, bool),
    (ready, reason): (bool, &'static str),
) -> Option<&'static str> {
    if !enabled {
        Some("Sending and saving drafts are turned off in this build")
    } else if !idle {
        Some("A send is already in progress")
    } else if !sender_ready {
        Some("This account has no Gmail send access")
    } else if !ready {
        Some(reason)
    } else {
        None
    }
}

/// What the user is told about a send that did not complete.
fn send_failure_text(error: &SendError) -> String {
    match error {
        SendError::Unknown => "Brief could not confirm that this message was sent. Check Sent in Gmail before sending it again."
            .into(),
        other => other.to_string(),
    }
}

impl Shell {
    /// Starts one send attempt with a new operation id. Callers check `SENDING_ENABLED`; the id is
    /// never reused, so an answer of `SendError::Unknown` cannot lead to a second send of the same
    /// attempt.
    pub(super) fn compose_send(&mut self, context: &mut Context<Self>) {
        self.compose_submit(false, context);
    }

    pub(super) fn compose_save_draft(&mut self, context: &mut Context<Self>) {
        self.compose_submit(true, context);
    }

    fn compose_submit(&mut self, as_draft: bool, context: &mut Context<Self>) {
        let Some(draft) = self.mail.draft(context) else {
            return;
        };
        let Some(compose) = &mut self.mail.compose else {
            return;
        };
        if compose.in_flight.is_some() {
            return;
        }
        if self.demo {
            compose.notice = Some("Demo mode does not send or save mail.".into());
            return context.notify();
        }
        if !as_draft && !draft.can_send() {
            compose.notice = Some("Add a recipient and a subject or a message.".into());
            return context.notify();
        }
        let operation_id = uuid::Uuid::new_v4().to_string();
        compose.in_flight = Some(operation_id.clone());
        compose.notice = None;
        let request = SendRequest {
            account_id: draft.from_account_id.clone(),
            operation_id,
            draft,
            reply_to: compose.reply_to.clone(),
        };
        tracing::info!(
            action = if as_draft {
                "mail_draft_requested"
            } else {
                "mail_send_requested"
            },
            operation_id = %request.operation_id
        );
        if as_draft {
            self.handle.save_mail_draft(request);
        } else {
            self.handle.send_mail(request);
        }
        context.notify();
    }

    /// Applies what the service reported: a body, a finished send or draft, new Inbox mail.
    pub(super) fn handle_mail_events(
        &mut self,
        events: Vec<MailEvent>,
        context: &mut Context<Self>,
    ) {
        for event in events {
            match event {
                MailEvent::Body {
                    message_key,
                    result,
                } => self.mail.body_arrived(&message_key, result),
                MailEvent::Sent(outcome) => {
                    self.finish_send(&outcome.operation_id, outcome.outcome.map(|_| ()))
                }
                MailEvent::DraftSaved {
                    operation_id,
                    result,
                } => self.finish_draft(&operation_id, result),
                MailEvent::NewInbox(arrived) => {
                    self.mail.notice = Some(match (arrived.count, arrived.messages.first()) {
                        (1, Some(item)) => format!("New mail from {}: {}", item.from, item.subject),
                        (count, Some(item)) => format!(
                            "{count} new messages. Latest from {}: {}",
                            item.from, item.subject
                        ),
                        (count, None) => format!("{count} new messages."),
                    });
                }
            }
        }
        context.notify();
    }

    fn compose_owns(&self, operation_id: &str) -> bool {
        self.mail
            .compose
            .as_ref()
            .is_some_and(|compose| compose.in_flight.as_deref() == Some(operation_id))
    }

    fn finish_send(&mut self, operation_id: &str, outcome: Result<(), SendError>) {
        let owns = self.compose_owns(operation_id);
        tracing::info!(
            action = "mail_send_finished",
            operation_id,
            ok = outcome.is_ok(),
            unknown = matches!(outcome, Err(SendError::Unknown))
        );
        match outcome {
            Ok(()) => {
                if owns {
                    self.mail.compose = None;
                }
                self.mail.notice =
                    Some("Message sent. It shows in Sent after the next sync.".into());
            }
            Err(error) if owns => {
                if let Some(compose) = &mut self.mail.compose {
                    compose.in_flight = None;
                    compose.unknown_send = matches!(error, SendError::Unknown);
                    compose.notice = Some(send_failure_text(&error));
                }
            }
            Err(error) => self.mail.notice = Some(send_failure_text(&error)),
        }
    }

    fn finish_draft(&mut self, operation_id: &str, result: Result<String, String>) {
        let owns = self.compose_owns(operation_id);
        match result {
            Ok(_) => {
                if owns {
                    self.mail.compose = None;
                }
                self.mail.notice = Some("Draft saved to Gmail.".into());
            }
            Err(reason) => {
                let text = format!("The draft was not saved: {reason}");
                match &mut self.mail.compose {
                    Some(compose) if owns => {
                        compose.in_flight = None;
                        compose.notice = Some(text);
                    }
                    _ => self.mail.notice = Some(text),
                }
            }
        }
    }
}

impl Shell {
    /// Nothing typed yet: the form can be closed without asking.
    pub(super) fn compose_is_empty(&self, context: &App) -> bool {
        self.mail.draft(context).is_none_or(|draft| {
            draft.to.is_empty()
                && draft.cc.is_empty()
                && draft.subject.trim().is_empty()
                && draft.body.trim().is_empty()
        })
    }

    /// Closes the form. A draft with text is only thrown away on the second request, so one stray
    /// click or Escape never loses it.
    pub(super) fn request_discard(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let confirmed = self
            .mail
            .compose
            .as_ref()
            .is_some_and(|compose| compose.confirm_discard);
        if self.compose_is_empty(context) || confirmed {
            self.mail.compose = None;
            self.focus.focus(window, context);
        } else if let Some(compose) = &mut self.mail.compose {
            compose.confirm_discard = true;
            compose.notice = Some("Discard this draft? Press Discard (or Esc) again.".into());
        }
        context.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::blocked_reason;
    use core::prelude::v1::test;

    #[test]
    fn a_blocked_compose_action_always_says_why() {
        let ready = (true, "Add a valid recipient first");
        assert_eq!(blocked_reason((true, true, true), ready), None);
        assert!(
            blocked_reason((false, true, true), ready)
                .unwrap()
                .contains("turned off")
        );
        assert!(
            blocked_reason((true, false, true), ready)
                .unwrap()
                .contains("in progress")
        );
        assert!(
            blocked_reason((true, true, false), ready)
                .unwrap()
                .contains("send access")
        );
        assert_eq!(
            blocked_reason((true, true, true), (false, "Add a valid recipient first")),
            Some("Add a valid recipient first")
        );
    }
}
