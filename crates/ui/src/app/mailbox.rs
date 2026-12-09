//! The Mail app's screens: sidebar (Inbox, folders, labels), header, message list and empty states.
//! The reader is in `reader.rs`; reply, forward and new message open `compose.rs`.

use super::modules::{AppHeader, PrimaryAction};
use super::preferences::{MailDensity, MailLayout};
use super::*;
use crate::service::MailAccountState;
use crate::theme::{
    MAIL_ROW_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_SM, SEARCH_HEIGHT, SENDER_COLUMN_WIDTH,
};
use crate::widgets::{
    Tone, banner_with, disabled_because, empty_state, icon, icon_button_tinted, kbd, micro_label,
    muted_text, nav_button, primary_button, segment, segmented, small_outline_button,
    small_primary_button, tile, tip,
};
use brief_mail::{
    Block, Folder, MessageBody, MessageSummary, Scope, Span, received_label, sender_tile,
};

/// Where the reader's More menu hangs, from the right edge of the content column.
pub(super) const MORE_MENU_RIGHT: f32 = 150.0;
/// The list column when a message is open beside it.
const THREE_PANE_LIST_WIDTH: f32 = 372.0;
/// Width of the time column of a list row.
const TIME_COLUMN_WIDTH: f32 = 60.0;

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
    pub(super) fn mail_query(&self, context: &App) -> String {
        self.mail.search.read(context).value().to_string()
    }

    /// The sidebar footer: icon and one line on how fresh the mailbox is.
    fn mail_sync_line(&self) -> (&'static str, String) {
        let accounts = || self.mail.accounts.iter().filter(|account| account.active);
        let up_to_date = |time: chrono::DateTime<Utc>| {
            (
                "icons/check.svg",
                format!(
                    "Up to date · {}",
                    self.preferences
                        .clock
                        .time(&time.with_timezone(&self.timezone))
                ),
            )
        };
        if self.demo {
            up_to_date(Utc::now())
        } else if accounts().any(|account| account.needs_reconnect) {
            ("icons/triangle-alert.svg", "Reconnect needed".into())
        } else if accounts().any(|account| matches!(account.state, MailAccountState::Failed(_))) {
            ("icons/triangle-alert.svg", "Could not reach Gmail".into())
        } else if self.syncing {
            ("icons/info.svg", "Syncing…".into())
        } else if let Some(synced) = accounts().filter_map(|account| account.last_synced).min() {
            up_to_date(synced)
        } else {
            ("icons/info.svg", "Not synced yet".into())
        }
    }

    /// Notices above the list: the last send or new mail, a sign-in in progress, and one banner per
    /// account whose Gmail permission ended.
    fn mail_notices(&self, context: &mut Context<Self>) -> Vec<AnyElement> {
        let mut notices = Vec::new();
        if let Some(text) = self.mail.notice.clone() {
            notices.push(
                div()
                    .mx_4()
                    .mb_1()
                    .flex_shrink_0()
                    .child(
                        banner_with(
                            Tone::Accent,
                            "icons/info.svg",
                            div().flex_1().min_w_0().child(text),
                        )
                        .child(
                            nav_button("mail-notice-dismiss", "icons/x.svg", 14.0).on_click(
                                context.listener(|app, _, _, context| {
                                    app.mail.notice = None;
                                    context.notify();
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
            );
        }
        if self.sign_in == SignInState::Waiting {
            notices.push(
                div()
                    .mx_4()
                    .mb_1()
                    .flex_shrink_0()
                    .child(
                        banner_with(
                            Tone::Accent,
                            "icons/info.svg",
                            div()
                                .flex_1()
                                .min_w_0()
                                .child("Finish signing in in your browser."),
                        )
                        .child(
                            small_outline_button("mail-cancel-sign-in", "Cancel").on_click(
                                context.listener(|app, _, _, context| {
                                    app.handle.cancel_connect();
                                    context.notify();
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
            );
        }
        let waiting = self.sign_in == SignInState::Waiting;
        for account in self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active && account.needs_reconnect)
        {
            let account_id = account.account_id.clone();
            let gmail_ended = account.state == MailAccountState::NeedsReconnect;
            notices.push(
                div()
                    .mx_4()
                    .mb_1()
                    .flex_shrink_0()
                    .child(
                        banner_with(
                            Tone::Danger,
                            "icons/triangle-alert.svg",
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("Reconnect Google for {}.", account.email)),
                                )
                                .child("Showing the last saved mail."),
                        )
                        .child(
                            if let Some(reason) =
                                super::accounts::sign_in_blocked(waiting, self.snapshot.configured)
                            {
                                disabled_because(
                                    small_primary_button(
                                        SharedString::from(format!("mail-reconnect-{account_id}")),
                                        "Reconnect",
                                    ),
                                    reason,
                                )
                            } else {
                                small_primary_button(
                                    SharedString::from(format!("mail-reconnect-{account_id}")),
                                    "Reconnect",
                                )
                                .on_click(context.listener(
                                    move |app, _, window, context| {
                                        if gmail_ended {
                                            app.handle.connect_mail(account_id.clone());
                                            context.notify();
                                        } else {
                                            app.open_settings("accounts", window, context);
                                        }
                                    },
                                ))
                            },
                        ),
                    )
                    .into_any_element(),
            );
        }

        notices
    }

    /// The shared look of a sidebar row: 28 px (26 px indented), radius 8, no hover or click yet.
    fn sidebar_row(&self, id: impl Into<ElementId>, indented: bool) -> Stateful<Div> {
        div()
            .id(id)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .h(px(if indented { 26.0 } else { 28.0 }))
            .pl(px(if indented { 26.0 } else { 8.0 }))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(9.0))
            .rounded(px(RADIUS_MD))
            .text_size(px(13.0))
    }

    /// One sidebar row that selects `scope`: leading mark, label, unread count. `selected` is
    /// passed in because the Inbox row stands for All inboxes. `badge` draws the count as a
    /// primary pill (Inbox only).
    #[allow(clippy::too_many_arguments)]
    fn scope_row(
        &self,
        id: SharedString,
        leading: AnyElement,
        label: String,
        count: usize,
        (scope, selected): (Scope, bool),
        (indented, badge): (bool, bool),
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();

        self.sidebar_row(id, indented)
            .cursor_pointer()
            .when(selected, |element| {
                element
                    .bg(rgb(palette.sidebar_selected))
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!selected, |element| {
                element.hover(|style| style.bg(rgb(palette.sidebar_hover)))
            })
            .when(indented, |element| {
                element.text_size(px(12.5)).text_color(rgb(palette.muted))
            })
            .child(leading)
            .child(div().flex_1().min_w_0().truncate().child(label))
            .when(count > 0 && badge, |element| {
                element.child(
                    div()
                        .h(px(18.0))
                        .min_w(px(18.0))
                        .px(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(crate::theme::RADIUS_LG))
                        .bg(rgb(palette.primary))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.on_primary))
                        .child(count.to_string()),
                )
            })
            .when(count > 0 && !badge, |element| {
                element.child(
                    div()
                        .text_size(px(11.5))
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

    /// A Gmail system folder the cache can list: it selects its scope.
    fn folder_row(
        &self,
        id: &'static str,
        path: &'static str,
        label: &'static str,
        scope: Scope,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.mail.scope == scope;
        let count = self.mail.unread_in(&scope);

        self.scope_row(
            id.into(),
            icon(path, 15.0, p().muted).into_any_element(),
            label.into(),
            count,
            (scope, selected),
            (false, false),
            context,
        )
    }

    /// A folder or label the Gmail cache cannot list yet: drawn disabled with the reason.
    fn unavailable_row(
        &self,
        id: &'static str,
        path: &'static str,
        label: impl Into<SharedString>,
        reason: &'static str,
    ) -> Stateful<Div> {
        disabled_because(
            self.sidebar_row(id, false)
                .child(icon(path, 15.0, p().muted))
                .child(div().flex_1().min_w_0().truncate().child(label.into())),
            reason,
        )
    }

    /// The Search field: opens the search bar above the list.
    fn sidebar_search_row(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();

        div()
            .id("mail-search-open")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .h(px(SEARCH_HEIGHT))
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .text_size(px(13.0))
            .text_color(rgb(palette.muted))
            .child(icon("icons/search.svg", 14.0, palette.muted))
            .child(div().flex_1().child("Search mail"))
            .child(kbd("Ctrl K"))
            .on_click(context.listener(|app, _, window, context| app.open_search(window, context)))
    }

    /// The Mail sidebar: search, Inbox with one row per account, Gmail folders, then labels.
    pub(super) fn mail_sidebar(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let active: Vec<_> = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active)
            .collect();
        let multiple = active.len() > 1;
        let (status_icon, status_text) = self.mail_sync_line();
        let labels = self.mail.labels();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.0))
                    .pt(px(10.0))
                    .pb(px(6.0))
                    .child(self.sidebar_search_row(context)),
            )
            .child(
                div()
                    .id("mail-scopes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pb(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(self.scope_row(
                        "scope-all".into(),
                        icon("icons/inbox.svg", 15.0, palette.muted).into_any_element(),
                        "Inbox".into(),
                        self.mail.unread_in(&Scope::AllInboxes),
                        (Scope::AllInboxes, self.mail.scope == Scope::AllInboxes),
                        (false, true),
                        context,
                    ))
                    .when(multiple, |element| {
                        element.children(active.iter().map(|account| {
                            let scope = Scope::Inbox {
                                account_id: account.account_id.clone(),
                            };
                            let selected = self.mail.scope == scope;
                            self.scope_row(
                                SharedString::from(format!("scope-{}", account.account_id)),
                                div()
                                    .size(px(7.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(crate::theme::tone(account.color)))
                                    .into_any_element(),
                                account.email.clone(),
                                self.mail.unread_in(&scope),
                                (scope, selected),
                                (true, false),
                                context,
                            )
                        }))
                    })
                    .child(self.folder_row(
                        "scope-starred",
                        "icons/star.svg",
                        "Starred",
                        Scope::Starred,
                        context,
                    ))
                    .child(self.unavailable_row(
                        "scope-snoozed",
                        "icons/clock.svg",
                        "Snoozed",
                        "Snoozed: Brief cannot read Gmail snoozed mail yet",
                    ))
                    .child(self.unavailable_row(
                        "scope-important",
                        "icons/bookmark.svg",
                        "Important",
                        "Important: Brief does not cache this Gmail label yet",
                    ))
                    .child(self.folder_row(
                        "scope-sent",
                        "icons/send.svg",
                        "Sent",
                        Scope::Folder(Folder::Sent),
                        context,
                    ))
                    .child(self.folder_row(
                        "scope-drafts",
                        "icons/file-text.svg",
                        "Drafts",
                        Scope::Folder(Folder::Drafts),
                        context,
                    ))
                    .child(self.unavailable_row(
                        "scope-all-mail",
                        "icons/mail.svg",
                        "All Mail",
                        "All Mail: Brief caches only the folders listed here",
                    ))
                    .child(self.folder_row(
                        "scope-archive",
                        "icons/archive.svg",
                        "Archive",
                        Scope::Folder(Folder::Archive),
                        context,
                    ))
                    .child(self.folder_row(
                        "scope-spam",
                        "icons/octagon-alert.svg",
                        "Spam",
                        Scope::Folder(Folder::Spam),
                        context,
                    ))
                    .child(self.folder_row(
                        "scope-trash",
                        "icons/trash.svg",
                        "Trash",
                        Scope::Folder(Folder::Trash),
                        context,
                    ))
                    .when(!labels.is_empty(), |element| {
                        element
                            .child(
                                div()
                                    .h(px(28.0))
                                    .mt(px(10.0))
                                    .pl(px(8.0))
                                    .flex()
                                    .items_center()
                                    .child(micro_label("Labels")),
                            )
                            .children(labels.iter().take(8).enumerate().map(|(index, label)| {
                                disabled_because(
                                    self.sidebar_row(("scope-label", index), false)
                                        .child(icon("icons/tag.svg", 15.0, palette.muted))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(label.clone()),
                                        ),
                                    "Labels: Brief cannot filter by Gmail label yet",
                                )
                            }))
                    }),
            )
            .child(
                div()
                    .h(px(36.0))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(palette.border_subtle))
                    .text_size(px(11.5))
                    .text_color(rgb(palette.muted))
                    .child(icon(status_icon, 13.0, palette.muted))
                    .child(status_text),
            )
    }

    /// Search in the sidebar or `/`: shows the search bar and puts the caret in it.
    pub(super) fn open_search(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.mail.search_open = true;
        self.mail.deselect();
        self.mail
            .search
            .focus_handle(context)
            .focus(window, context);
        context.notify();
    }

    /// The heading of the list and of the reader's back button.
    pub(super) fn scope_title(&self) -> String {
        match &self.mail.scope {
            Scope::AllInboxes => "All inboxes".to_owned(),
            Scope::Inbox { account_id } => self
                .mail
                .account(account_id)
                .map(|account| account.email.clone())
                .unwrap_or_else(|| "Inbox".into()),
            Scope::Starred => "Starred".into(),
            Scope::Folder(folder) => folder.label().into(),
        }
    }

    /// The Mail header: the list's title with its unread count and view controls, or the open
    /// message's position with its actions. New message (list) or Reply (focused reader) is the
    /// primary action.
    pub(super) fn mail_header(&self, compact: bool, context: &mut Context<Self>) -> AppHeader {
        let has_mail = self.mail.accounts.iter().any(|account| account.active);
        if !has_mail {
            return AppHeader {
                leading: None,
                title: "Mail".into(),
                meta: None,
                controls: Vec::new(),
                primary: None,
            };
        }
        let query = self.mail_query(context);
        let three_pane = self.preferences.mail_layout == MailLayout::ThreePane;
        let selected = self.mail.selected_message().cloned();
        let new_message = PrimaryAction {
            id: "mail-compose",
            icon: "icons/square-pen.svg",
            label: "New message",
            key: "N",
            run: |app, window, context| app.open_compose(None, window, context),
        };

        if let (Some(message), false) = (&selected, three_pane) {
            let (place, total) = self.mail.position(&query);
            let back = tip(
                nav_button("mail-back", "icons/arrow-left.svg", 15.0),
                format!("Back to {} (Esc)", self.scope_title()),
            )
            .on_click(context.listener(|app, _, _, context| {
                app.mail.deselect();
                context.notify();
            }));

            return AppHeader {
                leading: Some(back.into_any_element()),
                title: self.scope_title(),
                meta: Some(match place {
                    Some(place) => format!("{place} of {total}"),
                    None => format!("{total} messages"),
                }),
                controls: self.reader_actions(message, &query, context),
                primary: Some(PrimaryAction {
                    id: "mail-reply",
                    icon: "icons/reply.svg",
                    label: "Reply",
                    key: "R",
                    run: |app, window, context| app.compose_reply(false, window, context),
                }),
            };
        }

        let unread = self.mail.unread_in(&self.mail.scope);
        let meta = match self.mail.scope {
            Scope::AllInboxes => format!("All accounts · {unread} unread"),
            _ => format!("{unread} unread"),
        };
        let mut controls = Vec::new();
        if let Some(message) = &selected {
            controls.extend(self.reader_actions(message, &query, context));
        }
        // A narrow three-pane header with a message open keeps the reader actions and the
        // All | Unread switch; Refresh and the layout toggle return when the message closes.
        let fold = compact && three_pane && selected.is_some();
        if !fold {
            controls.push(self.mail_refresh(context).into_any_element());
        }
        controls.push(self.mail_tabs(context).into_any_element());
        if !fold {
            controls.push(self.layout_toggle(three_pane, context).into_any_element());
        }

        AppHeader {
            leading: None,
            title: self.scope_title(),
            meta: Some(meta),
            controls,
            primary: Some(new_message),
        }
    }

    fn mail_refresh(&self, context: &mut Context<Self>) -> Stateful<Div> {
        tip(
            icon_button_tinted("mail-refresh", "icons/refresh-cw.svg", p().muted),
            "Check for new mail",
        )
        .on_click(context.listener(|app, _, _, context| {
            app.handle.sync_now();
            context.notify();
        }))
    }

    /// The button that switches between the focused and the three-pane layout.
    fn layout_toggle(&self, three_pane: bool, context: &mut Context<Self>) -> Stateful<Div> {
        tip(
            icon_button_tinted(
                "mail-layout",
                if three_pane {
                    "icons/panel-left.svg"
                } else {
                    "icons/columns-2.svg"
                },
                p().muted,
            ),
            if three_pane {
                "Switch to focused layout"
            } else {
                "Switch to three-pane layout"
            },
        )
        .on_click(context.listener(move |app, _, _, context| {
            app.set_mail_layout(
                if three_pane {
                    MailLayout::Focused
                } else {
                    MailLayout::ThreePane
                },
                context,
            )
        }))
    }

    /// The Mail content column: notices, then the list, the focused reader or both panes, or an
    /// empty state.
    pub(super) fn mail_content(&self, _window: &mut Window, context: &mut Context<Self>) -> Div {
        let query = self.mail_query(context);
        let has_mail = self.mail.accounts.iter().any(|account| account.active);
        let three_pane = self.preferences.mail_layout == MailLayout::ThreePane;

        let body = if !has_mail {
            self.mail_no_accounts(context).into_any_element()
        } else if three_pane {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.message_list(&query, true, context))
                .child(self.reader(true, context))
                .into_any_element()
        } else if self.mail.selected.is_some() {
            self.reader(false, context).into_any_element()
        } else {
            self.message_list(&query, false, context).into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.mail_notices(context))
            .child(body)
    }

    /// No account has Gmail access: say what to do, with a button per account that can add it.
    fn mail_no_accounts(&self, context: &mut Context<Self>) -> Div {
        let waiting = self.sign_in == SignInState::Waiting;
        let configured = self.snapshot.configured;
        if self.mail.accounts.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .pb(px(48.0))
                .child(empty_state(
                    "icons/mail.svg",
                    "Connect a Google account",
                    Some(
                        "Add your Google OAuth client, then connect an account to read mail here."
                            .into(),
                    ),
                ))
                .child(primary_button("mail-setup", "Open Google access").on_click(
                    context.listener(|app, _, window, context| {
                        app.open_settings("google", window, context)
                    }),
                ));
        }

        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .pb(px(48.0))
            .child(empty_state(
                "icons/mail.svg",
                "Add Gmail access",
                Some("Mail needs its own Gmail permission for each account. Calendar keeps working without it.".into()),
            ))
            .child(
                div()
                    .w(px(360.0))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(self.mail.accounts.iter().map(|account| {
                        let account_id = account.account_id.clone();
                        let label = if account.state == MailAccountState::NeedsReconnect {
                            "Reconnect"
                        } else {
                            "Add Gmail access"
                        };
                        let button = small_primary_button(
                            SharedString::from(format!("mail-connect-{account_id}")),
                            label,
                        );
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(tile(account.color, account_letter(&account.email).to_string(), 22.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .child(account.email.clone()),
                            )
                            .child(match super::accounts::sign_in_blocked(waiting, configured) {
                                Some(reason) => disabled_because(button, reason),
                                None => button.on_click(context.listener(
                                    move |app, _, _, context| {
                                        app.handle.connect_mail(account_id.clone());
                                        context.notify();
                                    },
                                )),
                            })
                    })),
            )
            .when_some(
                match &self.sign_in {
                    SignInState::Message(message) => Some(message.clone()),
                    _ => None,
                },
                |element, message| element.child(muted_text(message)),
            )
    }

    /// The All | Unread switch in the header.
    fn mail_tabs(&self, context: &mut Context<Self>) -> Div {
        segmented()
            .child(
                segment("mail-tab-all", "All", !self.mail.unread_only).on_click(context.listener(
                    |app, _, _, context| {
                        app.mail.unread_only = false;
                        context.notify();
                    },
                )),
            )
            .child(
                segment("mail-tab-unread", "Unread", self.mail.unread_only).on_click(
                    context.listener(|app, _, _, context| {
                        app.mail.unread_only = true;
                        context.notify();
                    }),
                ),
            )
    }

    /// The search bar at the top of the list, with the match count under it.
    fn search_head(&self, matches: usize, query: &str, context: &mut Context<Self>) -> Div {
        let palette = p();

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div().px(px(16.0)).py(px(8.0)).flex_shrink_0().child(
                    div()
                        .h(px(34.0))
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .rounded(px(RADIUS_LG))
                        .border_2()
                        .border_color(rgb(palette.accent))
                        .bg(rgb(palette.surface))
                        .text_size(px(13.0))
                        .debug_selector(|| "mail-search-bar".into())
                        .child(icon("icons/search.svg", 15.0, palette.muted))
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.mail.search).appearance(false)),
                        )
                        .child(
                            tip(
                                div()
                                    .id("mail-search-close")
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                                        context.stop_propagation()
                                    })
                                    .cursor_pointer()
                                    .size(px(22.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_SM))
                                    .hover(|style| style.bg(rgb(palette.hover))),
                                "Close search (Esc)",
                            )
                            .child(icon("icons/x.svg", 14.0, palette.muted))
                            .on_click(context.listener(
                                |app, _, window, context| app.close_search(window, context),
                            )),
                        ),
                ),
            )
            .when(!query.trim().is_empty(), |element| {
                element.child(
                    div()
                        .px(px(16.0))
                        .pb(px(4.0))
                        .text_size(px(12.0))
                        .text_color(rgb(palette.muted))
                        .child(format!(
                            "{matches} {}",
                            if matches == 1 { "result" } else { "results" }
                        )),
                )
            })
    }

    /// Clears the search text and shows the list heading again.
    pub(super) fn close_search(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.mail.search_open = false;
        self.mail.search.update(context, |state, context| {
            state.set_value("", window, context)
        });
        self.focus.focus(window, context);
        context.notify();
    }

    pub(super) fn set_mail_layout(&mut self, layout: MailLayout, context: &mut Context<Self>) {
        self.preferences.mail_layout = layout;
        self.preferences.save();
        context.notify();
    }

    /// The list column: search bar (when open), then the rows under a group label per day.
    /// `pane` is the 372 px column of the three-pane layout; otherwise the list fills the content
    /// column.
    fn message_list(&self, query: &str, pane: bool, context: &mut Context<Self>) -> Div {
        let palette = p();
        let rows = self.mail.visible(query);
        let now = Utc::now();
        let today = now.with_timezone(&self.timezone).date_naive();
        let comfortable = self.preferences.mail_density == MailDensity::Comfortable;
        let multiple_inboxes = self
            .mail
            .accounts
            .iter()
            .filter(|account| account.active)
            .count()
            > 1;
        let merged = matches!(self.mail.scope, Scope::AllInboxes | Scope::Starred);
        let show_account = merged && multiple_inboxes;
        let matches = rows.len();

        let empty = rows.is_empty().then(|| {
            let (icon_path, title, detail) = if let Some(status) = self.mail.status() {
                ("icons/mail.svg", "Nothing to show yet", Some(status))
            } else if !query.trim().is_empty() {
                (
                    "icons/search.svg",
                    "No results",
                    Some(format!("No mail matches \"{}\".", query.trim())),
                )
            } else if self.mail.unread_only {
                (
                    "icons/mail-check.svg",
                    "No unread mail",
                    Some("Everything here has been read.".to_owned()),
                )
            } else {
                match &self.mail.scope {
                    Scope::Folder(folder) => (
                        "icons/inbox.svg",
                        "Nothing here",
                        Some(format!("{} is empty.", folder.label())),
                    ),
                    Scope::Starred => (
                        "icons/star.svg",
                        "No starred messages",
                        Some("Star a message to find it here.".to_owned()),
                    ),
                    _ => (
                        "icons/mail-check.svg",
                        "All caught up",
                        Some("Nothing in the Inbox.".to_owned()),
                    ),
                }
            };
            div()
                .px_4()
                .py(px(48.0))
                .flex()
                .justify_center()
                .child(empty_state(icon_path, title, detail.map(Into::into)))
        });
        // One label per group, with the group's message count; rows keep the list's order.
        let groups: Vec<&'static str> = rows
            .iter()
            .map(|message| {
                day_group(
                    message
                        .received_at
                        .with_timezone(&self.timezone)
                        .date_naive(),
                    today,
                )
            })
            .collect();
        let mut elements: Vec<AnyElement> = Vec::with_capacity(rows.len() + 3);
        for (index, message) in rows.into_iter().enumerate() {
            if index == 0 || groups[index - 1] != groups[index] {
                let count = groups
                    .iter()
                    .filter(|group| **group == groups[index])
                    .count();
                elements.push(
                    div()
                        .h(px(26.0))
                        .mt(px(if index == 0 { 2.0 } else { 8.0 }))
                        .px(px(12.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(micro_label(groups[index]))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(palette.muted))
                                .child(count.to_string()),
                        )
                        .into_any_element(),
                );
            }
            elements.push(
                self.message_row(message, now, (pane, comfortable), show_account, context)
                    .into_any_element(),
            );
        }

        div()
            .h_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(pane, |element| {
                element
                    .w(px(THREE_PANE_LIST_WIDTH))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(rgb(palette.border))
            })
            .when(!pane, |element| element.flex_1())
            .when(self.mail.search_open, |element| {
                element.child(self.search_head(matches, query, context))
            })
            .child(
                div()
                    .id("mail-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .when_some(empty, |element, empty| element.child(empty))
                    .children(elements),
            )
    }

    /// One list row. The compact density is one line (avatar, sender column, subject then
    /// preview, chips, time); the comfortable density and the three-pane list stack sender,
    /// subject and preview. Unread is a bold sender and subject, nothing else.
    fn message_row(
        &self,
        message: &MessageSummary,
        now: chrono::DateTime<Utc>,
        (pane, comfortable): (bool, bool),
        show_account: bool,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let selected = self.mail.selected.as_deref() == Some(message.message_key.as_str());
        let key = message.message_key.clone();
        let sender = sender_tile(&message.from_name);
        let account = self.mail.account(&message.account_id);
        let account_email = account.map(|account| account.email.clone());
        let account_color = account.map(|account| crate::theme::tone(account.color));
        let unread_weight = if message.unread {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        };
        let date = div()
            .flex_shrink_0()
            .text_size(px(12.0))
            .text_color(rgb(palette.muted))
            .child({
                // The mail crate formats today's time as 24-hour; the setting decides here.
                let local = message.received_at.with_timezone(&self.timezone);
                if local.date_naive() == now.with_timezone(&self.timezone).date_naive() {
                    self.preferences.clock.time(&local)
                } else {
                    received_label(message.received_at, now, &self.timezone)
                }
            });
        let account_tag = |email: Option<String>| {
            email.map(|email| {
                div()
                    .h(px(20.0))
                    .max_w(px(150.0))
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(palette.muted))
                    .child(div().truncate().child(email))
            })
        };
        // The sender tile, with a small dot in the account colour at its corner.
        let avatar = div()
            .relative()
            .size(px(24.0))
            .flex_shrink_0()
            .child(
                tile(sender.color, sender.letter.to_string(), 24.0)
                    .rounded(px(crate::theme::RADIUS_SEGMENT))
                    .text_size(px(11.0)),
            )
            .when_some(account_color, |element, color| {
                element.child(
                    div()
                        .absolute()
                        .right(px(-3.0))
                        .bottom(px(-3.0))
                        .size(px(8.0))
                        .rounded_full()
                        .bg(rgb(color))
                        .border_2()
                        .border_color(rgb(if selected {
                            palette.selected
                        } else {
                            palette.background
                        })),
                )
            });
        let file_chip = message.has_attachments.then(|| {
            div()
                .h(px(20.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .flex_shrink_0()
                .rounded(px(RADIUS_SM))
                .border_1()
                .border_color(rgb(palette.border))
                .text_size(px(11.0))
                .text_color(rgb(palette.muted))
                .child(icon("icons/paperclip.svg", 11.0, palette.muted))
        });

        let row = div()
            .id(SharedString::from(format!("mail-{}", message.message_key)))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .w_full()
            .flex_shrink_0()
            .px(px(10.0))
            .flex()
            .rounded(px(RADIUS_MD))
            .text_size(px(13.0))
            .when(selected, |element| element.bg(rgb(palette.selected)))
            .when(!selected, |element| {
                element.hover(|style| style.bg(rgb(palette.hover)))
            });
        let row = if pane || comfortable {
            row.flex_col()
                .gap(px(2.0))
                .py(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(avatar)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(if pane { 13.0 } else { 13.5 }))
                                .font_weight(unread_weight)
                                .child(message.from_name.clone()),
                        )
                        .when(show_account, |element| {
                            element.children(account_tag(account_email))
                        })
                        .children(file_chip)
                        .child(date),
                )
                .child(
                    div()
                        .pl(px(32.0))
                        .truncate()
                        .font_weight(unread_weight)
                        .child(message.subject.clone()),
                )
                .child(
                    div()
                        .pl(px(32.0))
                        .truncate()
                        .text_size(px(if pane { 12.5 } else { 13.0 }))
                        .text_color(rgb(palette.muted))
                        .child(message.snippet.clone()),
                )
        } else {
            row.h(px(MAIL_ROW_HEIGHT))
                .items_center()
                .gap(px(10.0))
                .child(avatar)
                .child(
                    div()
                        .w(px(SENDER_COLUMN_WIDTH))
                        .flex_shrink_0()
                        .truncate()
                        .font_weight(unread_weight)
                        .child(message.from_name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            div()
                                .max_w(relative(0.6))
                                .flex_shrink_0()
                                .truncate()
                                .font_weight(unread_weight)
                                .child(message.subject.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(palette.muted))
                                .child(message.snippet.clone()),
                        ),
                )
                .when(show_account, |element| {
                    element.children(account_tag(account_email))
                })
                .children(
                    message
                        .labels
                        .iter()
                        .take(1)
                        .map(|label| label_chip(label.clone())),
                )
                .children(file_chip)
                .child(date.w(px(TIME_COLUMN_WIDTH)).text_right())
        };

        row.on_click(context.listener(move |app, _, _, context| {
            let mark_read = app.preferences.mark_read_on_open;
            app.mail.select(&key, mark_read);
            context.notify();
        }))
    }

    // The actions below change the in-memory list of the demo only. Gmail has no write path for
    // them yet, so the reader turns the buttons off and `MailState::update_selected` ignores them.

    pub(super) fn mail_archive(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.folder = Folder::Archive);
        context.notify();
    }

    pub(super) fn mail_trash(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.folder = Folder::Trash);
        context.notify();
    }

    pub(super) fn mail_mark_unread(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.unread = true);
        context.notify();
    }

    pub(super) fn mail_spam(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.folder = Folder::Spam);
        context.notify();
    }

    /// Moves the open message `step` rows through the list (the reader's up and down).
    pub(super) fn mail_step(&mut self, step: isize, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail.step(step, &query, mark);
        context.notify();
    }

    pub(super) fn mail_toggle_star(&mut self, context: &mut Context<Self>) {
        let (query, mark) = (self.mail_query(context), self.preferences.mark_read_on_open);
        self.mail
            .update_selected(&query, mark, |message| message.starred = !message.starred);
        context.notify();
    }

    /// j, k, e, #, u, s, r, a, f, c, n and / while the list has focus.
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
            "c" | "n" => return self.open_compose(None, window, context),
            "/" => return self.open_search(window, context),
            _ => return,
        }
        context.notify();
    }

    /// Escape undoes one layer, the topmost: the agenda popup, Settings, an open draft (which
    /// asks before it is thrown away), a drag, the event popover, then in Mail the
    /// search text and last the open message.
    pub(super) fn escape_topmost(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if self.agenda_only {
            return window.remove_window();
        }
        // Escape acts like Cancel on the Turn on Mail step, over Settings, also during setup.
        if self.consent.is_some() {
            self.cancel_consent();
            self.focus.focus(window, context);
            return context.notify();
        }
        if self.command_bar.is_some() {
            return self.close_command_bar(window, context);
        }
        if self.delete_confirm.is_some() {
            return self.close_delete_confirm(window, context);
        }
        if self.shortcuts_open {
            self.shortcuts_open = false;
            self.focus.focus(window, context);
            return context.notify();
        }
        if self.calendar_menu.is_some() || self.calendar_layer_open() {
            return self.dismiss_floating(window, context);
        }

        if self.picker_open() {
            self.close_picker(context);
            return;
        }

        let mail = self.module == Module::Mail;
        if self.settings_open {
            self.leave_settings(window, context);
        } else if mail && self.mail.composing() {
            return self.request_discard(window, context);
        } else if self.event_menu.is_some() {
            self.event_menu = None;
        } else if self.gesture.is_some() {
            self.gesture = None;
        } else if !self.multi_selected.is_empty() {
            // After every dialog and menu above.
            self.multi_selected.clear();
        } else if self.selected.is_some() || self.sheet.is_some() {
            self.close_sheet();
        } else if mail && self.mail.more_open {
            self.mail.more_open = false;
        } else if mail && !self.mail_query(context).is_empty() {
            self.mail.search.update(context, |state, context| {
                state.set_value("", window, context)
            });
        } else if mail && self.mail.selected.is_some() {
            self.mail.deselect();
        } else if mail && self.mail.search_open {
            self.mail.search_open = false;
        }
        self.focus.focus(window, context);
        context.notify();
    }
}

