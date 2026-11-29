use super::*;
use crate::widgets::{CheckState, checkbox_state, icon};

impl Shell {
    /// The Calendar sidebar: shell top row, month picker, calendars grouped by account.
    pub(super) fn sidebar(&self, context: &mut Context<Self>) -> Div {
        let palette = p();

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
            .child(self.month_picker(context))
            .child(self.account_calendars(context))
            .child(
                div()
                    .h(px(34.0))
                    .px(px(20.0))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
                    .child(if self.syncing {
                        "Syncing…"
                    } else {
                        "Up to date"
                    }),
            )
    }

    fn month_picker(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let mut cells = self.display_month_cells();
        // Keep the trailing visible date in the mini calendar even in six-row months.
        if self.date_visible(*cells.last().unwrap() + Duration::days(1)) {
            for date in &mut cells {
                *date += Duration::days(7);
            }
        }
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let weekdays = if self.preferences.sunday_first {
            ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
        } else {
            ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
        };

        div()
            .px(px(12.0))
            .child(
                div()
                    .h(px(32.0))
                    .mt(px(8.0))
                    .pl(px(6.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.date.format("%B %Y").to_string()),
                    )
                    .child(
                        nav_button("month-prev", "icons/chevron-up.svg", 12.0).on_click(
                            context.listener(|app, _, _, context| {
                                app.date = app.date.with_day(1).unwrap() - Duration::days(1);
                                app.horizontal_fraction = 0.0;
                                context.notify();
                            }),
                        ),
                    )
                    .child(
                        nav_button("month-next", "icons/chevron-down.svg", 12.0).on_click(
                            context.listener(|app, _, _, context| {
                                app.date = (app.date.with_day(1).unwrap() + Duration::days(32))
                                    .with_day(1)
                                    .unwrap();
                                app.horizontal_fraction = 0.0;
                                context.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .mt(px(4.0))
                    .children(weekdays.into_iter().map(|day| {
                        div()
                            .flex_1()
                            .h(px(22.0))
                            .text_center()
                            .line_height(px(22.0))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(palette.muted))
                            .child(day)
                    })),
            )
            .children(cells.chunks(7).enumerate().map(|(row, dates)| {
                div()
                    .flex()
                    .h(px(28.0))
                    .mt(px(2.0))
                    .children(dates.iter().enumerate().map(|(column, date)| {
                        let date = *date;
                        div()
                            .id(("month-day", row * 7 + column))
                            .flex_1()
                            .h(px(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(self.date_visible(date), |element| {
                                element.bg(rgb(palette.sidebar_accent))
                            })
                            .when(
                                !self.date_visible(date - Duration::days(1)) || column == 0,
                                |element| element.rounded_l(px(8.0)),
                            )
                            .when(
                                !self.date_visible(date + Duration::days(1)) || column == 6,
                                |element| element.rounded_r(px(8.0)),
                            )
                            .text_color(rgb(if date.month() == self.date.month() {
                                palette.foreground
                            } else {
                                palette.muted
                            }))
                            .when(date.month() != self.date.month(), |element| {
                                element.font_weight(FontWeight::MEDIUM)
                            })
                            .when(date == today, |element| {
                                element
                                    .rounded(px(8.0))
                                    .bg(rgb(palette.accent))
                                    .text_color(rgb(palette.accent_foreground))
                            })
                            .hover(|style| style.bg(rgb(palette.hover)))
                            .on_click(context.listener(move |app, _, _, context| {
                                app.date = date;
                                app.horizontal_fraction = 0.0;
                                tracing::info!(action = "date_selected");
                                context.notify();
                            }))
                            .child(date.day().to_string())
                    }))
            }))
    }

    /// One block per account: an account checkbox, then its calendars. Colours are the account's.
    fn account_calendars(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();

        div()
            .id("account-calendars")
            .px(px(12.0))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(
                self.snapshot
                    .accounts
                    .iter()
                    .filter(|account| !account.calendars.is_empty())
                    .map(|account| {
                        let account_id = account.account_id.clone();
                        let color = account.color();
                        let shown = account
                            .calendars
                            .iter()
                            .filter(|calendar| !self.hidden_calendars.contains(&calendar.key))
                            .count();
                        let state = if shown == 0 {
                            CheckState::Off
                        } else if shown == account.calendars.len() {
                            CheckState::On
                        } else {
                            CheckState::Mixed
                        };
                        div()
                            .mt(px(12.0))
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(rgb(palette.divider))
                            .child(
                                div()
                                    .id(SharedString::from(format!("account-{account_id}")))
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                                        context.stop_propagation()
                                    })
                                    .h(px(30.0))
                                    .px(px(6.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .rounded(px(8.0))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(palette.sidebar_accent)))
                                    .child(checkbox_state(color, state))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(account.email.clone()),
                                    )
                                    .when(account.needs_reconnect(), |element| {
                                        element.child(icon(
                                            "icons/triangle-alert.svg",
                                            14.0,
                                            palette.destructive,
                                        ))
                                    })
                                    .on_click(context.listener(move |app, _, _, context| {
                                        app.toggle_account_calendars(&account_id, context)
                                    })),
                            )
                            .children(account.calendars.iter().map(|calendar| {
                                let calendar_key = calendar.key.clone();
                                calendar_toggle(
                                    SharedString::from(format!("calendar-{}", calendar.key)),
                                    SharedString::from(calendar.summary.clone()),
                                    calendar.color,
                                    !self.hidden_calendars.contains(&calendar.key),
                                )
                                .on_click(context.listener(
                                    move |app, _, _, context| {
                                        if !app.hidden_calendars.remove(&calendar_key) {
                                            app.hidden_calendars.insert(calendar_key.clone());
                                        }
                                        tracing::info!(action = "calendar_visibility_changed");
                                        context.notify();
                                    },
                                ))
                            }))
                    }),
            )
    }

    /// The account checkbox: hides all of an account's calendars, or shows them all again.
    pub(super) fn toggle_account_calendars(
        &mut self,
        account_id: &str,
        context: &mut Context<Self>,
    ) {
        let Some(account) = self
            .snapshot
            .accounts
            .iter()
            .find(|account| account.account_id == account_id)
        else {
            return;
        };
        let keys: Vec<String> = account
            .calendars
            .iter()
            .map(|calendar| calendar.key.clone())
            .collect();
        if keys.iter().any(|key| !self.hidden_calendars.contains(key)) {
            self.hidden_calendars.extend(keys);
        } else {
            for key in &keys {
                self.hidden_calendars.remove(key);
            }
        }
        tracing::info!(action = "account_visibility_changed");
        context.notify();
    }
}
