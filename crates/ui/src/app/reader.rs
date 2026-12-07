//! The Mail reader: focused (replaces the list) or the right pane of the three-pane layout, plus
//! its More menu. Message actions with no Gmail write path stay disabled for Gmail mail.

use super::mailbox::{MORE_MENU_RIGHT, render_block, size_label};
use super::preferences::MailLayout;
use super::*;
use crate::mail::BodyState;
use crate::widgets::{
    Tone, disabled_because, empty_state, icon, icon_button_tinted, kbd, muted_text,
    small_outline_button, tip,
};
use brief_mail::{Block, MessageBody, MessageSummary, Span};

/// Width of the reading column in the focused layout.
const ARTICLE_WIDTH: f32 = 760.0;

/// Up to two initials of a sender name: "Rina Putri" gives RP.
fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .filter(|letter| letter.is_alphanumeric())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();

    if letters.is_empty() {
        "?".into()
    } else {
        letters
    }
}

/// A neutral round avatar with the sender's initials.
fn avatar(name: &str, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(p().hover))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.37))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials(name))
}

/// A small chip below the subject: the account, the folder, a label.
fn subject_chip(text: impl Into<SharedString>, bordered: bool) -> Div {
    let palette = p();

    div()
        .h(px(if bordered { 18.0 } else { 20.0 }))
        .px(px(if bordered { 6.0 } else { 7.0 }))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(crate::theme::RADIUS_SM))
        .text_size(px(if bordered { 11.0 } else { 11.5 }))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(palette.muted))
        .when(bordered, |element| {
            element.border_1().border_color(rgb(palette.border))
        })
        .when(!bordered, |element| element.bg(rgb(palette.hover)))
        .child(text.into())
}

impl Shell {
    /// One 30 px icon button of a reader toolbar: with a tooltip and the action, or, when
    /// `off_reason` is set, drawn disabled with that reason.
    #[allow(clippy::too_many_arguments)]
    fn toolbar_button(
        &self,
        id: &'static str,
        path: &'static str,
        tint: u32,
        tooltip: &'static str,
        off_reason: Option<&'static str>,
        context: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let button = icon_button_tinted(id, path, tint);
        match off_reason {
            None => tip(button, tooltip).on_click(
                context.listener(move |app, _, window, context| action(app, window, context)),
            ),
            Some(reason) => disabled_because(button, reason),
        }
    }

    fn toolbar_separator() -> Div {
        div()
            .w(px(1.0))
            .h(px(18.0))
            .mx(px(3.0))
            .flex_shrink_0()
            .bg(rgb(p().border))
    }