/// First letter of the address's domain (`work.example.com` gives W), which tells two accounts of
/// one person apart where the local part is the same.
fn account_letter(email: &str) -> char {
    let domain = email.rsplit_once('@').map_or(email, |(_, domain)| domain);

    domain
        .chars()
        .next()
        .map_or('?', |letter| letter.to_ascii_uppercase())
}

pub(super) fn size_label(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", (bytes / 1000).max(1))
    }
}

/// One reader block. Paragraph spans become one styled text so wrapping stays natural; links are
/// underlined and their destinations are listed below the message.
pub(super) fn render_block(block: &Block, font_size: f32) -> AnyElement {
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
                            font_weight: Some(FontWeight::SEMIBOLD),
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
                            color: Some(rgb(palette.accent).into()),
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
                .text_size(px(font_size))
                .line_height(px(font_size * 1.65))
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
                    .text_size(px(font_size))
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
            .h(px(96.0))
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded(px(crate::theme::RADIUS_MD))
            .border_1()
            .border_dashed()
            .border_color(rgb(palette.border))
            .child(icon("icons/image-off.svg", 16.0, palette.muted))
            .child(muted_text("Remote image not loaded"))
            .into_any_element(),
    }
}

/// A Gmail label on a list row: 18 px, muted on the hover fill.
fn label_chip(text: String) -> Div {
    div()
        .h(px(18.0))
        .px(px(7.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(crate::theme::RADIUS_SM))
        .bg(rgb(p().hover))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().muted))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::account_letter;

    #[test]
    fn account_letter_uses_the_domain_so_one_persons_accounts_differ() {
        assert_eq!(account_letter("habib@work.example.com"), 'W');
        assert_eq!(account_letter("habib@example.com"), 'E');
        assert_eq!(account_letter("no-at-sign"), 'N');
        assert_eq!(account_letter(""), '?');
    }
}

/// The list's group label for a message received on `date`.
fn day_group(date: NaiveDate, today: NaiveDate) -> &'static str {
    match (today - date).num_days() {
        ..=0 => "Today",
        1 => "Yesterday",
        2..=6 => "This week",
        _ => "Earlier",
    }
}

#[cfg(test)]
mod group_tests {
    use super::day_group;
    use chrono::NaiveDate;
    use core::prelude::v1::test;

    #[test]
    fn messages_fall_into_day_groups() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
        let day = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();

        assert_eq!(day_group(day(9), today), "Today");
        assert_eq!(day_group(day(10), today), "Today");
        assert_eq!(day_group(day(8), today), "Yesterday");
        assert_eq!(day_group(day(4), today), "This week");
        assert_eq!(day_group(day(2), today), "Earlier");
    }
}
