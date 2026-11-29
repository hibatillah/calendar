//! The compose panel: new message, reply, reply all and forward. Send stays disabled until the
//! first-release checks pass (`SENDING_ENABLED`); everything else in the form works.

use super::mailbox::plain_text;
use super::settings::SENDING_ENABLED;
use super::*;
use crate::mail::Compose;
use crate::widgets::{
    Tone, banner, chip, disabled, ghost_button, icon, kbd_on_accent, muted_text, nav_button,
    overlay_shadow, small_primary_button_with,
};
use brief_mail::ComposeDraft;
use gpui_kit::component::input::{Textarea, TextareaState};

impl Shell {
    /// Opens the panel with `draft` filled in, or empty from the first account with Mail on.
    pub(super) fn open_compose(
        &mut self,
        draft: Option<ComposeDraft>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let default_account = self
            .mail
            .accounts
            .iter()
            .find(|account| account.active)
            .map(|account| account.account_id.clone());
        let Some(default_account) = default_account else {
            return;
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
        if all && let Some(body) = &self.mail.body {
            draft.cc = body
                .cc
                .split([',', ';'])
                .map(|address| address.trim().to_owned())
                .filter(|address| !address.is_empty())
                .collect();
        }
        self.open_compose(Some(draft), window, context);
    }

    pub(super) fn compose_forward(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let (Some(message), Some(body)) = (
            self.mail.selected_message().cloned(),
            self.mail.body.clone(),
        ) else {
            return;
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
        let can_send = draft.can_send() && SENDING_ENABLED;
        let senders: Vec<_> = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active)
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
                .child(div().w(px(52.0)).flex_shrink_0().child(muted_text(label)))
                .child(div().flex_1().min_w_0().child(content))
        };
        let send = small_primary_button_with(
            "compose-send",
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon("icons/send.svg", 14.0, palette.accent_foreground))
                .child("Send")
                .child(kbd_on_accent("Ctrl Enter")),
        );

        div()
            .id("compose")
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .absolute()
            .right(px(24.0))
            .bottom(px(20.0))
            .w(px(520.0))
            .h(px(520.0))
            .flex()
            .flex_col()
            .rounded(px(12.0))
            .overflow_hidden()
            .bg(rgb(palette.surface))
            .border_1()
            .border_color(rgb(palette.border))
            .shadow(overlay_shadow())
            .child(
                div()
                    .h(px(40.0))
                    .pl_4()
                    .pr_2()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .bg(rgb(palette.hover))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if draft.subject.trim().is_empty() {
                                "New message".to_owned()
                            } else {
                                draft.subject.clone()
                            }),
                    )
                    .child(nav_button("compose-close", "icons/x.svg", 14.0).on_click(
                        context.listener(|app, _, window, context| {
                            app.mail.compose = None;
                            app.focus.focus(window, context);
                            context.notify();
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
                    "Sending is turned off in this build. Drafts stay on this screen only.",
                )))
            })
            .child(
                div()
                    .h(px(48.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .when(draft.to.is_empty(), |element| {
                        element.child(chip("Add a recipient"))
                    })
                    .when_some(compose.notice.clone(), |element, notice| {
                        element.child(muted_text(notice))
                    })
                    .child(div().flex_1())
                    .child(
                        ghost_button("compose-discard", "Discard").on_click(context.listener(
                            |app, _, window, context| {
                                app.mail.compose = None;
                                app.focus.focus(window, context);
                                context.notify();
                            },
                        )),
                    )
                    .child(if can_send {
                        send.on_click(context.listener(|app, _, _, context| {
                            if let Some(compose) = &mut app.mail.compose {
                                compose.notice = Some("Sending is not implemented yet.".into());
                            }
                            context.notify();
                        }))
                    } else {
                        disabled(send)
                    }),
            )
            .into_any_element()
    }
}