    /// The reader's actions as header controls: archive, trash, unread, labels, star, then (in the
    /// focused layout) newer, older and More, or (in the pane) reply all, forward and expand.
    /// Actions with no Gmail write path stay disabled with their reason.
    pub(super) fn reader_actions(
        &self,
        message: &MessageSummary,
        query: &str,
        context: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = p();
        let pane = self.preferences.mail_layout == MailLayout::ThreePane;
        let keeps_changes = self.mail.local_actions();
        let off = |reason: &'static str| (!keeps_changes).then_some(reason);
        let (place, total) = self.mail.position(query);
        let (newer_off, older_off) = match place {
            Some(place) => (
                (place <= 1).then_some("This is the newest message"),
                (place >= total).then_some("This is the oldest message"),
            ),
            None => (
                Some("Newer: not in this list"),
                Some("Older: not in this list"),
            ),
        };
        let mut actions: Vec<AnyElement> = vec![
            self.toolbar_button(
                "mail-archive",
                "icons/archive.svg",
                palette.muted,
                "Archive (E)",
                off("Archive: not synced to Gmail yet"),
                context,
                |app, _, context| app.mail_archive(context),
            )
            .into_any_element(),
            self.toolbar_button(
                "mail-trash",
                "icons/trash.svg",
                palette.muted,
                "Move to Trash (#)",
                off("Trash: not synced to Gmail yet"),
                context,
                |app, _, context| app.mail_trash(context),
            )
            .into_any_element(),
            self.toolbar_button(
                "mail-unread",
                "icons/mail.svg",
                palette.muted,
                "Mark as unread (U)",
                off("Mark as unread: not synced to Gmail yet"),
                context,
                |app, _, context| app.mail_mark_unread(context),
            )
            .into_any_element(),
            self.toolbar_button(
                "mail-labels",
                "icons/tag.svg",
                palette.muted,
                "Labels (L)",
                Some("Labels: Brief cannot change Gmail labels yet"),
                context,
                |_, _, _| {},
            )
            .into_any_element(),
            self.toolbar_button(
                "mail-star",
                "icons/star.svg",
                if message.starred {
                    crate::theme::SUNLIGHT
                } else {
                    palette.muted
                },
                "Star (S)",
                off("Star: not synced to Gmail yet"),
                context,
                |app, _, context| app.mail_toggle_star(context),
            )
            .into_any_element(),
            Self::toolbar_separator().into_any_element(),
        ];
        if pane {
            actions.push(
                self.toolbar_button(
                    "mail-reply-all",
                    "icons/reply-all.svg",
                    palette.muted,
                    "Reply all (A)",
                    None,
                    context,
                    |app, window, context| app.compose_reply(true, window, context),
                )
                .into_any_element(),
            );
            actions.push(
                self.toolbar_button(
                    "mail-forward",
                    "icons/forward.svg",
                    palette.muted,
                    "Forward (F)",
                    None,
                    context,
                    |app, window, context| app.compose_forward(window, context),
                )
                .into_any_element(),
            );
            actions.push(
                tip(
                    icon_button_tinted("mail-expand", "icons/maximize-2.svg", palette.muted),
                    "Open in focused view",
                )
                .on_click(context.listener(|app, _, _, context| {
                    app.set_mail_layout(MailLayout::Focused, context)
                }))
                .into_any_element(),
            );
            actions.push(Self::toolbar_separator().into_any_element());
        } else {
            actions.push(
                self.toolbar_button(
                    "mail-reply-all",
                    "icons/reply-all.svg",
                    palette.muted,
                    "Reply all (A)",
                    None,
                    context,
                    |app, window, context| app.compose_reply(true, window, context),
                )
                .into_any_element(),
            );
            actions.push(
                self.toolbar_button(
                    "mail-forward",
                    "icons/forward.svg",
                    palette.muted,
                    "Forward (F)",
                    None,
                    context,
                    |app, window, context| app.compose_forward(window, context),
                )
                .into_any_element(),
            );
            actions.push(
                self.toolbar_button(
                    "mail-newer",
                    "icons/chevron-up.svg",
                    palette.muted,
                    "Newer message (K)",
                    newer_off,
                    context,
                    |app, _, context| app.mail_step(-1, context),
                )
                .into_any_element(),
            );
            actions.push(
                self.toolbar_button(
                    "mail-older",
                    "icons/chevron-down.svg",
                    palette.muted,
                    "Older message (J)",
                    older_off,
                    context,
                    |app, _, context| app.mail_step(1, context),
                )
                .into_any_element(),
            );
            actions.push(
                tip(
                    icon_button_tinted("mail-more", "icons/ellipsis.svg", palette.muted),
                    "More actions",
                )
                .debug_selector(|| "mail-more".into())
                .when(self.mail.more_open, |element| {
                    element.bg(rgb(palette.hover))
                })
                .on_click(context.listener(|app, _, _, context| {
                    app.mail.more_open = !app.mail.more_open;
                    context.notify();
                }))
                .into_any_element(),
            );
        }

        actions
    }

