//! The Mail module's screens: sidebar (scopes), message list, reader and empty states. Reply,
//! forward and new message open `compose.rs`.

use super::chrome::{CONTROLS_WIDTH, TOP_ROW};
use super::preferences::MailDensity;
use super::*;
use crate::widgets::{Tone, banner, chip, ghost_button, icon, muted_text, primary_button, tile};
use brief_mail::{
    Block, Folder, MessageBody, MessageSummary, Scope, Span, received_label, sender_tile,
};

const LIST_WIDTH: f32 = 380.0;

/// Folders under the account inboxes, in sidebar order.
const FOLDERS: [(Folder, &str); 4] = [
    (Folder::Sent, "icons/send.svg"),
    (Folder::Drafts, "icons/file-text.svg"),
    (Folder::Archive, "icons/archive.svg"),
    (Folder::Spam, "icons/octagon-alert.svg"),
];

/// Plain text of a body, for quoting in a forward.
pub(super) fn plain_text(body: &MessageBody) -> String {
    body.blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(spans) => spans
                .iter()
                .map(|span| match span {
                    Span::Text(text) | Span::Bold(text) | Span::Italic(text) => text.clone(),
                    Span::Link { text, .. } => text.clone(),
                })
                .collect::<String>(),
            Block::Bullets(items) => items
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Quote(text) => format!("> {text}"),
            Block::BlockedImage => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl Shell {
    fn mail_query(&self, context: &App) -> String {
        self.mail.search.read(context).value().to_string()
    }

    #[allow(clippy::too_many_arguments)]
    fn scope_row(
        &self,
        id: SharedString,
        icon_path: &'static str,
        dot: Option<u32>,
        label: String,
        count: usize,
        scope: Scope,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let selected = self.mail.scope == scope;

        div()
            .id(id)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .h(px(32.0))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(8.0))
            .text_size(px(13.0))
            .when(selected, |element| {
                element
                    .bg(rgb(palette.sidebar_accent))
                    .font_weight(FontWeight::MEDIUM)
            })
            .hover(|style| style.bg(rgb(palette.sidebar_accent)))
            .child(match dot {
                Some(color) => div()
                    .size(px(16.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(9.0)).rounded_full().bg(rgb(color)))
                    .into_any_element(),
                None => icon(
                    icon_path,
                    15.0,
                    if selected {
                        palette.foreground
                    } else {
                        palette.muted
                    },
                )
                .into_any_element(),
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when(count > 0, |element| {
                element.child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.muted))
                        .child(count.to_string()),
                )
            })
            .on_click(context.listener(move |app, _, _, context| {
                app.mail.scope = scope.clone();
                app.mail.deselect();
                context.notify();
            }))
    }

    /// The Mail sidebar: shell top row, Compose, All inboxes, one inbox per account, folders.
    pub(super) fn mail_sidebar(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let active: Vec<_> = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active)
            .collect();

        div()
            .w(px(SIDEBAR))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(rgb(palette.sidebar))
            .border_r_1()
            .border_color(rgb(palette.border_sidebar))
            .child(self.shell_top(context))
            .child(
                div().px_3().pb_2().child(
                    primary_button("mail-compose", "New message")
                        .w_full()
                        .child(icon(
                            "icons/square-pen.svg",
                            14.0,
                            palette.accent_foreground,
                        ))
                        .on_click(context.listener(|app, _, window, context| {
                            app.open_compose(None, window, context)
                        })),
                ),
            )
            .child(
                div()
                    .id("mail-scopes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(self.scope_row(
                        "scope-all".into(),
                        "icons/inbox.svg",
                        None,
                        "All inboxes".into(),
                        self.mail.unread_in(&Scope::AllInboxes),
                        Scope::AllInboxes,
                        context,
                    ))
                    .children(active.iter().map(|account| {
                        let scope = Scope::Inbox {
                            account_id: account.account_id.clone(),
                        };
                        self.scope_row(
                            SharedString::from(format!("scope-{}", account.account_id)),
                            "icons/inbox.svg",
                            Some(account.color),
                            account.email.clone(),
                            self.mail.unread_in(&scope),
                            scope,
                            context,
                        )
                    }))
                    .child(crate::widgets::rule().my_2())
                    .child(self.scope_row(
                        "scope-starred".into(),
                        "icons/star.svg",
                        None,
                        "Starred".into(),
                        0,
                        Scope::Starred,
                        context,
                    ))
                    .children(FOLDERS.iter().map(|(folder, path)| {
                        self.scope_row(
                            SharedString::from(format!("scope-{}", folder.label())),
                            path,
                            None,
                            folder.label().into(),
                            0,
                            Scope::Folder(*folder),
                            context,
                        )
                    }))
                    .child(self.scope_row(
                        "scope-Trash".into(),
                        "icons/trash.svg",
                        None,
                        "Trash".into(),
                        0,
                        Scope::Folder(Folder::Trash),
                        context,
                    )),
            )
            .child(
                div()
                    .h(px(34.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(muted_text(if self.demo {
                        "Sample data"
                    } else if self.mail.status().is_some() {
                        "Not syncing"
                    } else {
                        "Up to date"
                    })),
            )
    }

    /// The Mail content column: search row, notices, then list and reader or an empty state.
    pub(super) fn mail_content(&self, _window: &mut Window, context: &mut Context<Self>) -> Div {
        let palette = p();
        let query = self.mail_query(context);
        let has_mail = self.mail.accounts.iter().any(|account| account.active);
        let reconnect = self.accounts_needing_reconnect();

        let top = div()
            .h(px(TOP_ROW))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .pl_4()
            .pr(px(CONTROLS_WIDTH))
            .child(
                div().w(px(320.0)).child(
                    Input::new(&self.mail.search)
                        .prefix(icon("icons/search.svg", 14.0, palette.muted))
                        .cleanable(true),
                ),
            )
            .child(self.drag_filler());

        let body = if !has_mail {
            self.mail_no_accounts(context).into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.message_list(&query, context))
                .child(self.reader(context))
                .into_any_element()
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .child(top)
            .when(!reconnect.is_empty() && has_mail, |element| {
                let names = reconnect
                    .iter()
                    .map(|account| account.email.clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                element.child(
                    div().px_4().pb_2().flex_shrink_0().child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().flex_1().child(banner(
                                Tone::Danger,
                                "icons/triangle-alert.svg",
                                format!(
                                    "Reconnect Google for {names}. Showing the last saved mail."
                                ),
                            )))
                            .child(ghost_button("mail-reconnect", "Reconnect").on_click(
                                context.listener(|app, _, window, context| {
                                    app.open_settings("accounts", window, context)
                                }),
                            )),
                    ),
                )
            })
            .child(body)
    }

    /// No account has Mail turned on: say what to do, not just that the list is empty.
    fn mail_no_accounts(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let have_accounts = !self.snapshot.accounts.is_empty();
        let (title, text, action, page) = if have_accounts {
            (
                "Turn on Gmail for an account",
                "Mail needs a separate Gmail permission per account. Open Accounts to add it.",
                "Open Accounts",
                "accounts",
            )
        } else {
            (
                "Connect a Google account",
                "Add your Google OAuth client, then connect an account to read mail here.",
                "Open Google access",
                "google",
            )
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(icon("icons/mail.svg", 36.0, palette.muted))
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().max_w(px(380.0)).text_center().child(muted_text(text)))
            .child(primary_button("mail-setup", action).on_click(
                context.listener(move |app, _, window, context| {
                    app.open_settings(page, window, context)
                }),
            ))
    }

    fn message_list(&self, query: &str, context: &mut Context<Self>) -> Div {
        let palette = p();
        let rows = self.mail.visible(query);
        let now = Utc::now();
        let comfortable = self.preferences.mail_density == MailDensity::Comfortable;
        let multiple_inboxes = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active)
            .count()
            > 1;
        let merged = matches!(self.mail.scope, Scope::AllInboxes | Scope::Starred);

        let empty = rows.is_empty().then(|| {
            let message = if let Some(status) = self.mail.status() {
                status.to_owned()
            } else if !query.trim().is_empty() {
                format!("No mail matches \"{}\".", query.trim())
            } else {
                match &self.mail.scope {
                    Scope::Folder(folder) => format!("{} is empty.", folder.label()),
                    Scope::Starred => "No starred messages.".to_owned(),
                    _ => "Nothing in the Inbox.".to_owned(),
                }
            };
            div()
                .p_6()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(icon("icons/inbox.svg", 28.0, palette.muted))
                .child(div().text_center().child(muted_text(message)))
        });

        div()
            .w(px(LIST_WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(rgb(palette.border))
            .child(
                div()
                    .h(px(36.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(palette.divider))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(match &self.mail.scope {
                                Scope::AllInboxes => "All inboxes".to_owned(),
                                Scope::Inbox { account_id } => self
                                    .mail
                                    .account(account_id)
                                    .map(|account| account.email.clone())
                                    .unwrap_or_else(|| "Inbox".into()),
                                Scope::Starred => "Starred".into(),
                                Scope::Folder(folder) => folder.label().into(),
                            }),
                    )
                    .child(muted_text(format!("{}", rows.len()))),
            )
            .child(
                div()
                    .id("mail-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(empty, |element, empty| element.child(empty))
                    .children(rows.into_iter().map(|message| {
                        self.message_row(
                            message,
                            now,
                            comfortable,
                            merged && multiple_inboxes,
                            context,
                        )
                    })),
            )
    }

    fn message_row(
        &self,
        message: &MessageSummary,
        now: chrono::DateTime<Utc>,
        comfortable: bool,
        show_account: bool,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let selected = self.mail.selected.as_deref() == Some(message.message_key.as_str());
        let key = message.message_key.clone();
        let sender = sender_tile(&message.from_name);
        let account_color = self
            .mail
            .account(&message.account_id)
            .map(|account| account.color);

        div()
            .id(SharedString::from(format!("mail-{}", message.message_key)))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .w_full()
            .px_3()
            .py(px(if comfortable { 10.0 } else { 7.0 }))
            .flex()
            .gap_3()
            .border_b_1()
            .border_color(rgb(palette.divider))
            .when(selected, |element| element.bg(rgb(palette.sidebar_accent)))
            .hover(|style| style.bg(rgb(palette.hover)))
            .child(tile(sender.color, sender.letter.to_string(), 32.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(if message.unread {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(message.from_name.clone()),
                            )
                            .when(show_account, |element| {
                                element.when_some(account_color, |element, color| {
                                    element.child(div().size(px(7.0)).rounded_full().bg(rgb(color)))
                                })
                            })
                            .when(message.has_attachments, |element| {
                                element.child(icon("icons/paperclip.svg", 12.0, palette.muted))
                            })
                            .when(message.starred, |element| {
                                element.child(icon("icons/star.svg", 12.0, crate::theme::SUNLIGHT))
                            })
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(palette.muted))
                                    .child(received_label(
                                        message.received_at,
                                        now,
                                        &self.timezone,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .font_weight(if message.unread {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(message.subject.clone()),
                    )
                    .when(comfortable, |element| {
                        element.child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(rgb(palette.muted))
                                .child(message.snippet.clone()),
                        )
                    })
                    .when(!message.labels.is_empty(), |element| {
                        element.child(
                            div()
                                .mt_1()
                                .flex()
                                .gap_1()
                                .children(message.labels.iter().map(|label| chip(label.clone()))),
                        )
                    }),
            )
            .on_click(context.listener(move |app, _, _, context| {
                let mark_read = app.preferences.mark_read_on_open;
                app.mail.select(&key, mark_read);
                context.notify();
            }))
    }

    /// One reader toolbar button.
    fn reader_action(
        &self,
        id: &'static str,
        path: &'static str,
        context: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        crate::widgets::icon_button(id, path)
            .on_click(context.listener(move |app, _, window, context| action(app, window, context)))
    }

    fn reader(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let frame = div().flex_1().min_w_0().h_full().flex().flex_col();
        let (Some(message), Some(body)) = (self.mail.selected_message(), self.mail.body.as_ref())
        else {
            return frame
                .items_center()
                .justify_center()
                .gap_2()
                .child(icon("icons/mail-open.svg", 32.0, palette.muted))
                .child(muted_text("Select a message to read it"));
        };
        let message = message.clone();
        let account = self.mail.account(&message.account_id).cloned();
        let sender = sender_tile(&message.from_name);
        let local = message.received_at.with_timezone(&self.timezone);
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
        frame
            .child(
                div()
                    .h(px(40.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(palette.divider))
                    .child(self.reader_action("mail-reply", "icons/reply.svg", context, |app, window, context| {
                        app.compose_reply(false, window, context)
                    }))
                    .child(self.reader_action("mail-reply-all", "icons/reply-all.svg", context, |app, window, context| {
                        app.compose_reply(true, window, context)
                    }))
                    .child(self.reader_action("mail-forward", "icons/forward.svg", context, |app, window, context| {
                        app.compose_forward(window, context)
                    }))
                    .child(div().w(px(1.0)).h(px(18.0)).mx_1().bg(rgb(palette.divider)))
                    .child(self.reader_action("mail-archive", "icons/archive.svg", context, |app, _, context| {
                        app.mail_archive(context)
                    }))
                    .child(self.reader_action("mail-trash", "icons/trash.svg", context, |app, _, context| {
                        app.mail_trash(context)
                    }))
                    .child(self.reader_action("mail-unread", "icons/mail.svg", context, |app, _, context| {
                        app.mail_mark_unread(context)
                    }))
                    .child(div().flex_1())
                    .child(self.reader_action(
                        "mail-star",
                        "icons/star.svg",
                        context,
                        |app, _, context| app.mail_toggle_star(context),
                    )
                    .when(message.starred, |element| element.bg(rgb(palette.sidebar_accent)))),
            )
            .child(
                div()
                    .id("mail-reader")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_8()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message.subject.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(tile(sender.color, sender.letter.to_string(), 36.0).rounded_full())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(format!("{} <{}>", message.from_name, message.from_address)),
                                    )
                                    .child(muted_text(format!(
                                        "To {}{}",
                                        body.to,
                                        if body.cc.is_empty() { String::new() } else { format!(" · Cc {}", body.cc) }
                                    ))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .child(muted_text(local.format("%a, %b %-d, %H:%M").to_string()))
                                    .when_some(account, |element, account| {
                                        element.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(div().size(px(7.0)).rounded_full().bg(rgb(account.color)))
                                                .child(muted_text(account.email)),
                                        )
                                    }),
                            ),
                    )
                    .when(body.has_blocked_images(), |element| {
                        element.child(banner(
                            Tone::Info,
                            "icons/image-off.svg",
                            "Remote images are blocked, so the sender cannot see when you open this message.",
                        ))
                    })
                    .children(body.blocks.iter().map(render_block))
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
                    .when(!body.attachments.is_empty(), |element| {
                        element.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(body.attachments.iter().map(|attachment| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded(px(10.0))
                                        .border_1()
                                        .border_color(rgb(palette.border))
                                        .child(icon("icons/paperclip.svg", 14.0, palette.muted))
                                        .child(div().text_size(px(12.0)).child(attachment.name.clone()))
                                        .child(muted_text(format!(
                                            "{} · {}",
                                            attachment.kind,
                                            size_label(attachment.size_bytes)
                                        )))
                                })),
                        )
                    })
                    .child(div().h(px(8.0))),
            )
    }

    // The actions below change the in-memory list only; with a Gmail source they become writes.

    fn mail_archive(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.folder = Folder::Archive);
        context.notify();
    }

    fn mail_trash(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.folder = Folder::Trash);
        context.notify();
    }

    fn mail_mark_unread(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.unread = true);
        context.notify();
    }

    fn mail_toggle_star(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.starred = !message.starred);
        context.notify();
    }

    /// j, k, e, #, u, s, r, a, f, c and / while the list has focus.
    pub(super) fn mail_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if self.mail.composing() || self.mail.search.focus_handle(context).is_focused(window) {
            return;
        }
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        match key {
            "j" => self.mail.step(1, &query, mark),
            "k" => self.mail.step(-1, &query, mark),
            "e" => return self.mail_archive(context),
            "3" if shift => return self.mail_trash(context),
            "u" => return self.mail_mark_unread(context),
            "s" => return self.mail_toggle_star(context),
            "r" => return self.compose_reply(false, window, context),
            "a" => return self.compose_reply(true, window, context),
            "f" => return self.compose_forward(window, context),
            "c" => return self.open_compose(None, window, context),
            "/" => {
                self.mail
                    .search
                    .focus_handle(context)
                    .focus(window, context);
                return;
            }
            _ => return,
        }
        context.notify();
    }

    /// Escape closes compose first, then clears the search, then closes the message.
    pub(super) fn mail_escape(&mut self, context: &mut Context<Self>) {
        if self.module != Module::Mail {
            return;
        }
        if self.mail.composing() {
            self.mail.compose = None;
        } else if self.selected.is_none() && self.mail.selected.is_some() {
            self.mail.deselect();
        }
        context.notify();
    }
}

fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", (bytes / 1000).max(1))
    }
}

/// One reader block. Paragraph spans become one styled text so wrapping stays natural; links are
/// underlined and their destinations are listed below the message.
fn render_block(block: &Block) -> AnyElement {
    let palette = p();
    match block {
        Block::Paragraph(spans) => {
            let mut text = String::new();
            let mut highlights = Vec::new();
            for span in spans {
                let start = text.len();
                let style = match span {
                    Span::Text(value) => {
                        text.push_str(value);
                        None
                    }
                    Span::Bold(value) => {
                        text.push_str(value);
                        Some(HighlightStyle {
                            font_weight: Some(FontWeight::BOLD),
                            ..Default::default()
                        })
                    }
                    Span::Italic(value) => {
                        text.push_str(value);
                        Some(HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        })
                    }
                    Span::Link { text: value, .. } => {
                        text.push_str(value);
                        Some(HighlightStyle {
                            underline: Some(UnderlineStyle {
                                thickness: px(1.0),
                                color: None,
                                wavy: false,
                            }),
                            ..Default::default()
                        })
                    }
                };
                if let Some(style) = style {
                    highlights.push((start..text.len(), style));
                }
            }
            div()
                .text_size(px(14.0))
                .line_height(px(22.0))
                .child(StyledText::new(text).with_highlights(highlights))
                .into_any_element()
        }
        Block::Bullets(items) => div()
            .flex()
            .flex_col()
            .gap_1()
            .children(items.iter().map(|item| {
                div()
                    .flex()
                    .gap_2()
                    .text_size(px(14.0))
                    .child(div().child("•"))
                    .child(div().flex_1().child(item.clone()))
            }))
            .into_any_element(),
        Block::Quote(text) => div()
            .pl_3()
            .border_l_2()
            .border_color(rgb(palette.border))
            .text_size(px(13.0))
            .text_color(rgb(palette.muted))
            .child(text.clone())
            .into_any_element(),
        Block::BlockedImage => div()
            .h(px(64.0))
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(palette.border))
            .child(icon("icons/image-off.svg", 16.0, palette.muted))
            .child(muted_text("Image not loaded"))
            .into_any_element(),
    }
}
