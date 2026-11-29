use super::*;
use crate::widgets::{Tone, banner, ghost_button};
use chrome::{CONTROLS_WIDTH, TOP_ROW};

impl Render for Shell {
    fn render(&mut self, window: &mut Window, context: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("brief-app")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .text_color(rgb(p().foreground))
            .text_size(px(13.0))
            .bg(rgb(p().background))
            .font_family(crate::theme::FONT)
            .on_key_down(
                context.listener(|app, event: &KeyDownEvent, window, context| {
                    if app.first_run.is_none() && app.shell_shortcut(event, window, context) {
                        return;
                    }
                    let plain = !event.keystroke.modifiers.control
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.platform;
                    let free =
                        app.first_run.is_none() && !app.settings_open && app.selected.is_none();
                    if free && plain && app.module == Module::Mail {
                        app.mail_key(event, window, context);
                    }
                    if free && plain && app.module == Module::Calendar {
                        match event.keystroke.key.as_str() {
                            "w" => app.set_month_view(false, context),
                            "m" => app.set_month_view(true, context),
                            "t" => {
                                app.go_today();
                                context.notify();
                            }
                            _ => (),
                        }
                    }
                    if event.keystroke.key == "escape" {
                        app.view_menu_open = false;
                        app.close_settings();
                        app.close_editor();
                        app.gesture = None;
                        app.mail_escape(context);
                        if app.agenda_only {
                            window.remove_window();
                        } else {
                            app.focus.focus(window, context);
                            context.notify();
                        }
                    }
                }),
            )
            .on_mouse_move(
                context.listener(|app, event: &MouseMoveEvent, window, context| {
                    app.move_gesture(event.position, window, context)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                context.listener(|app, _, window, context| app.finish_gesture(window, context)),
            );
        if self.agenda_only {
            return root.child(self.agenda(context)).into_any_element();
        }
        let (sidebar, content) = match self.module {
            Module::Calendar => (
                self.sidebar(context).into_any_element(),
                self.calendar_content(window, context).into_any_element(),
            ),
            Module::Mail => (
                self.mail_sidebar(context).into_any_element(),
                self.mail_content(window, context).into_any_element(),
            ),
        };
        root = root
            .child(sidebar)
            .child(content)
            .child(self.window_controls());
        if self.view_menu_open && self.module == Module::Calendar {
            root =
                root.child(
                    div()
                        .absolute()
                        .top(px(TOP_ROW - 4.0))
                        .right(px(CONTROLS_WIDTH + 200.0))
                        .w(px(168.0))
                        .p_1()
                        .rounded(px(14.0))
                        .bg(rgb(p().popover))
                        .border_1()
                        .border_color(rgb(p().border))
                        .shadow_lg()
                        .child(
                            button("view-week", "Week · W")
                                .border_0()
                                .bg(rgb(p().popover))
                                .justify_start()
                                .on_click(context.listener(|app, _, _, context| {
                                    app.set_month_view(false, context)
                                })),
                        )
                        .child(
                            button("view-month", "Month · M")
                                .border_0()
                                .bg(rgb(p().popover))
                                .justify_start()
                                .on_click(context.listener(|app, _, _, context| {
                                    app.set_month_view(true, context)
                                })),
                        ),
                );
        }
        if self.selected.is_some() && !self.settings_open && self.module == Module::Calendar {
            root = if self.editor.is_some() {
                root.child(self.editor_view(context))
            } else {
                root.child(self.details(context))
            };
        }
        if self.mail.composing() && !self.settings_open {
            root = root.child(self.compose_view(context));
        }
        if self.first_run.is_some() {
            root = root.child(self.first_run_view(context));
        }
        if self.settings_open {
            root = root.child(self.settings(context));
        }

        root.into_any_element()
    }
}

impl Shell {
    /// The content's top row: drag area, view selector, New, Today and the arrows. It keeps the
    /// right edge clear for the floating window controls.
    fn calendar_top_row(&self, context: &mut Context<Self>) -> Div {
        let palette = p();

        div()
            .h(px(TOP_ROW))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .pl_6()
            .pr(px(CONTROLS_WIDTH))
            .child(self.drag_filler())
            .child(
                button(
                    "view-selector",
                    if self.month_view { "Month" } else { "Week" },
                )
                .child(crate::widgets::icon(
                    "icons/chevron-down.svg",
                    14.0,
                    palette.muted,
                ))
                .on_click(context.listener(|app, _, _, context| {
                    app.view_menu_open = !app.view_menu_open;
                    context.notify();
                })),
            )
            .child(button("new-event", "New").on_click(
                context.listener(|app, _, window, context| app.new_event(window, context)),
            ))
            .child(
                button("today", "Today").on_click(context.listener(|app, _, _, context| {
                    app.go_today();
                    app.horizontal_fraction = 0.0;
                    context.notify();
                })),
            )
            .child(
                icon_button(
                    "previous",
                    if self.month_view {
                        "icons/chevron-up.svg"
                    } else {
                        "icons/chevron-left.svg"
                    },
                )
                .on_click(context.listener(|app, _, _, context| app.navigate(-7, context))),
            )
            .child(
                icon_button(
                    "next",
                    if self.month_view {
                        "icons/chevron-down.svg"
                    } else {
                        "icons/chevron-right.svg"
                    },
                )
                .on_click(context.listener(|app, _, _, context| app.navigate(7, context))),
            )
    }

    /// Names the accounts that need Google again; the cached events below stay readable.
    fn reconnect_banner(&self, context: &mut Context<Self>) -> Option<Div> {
        let accounts = self.accounts_needing_reconnect();
        if accounts.is_empty() {
            return None;
        }
        let names = accounts
            .iter()
            .map(|account| account.email.clone())
            .collect::<Vec<_>>()
            .join(", ");

        Some(
            div().px_4().pb_2().flex_shrink_0().child(
                banner(
                    Tone::Danger,
                    "icons/triangle-alert.svg",
                    format!("Reconnect Google for {names}. Showing the last saved events."),
                )
                .child(ghost_button("reconnect-google", "Reconnect").on_click(
                    context.listener(|app, _, window, context| {
                        app.open_settings("accounts", window, context)
                    }),
                )),
            ),
        )
    }

    fn calendar_content(&self, window: &mut Window, context: &mut Context<Self>) -> Div {
        let first_date = self.date;
        let notices = self.notices();
        let all_events = self.events();
        let day_width = ((f32::from(window.viewport_size().width) - self.sidebar_width() - GUTTER)
            / 7.0)
            .max(80.0);

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(p().background))
            .child(self.calendar_top_row(context))
            .when_some(self.reconnect_banner(context), |element, banner| {
                element.child(banner)
            })
            .child(
                div()
                    .h(px(40.0))
                    .flex_shrink_0()
                    .px_5()
                    .flex()
                    .items_end()
                    .pb_1()
                    .child(
                        div()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(p().foreground))
                            .child(self.date.format("%B %Y").to_string()),
                    ),
            )
            .when(!self.month_view, |element| {
                element
                    .child(
                        div()
                            .h(px(26.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(rgb(p().border))
                            .child(
                                div()
                                    .w(px(GUTTER))
                                    .flex_shrink_0()
                                    .text_center()
                                    .text_size(px(9.0))
                                    .text_color(rgb(p().muted))
                                    .child("GMT+7"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .h_full()
                                    .overflow_hidden()
                                    .on_scroll(context.listener(Self::scroll_timeline))
                                    .children((0..8).map(|day| {
                                        let date = first_date + Duration::days(day);
                                        let today = date
                                            == Utc::now()
                                                .with_timezone(&self.timezone)
                                                .date_naive();
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(
                                                (day as f32 - self.horizontal_fraction) * day_width
                                            ))
                                            .h_full()
                                            .w(px(day_width))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap_2()
                                            .text_color(rgb(if today {
                                                p().foreground
                                            } else {
                                                p().muted
                                            }))
                                            .child(date.format("%a").to_string())
                                            .child(
                                                div()
                                                    .w(px(20.0))
                                                    .h(px(22.0))
                                                    .rounded_md()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when(today, |element| {
                                                        element
                                                            .bg(rgb(p().accent))
                                                            .text_color(rgb(p().accent_foreground))
                                                    })
                                                    .child(date.day().to_string()),
                                            )
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .h(px(24.0))
                            .flex_shrink_0()
                            .flex()
                            .border_b_1()
                            .border_color(rgb(p().border))
                            .child(
                                div()
                                    .w(px(GUTTER))
                                    .flex_shrink_0()
                                    .text_size(px(9.0))
                                    .text_color(rgb(p().muted))
                                    .pt_2()
                                    .text_center()
                                    .child("all-day"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .h_full()
                                    .overflow_hidden()
                                    .on_scroll(context.listener(Self::scroll_timeline))
                                    .children((0..8).map(|day| {
                                        let date = first_date + Duration::days(day);
                                        div()
                                            .absolute()
                                            .top_0()
                                            .left(px(
                                                (day as f32 - self.horizontal_fraction) * day_width
                                            ))
                                            .h_full()
                                            .w(px(day_width))
                                            .overflow_hidden()
                                            .children(
                                                all_events
                                                    .iter()
                                                    .filter(|event| {
                                                        event.all_day
                                                            && event
                                                                .start
                                                                .with_timezone(&self.timezone)
                                                                .date_naive()
                                                                <= date
                                                            && event
                                                                .end
                                                                .with_timezone(&self.timezone)
                                                                .date_naive()
                                                                > date
                                                            && self.calendar_visible(event)
                                                    })
                                                    .map(|event| {
                                                        let event = event.clone();
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "all-day-{}-{day}",
                                                                event.event_id
                                                            )))
                                                            .m_1()
                                                            .px_2()
                                                            .rounded_md()
                                                            .text_size(px(10.0))
                                                            .bg(rgb(event.color).opacity(0.2))
                                                            .cursor_pointer()
                                                            .child(event.title.clone())
                                                            .on_click(context.listener(
                                                                move |app, _, _, context| {
                                                                    app.show_details(
                                                                        event.clone(),
                                                                        context,
                                                                    )
                                                                },
                                                            ))
                                                    }),
                                            )
                                    })),
                            ),
                    )
                    .child(self.week_grid(window, context))
            })
            .when(self.month_view, |element| {
                element.child(self.month_grid(context))
            })
            .when(!notices.is_empty(), |element| {
                element.child(
                    div()
                        .absolute()
                        .bottom_3()
                        .right_3()
                        .max_w(px(420.0))
                        .p_3()
                        .rounded_md()
                        .bg(rgb(p().popover))
                        .text_size(px(11.0))
                        .text_color(rgb(p().foreground))
                        .children(notices.into_iter().map(|notice| div().child(notice))),
                )
            })
    }
}