    /// The More menu of the focused reader. Entries that need a Gmail write path, a file or a
    /// permission Brief does not ask for are drawn disabled.
    pub(super) fn more_menu(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let keeps_changes = self.mail.local_actions();
        let sender = self
            .mail
            .selected_message()
            .map(|message| message.from_name.clone())
            .unwrap_or_default();
        // (id, icon, label, key hint, note, enabled, destructive)
        type Item = (
            &'static str,
            &'static str,
            String,
            &'static str,
            &'static str,
            bool,
            bool,
        );
        let items: [Option<Item>; 9] = [
            Some((
                "more-unread",
                "icons/mail.svg",
                "Mark unread from here".into(),
                "U",
                "",
                keeps_changes,
                false,
            )),
            None,
            Some((
                "more-print",
                "icons/printer.svg",
                "Print".into(),
                "Ctrl P",
                "",
                false,
                false,
            )),
            Some((
                "more-download",
                "icons/download.svg",
                "Download message (.eml)".into(),
                "",
                "",
                false,
                false,
            )),
            Some((
                "more-original",
                "icons/file-code.svg",
                "Show original".into(),
                "",
                "",
                false,
                false,
            )),
            None,
            Some((
                "more-spam",
                "icons/octagon-alert.svg",
                "Report spam".into(),
                "!",
                "",
                keeps_changes,
                false,
            )),
            Some((
                "more-block",
                "icons/ban.svg",
                format!("Block {sender}"),
                "",
                "needs extra permission",
                false,
                false,
            )),
            Some((
                "more-trash",
                "icons/trash.svg",
                "Move to Trash".into(),
                "#",
                "",
                keeps_changes,
                true,
            )),
        ];

        let menu = div()
            .absolute()
            .right(px(MORE_MENU_RIGHT))
            .top(px(46.0))
            .min_w(px(248.0))
            .p(px(5.0))
            .flex()
            .flex_col()
            .rounded(px(crate::theme::RADIUS_XL))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.popover))
            .shadow(crate::widgets::overlay_shadow())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .children(items.into_iter().enumerate().map(|(index, item)| {
                let Some((id, path, label, key, note, enabled, destructive)) = item else {
                    return div()
                        .id(SharedString::from(format!("more-rule-{index}")))
                        .h(px(1.0))
                        .mx(px(2.0))
                        .my(px(4.0))
                        .bg(rgb(palette.border))
                        .into_any_element();
                };
                let color = if destructive {
                    palette.destructive
                } else {
                    palette.foreground
                };
                let row = div()
                    .id(id)
                    .h(px(30.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(px(crate::theme::RADIUS_SM))
                    .whitespace_nowrap()
                    .text_color(rgb(color))
                    .child(icon(
                        path,
                        15.0,
                        if destructive {
                            palette.destructive
                        } else {
                            palette.muted
                        },
                    ))
                    .child(div().flex_1().pr(px(16.0)).child(label))
                    .when(!note.is_empty(), |element| {
                        element.child(muted_text(note.to_owned()).text_size(px(11.0)))
                    })
                    .when(!key.is_empty(), |element| {
                        element.child(kbd(key.to_owned()))
                    });
                if !enabled {
                    return row.opacity(0.5).cursor_default().into_any_element();
                }
                row.cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .on_click(context.listener(move |app, _, _, context| {
                        app.mail.more_open = false;
                        match id {
                            "more-unread" => app.mail_mark_unread(context),
                            "more-spam" => app.mail_spam(context),
                            _ => app.mail_trash(context),
                        }
                    }))
                    .into_any_element()
            }));

        // The backdrop under the menu closes it on any click outside.
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("mail-more-backdrop")
                    .absolute()
                    .inset_0()
                    .on_scroll(|_, _, context| context.stop_propagation())
                    // The press is consumed here, so a press on the More button closes the menu
                    // and does not click through to reopen it.
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(|app, _, _, context| {
                            context.stop_propagation();
                            app.mail.more_open = false;
                            context.notify();
                        }),
                    ),
            )
            .child(menu)
    }

    /// The attachments of a message: one card each. Opening and saving have no code behind them
    /// yet, so their buttons are drawn disabled.
    fn attachment_cards(body: &MessageBody, width: f32, with_open: bool) -> Option<Div> {
        let palette = p();
        if body.attachments.is_empty() {
            return None;
        }
        let disabled_icon = |id: SharedString, path: &'static str, reason: &'static str| {
            disabled_because(icon_button_tinted(id, path, palette.muted), reason)
        };

        Some(
            div().flex().flex_wrap().gap(px(10.0)).children(
                body.attachments
                    .iter()
                    .enumerate()
                    .map(|(index, attachment)| {
                        div()
                            .w(px(width))
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .py(px(8.0))
                            .pl(px(10.0))
                            .pr(px(8.0))
                            .rounded(px(crate::theme::RADIUS_LG))
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .child(
                                div()
                                    .size(px(32.0))
                                    .flex_shrink_0()
                                    .rounded(px(crate::theme::RADIUS_SEGMENT))
                                    .bg(rgb(palette.hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("icons/file.svg", 16.0, palette.muted)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(attachment.name.clone()),
                                    )
                                    .child(muted_text(format!(
                                        "{} · {}{}",
                                        attachment.kind,
                                        size_label(attachment.size_bytes),
                                        if with_open && !attachment.downloaded {
                                            " · not downloaded"
                                        } else {
                                            ""
                                        }
                                    ))),
                            )
                            .when(with_open, |element| {
                                element.child(disabled_icon(
                                    SharedString::from(format!("attachment-open-{index}")),
                                    "icons/external-link.svg",
                                    "Open: attachments are not downloaded yet",
                                ))
                            })
                            .child(disabled_icon(
                                SharedString::from(format!("attachment-save-{index}")),
                                "icons/download.svg",
                                "Save: attachments are not downloaded yet",
                            ))
                    }),
            ),
        )
    }

    /// The body of the open message: loading or failure state, or its blocks, then the link
    /// destinations and the attachments.
    fn reader_body(
        &self,
        body: &MessageBody,
        font_size: f32,
        attachment_width: f32,
        with_open: bool,
        context: &mut Context<Self>,
    ) -> Div {
        let links: Vec<(String, String)> = body
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(spans) => Some(spans),
                _ => None,
            })
            .flatten()
            .filter_map(|span| match span {
                Span::Link { text, destination } => Some((text.clone(), destination.clone())),
                _ => None,
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(match self.mail.body.clone() {
                Some(BodyState::Loading) => div().child(muted_text("Loading message…")),
                Some(BodyState::Failed(reason)) => div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(crate::widgets::banner(
                        Tone::Danger,
                        "icons/triangle-alert.svg",
                        format!("This message could not be loaded: {reason}"),
                    ))
                    .child(small_outline_button("mail-reload", "Try again").on_click(
                        context.listener(|app, _, _, context| {
                            app.mail.reload_body();
                            context.notify();
                        }),
                    )),
                _ => div().flex().flex_col().gap(px(12.0)).children(
                    body.blocks
                        .iter()
                        .map(|block| render_block(block, font_size)),
                ),
            })
            .when(!links.is_empty(), |element| {
                element.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(crate::widgets::eyebrow("LINKS IN THIS MESSAGE"))
                        .children(links.into_iter().map(|(text, destination)| {
                            muted_text(format!("{text}  →  {destination}"))
                        })),
                )
            })
            .children(Self::attachment_cards(body, attachment_width, with_open))
    }

    /// "Reply to Rina Putri…" with its R hint; it opens the compose panel.
    fn reply_prompt(&self, message: &MessageSummary, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();

        div()
            .id("mail-reply-prompt")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .px(px(14.0))
            .py(px(12.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .rounded(px(crate::theme::RADIUS_XL))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.muted))
            .hover(|style| style.bg(rgb(palette.hover)))
            .child(icon("icons/reply.svg", 16.0, palette.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(format!("Reply to {}…", message.from_name)),
            )
            .child(kbd("R"))
            .on_click(
                context
                    .listener(|app, _, window, context| app.compose_reply(false, window, context)),
            )
    }

    /// The reader. `pane` is the right half of the three-pane layout, otherwise it fills the
    /// content column and the toolbar's back button returns to the list.
    pub(super) fn reader(&self, pane: bool, context: &mut Context<Self>) -> Div {
        let palette = p();
        let frame = div().flex_1().min_w_0().h_full().flex().flex_col();
        let Some(message) = self.mail.selected_message() else {
            return frame.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pb(px(48.0))
                    .child(empty_state(
                        "icons/mail-open.svg",
                        "No message selected",
                        Some("Choose a message in the list to read it.".into()),
                    )),
            );
        };
        let message = message.clone();
        let placeholder = MessageBody {
            message_key: message.message_key.clone(),
            to: String::new(),
            cc: String::new(),
            blocks: Vec::new(),
            attachments: Vec::new(),
        };
        let body = self.mail.ready_body().unwrap_or(&placeholder);
        let keeps_changes = self.mail.local_actions();
        let account = self.mail.account(&message.account_id).cloned();
        let local = message.received_at.with_timezone(&self.timezone);
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let when = format!(
            "{} {}",
            if local.date_naive() == today {
                "Today".to_owned()
            } else {
                local.format("%b %-d").to_string()
            },
            self.preferences.clock.time(&local)
        );
        let recipients = (!body.to.is_empty()).then(|| {
            format!(
                "to {}{}",
                body.to,
                if body.cc.is_empty() {
                    String::new()
                } else {
                    format!(" · Cc {}", body.cc)
                }
            )
        });
        let notices = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!keeps_changes, |element| {
                element.child(div().px_6().pb_2().child(crate::widgets::banner(
                    Tone::Info,
                    "icons/info.svg",
                    "Read, archive, trash and star are not synced to Gmail yet, so they are turned off.",
                )))
            })
            .when(body.has_blocked_images(), |element| {
                element.child(
                    div()
                        .w_full()
                        .px(px(14.0))
                        .py(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .bg(rgb(palette.hover))
                        .text_size(px(12.5))
                        .text_color(rgb(palette.muted))
                        .child(icon("icons/image-off.svg", 14.0, palette.muted))
                        .child("Remote images are blocked, so senders can't see when you open mail.")
                        .child(
                            div()
                                .id("mail-images-settings")
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, context| {
                                    context.stop_propagation()
                                })
                                .cursor_pointer()
                                .text_color(rgb(palette.accent))
                                .underline()
                                .child("Change in Settings")
                                .on_click(context.listener(|app, _, window, context| {
                                    app.open_settings("privacy", window, context)
                                })),
                        ),
                )
            });

        let sender_line = div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(if pane { 13.0 } else { 14.0 }))
                    .child(message.from_name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(rgb(palette.muted))
                    .child(message.from_address.clone()),
            );

        let content = if pane {
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(19.0))
                        .line_height(relative(1.3))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(message.subject.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(avatar(&message.from_name, 30.0))
                        .child(
                            div().flex_1().min_w_0().child(sender_line).child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .text_color(rgb(palette.muted))
                                    .child(format!(
                                        "{}{when}",
                                        recipients
                                            .as_ref()
                                            .map(|text| format!("{text} · "))
                                            .unwrap_or_default()
                                    )),
                            ),
                        ),
                )
                .child(self.reader_body(body, 13.5, 280.0, false, context))
        } else {
            div()
                .w_full()
                .max_w(px(ARTICLE_WIDTH))
                .px(px(32.0))
                .pt(px(24.0))
                .pb(px(24.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(21.0))
                                .line_height(relative(1.3))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(message.subject.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .when_some(account, |element, account| {
                                    element.child(subject_chip(account.email, true))
                                })
                                .child(subject_chip(message.folder.label(), false))
                                .children(
                                    message
                                        .labels
                                        .iter()
                                        .map(|label| subject_chip(label.clone(), false)),
                                ),
                        ),
                )
                .child(
                    div()
                        .px(px(20.0))
                        .py(px(18.0))
                        .flex()
                        .flex_col()
                        .gap(px(14.0))
                        .rounded(px(crate::theme::RADIUS_XL))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.surface))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(12.0))
                                .child(avatar(&message.from_name, 34.0))
                                .child(div().flex_1().min_w_0().child(sender_line).when_some(
                                    recipients,
                                    |element, recipients| {
                                        element.child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .text_color(rgb(palette.muted))
                                                .child(recipients),
                                        )
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.5))
                                        .text_color(rgb(palette.muted))
                                        .child(when),
                                ),
                        )
                        .child(self.reader_body(body, 14.0, 300.0, true, context)),
                )
                .child(self.reply_prompt(&message, context))
        };

        frame
            .child(notices)
            .child(
                div()
                    .id("mail-reader")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .justify_center()
                    .items_start()
                    .child(if pane {
                        div()
                            .w_full()
                            .px(px(24.0))
                            .pt(px(20.0))
                            .pb(px(16.0))
                            .child(content)
                    } else {
                        content
                    }),
            )
            .when(pane, |element| {
                element.child(
                    div()
                        .flex_shrink_0()
                        .px(px(16.0))
                        .pb(px(16.0))
                        .child(self.reply_prompt(&message, context)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_take_two_letters_and_survive_odd_names() {
        assert_eq!(initials("Rina Putri"), "RP");
        assert_eq!(initials("CI Runner"), "CR");
        assert_eq!(initials("Ibu"), "I");
        assert_eq!(initials("Security alert"), "SA");
        assert_eq!(initials("  "), "?");
        assert_eq!(initials("!!"), "?");
    }
}
