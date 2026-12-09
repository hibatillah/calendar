//! The Calendar sidebar: search, mini month, calendars grouped by account and the sync status.

use super::*;
use crate::theme::RADIUS_MD;
use crate::widgets::icon;

/// Reports the bounds of the element that holds it, for a menu that opens beside it.
fn report_bounds(cell: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if cell.get() != Some(bounds) {
                cell.set(Some(bounds));
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// Height of one date row of the mini month.
const MINI_ROW: f32 = 28.0;
/// The today chip of the mini month.
const TODAY_CHIP: f32 = 24.0;

impl Shell {
    /// Content of the Calendar sidebar column (the shell draws the frame and its width).
    pub(super) fn calendar_sidebar(&self, context: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.calendar_search(context))
            .child(self.month_picker(context))
            .child(self.account_calendars(context))
            .child(self.calendar_sync_status(context))
    }

    /// The sidebar's 50 px top row: hide button, then search (the command bar) and New event. It
    /// drags the window.
    fn calendar_search(&self, context: &mut Context<Self>) -> Div {
        // Empty space drags the window; the buttons occlude, so they stop the drag.
        super::chrome::movable(div())
            .h(px(crate::theme::HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(10.0))
            .child(
                crate::widgets::nav_button("hide-sidebar", "icons/panel-left.svg", 15.0)
                    .debug_selector(|| "hide-sidebar".into())
                    .on_click(
                        context
                            .listener(|app, _, _, context| app.set_sidebar_hidden(true, context)),
                    ),
            )
            .child(div().flex_1())
            .child(
                crate::widgets::nav_button("search", "icons/search.svg", 15.0)
                    .debug_selector(|| "search".into())
                    .on_click(
                        context.listener(|app, _, window, context| {
                            app.open_command_bar(window, context)
                        }),
                    ),
            )
            .child(
                crate::widgets::nav_button("new-event", "icons/plus.svg", 15.0)
                    .debug_selector(|| "new-event".into())
                    .on_click(
                        context.listener(|app, _, window, context| app.new_event(window, context)),
                    ),
            )
    }

    /// "Synced" with a green dot, or what is wrong; the sidebar's last row.
    fn calendar_sync_status(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let (color, text): (u32, String) = if !self.accounts_needing_reconnect().is_empty() {
            (palette.destructive, "Reconnect needed".into())
        } else if self.snapshot.connectivity().is_offline() {
            (
                palette.destructive,
                match self.last_sync_clock() {
                    Some(clock) => format!("Offline · saved at {clock}"),
                    None => "Offline".into(),
                },
            )
        } else if self.syncing {
            (palette.muted, "Syncing…".into())
        } else if self.store_error.is_some() {
            (palette.destructive, "Could not read the cache".into())
        } else {
            (
                palette.success,
                self.snapshot
                    .connectivity()
                    .last_successful_sync
                    .map_or_else(
                        || "Up to date".to_owned(),
                        |time| format!("Synced {}", synced_ago((Utc::now() - time).num_minutes())),
                    ),
            )
        };

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(10.0))
            .pt(px(8.0))
            .pb(px(10.0))
            .text_size(px(11.5))
            .text_color(rgb(palette.muted))
            .child(
                crate::widgets::nav_button("calendar-help", "icons/ellipsis.svg", 15.0)
                    .debug_selector(|| "calendar-help".into())
                    .relative()
                    .child(report_bounds(self.help_anchor.clone()))
                    .when(self.help_menu_open, |button| button.bg(rgb(palette.hover)))
                    .on_click(context.listener(|app, _, _, context| {
                        app.help_menu_open = !app.help_menu_open;
                        app.close_zone_and_days();
                        context.notify();
                    })),
            )
            .child(
                div()
                    .size(px(6.0))
                    .ml(px(8.0))
                    .mr(px(6.0))
                    .rounded_full()
                    .bg(rgb(color)),
            )
            .child(div().flex_1().truncate().child(text))
    }

    fn month_picker(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let focus_month = self.focus_date().month();
        let title_text = self.focus_date().format("%B %Y").to_string();
        let month_title = title_text.clone();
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
            .px(px(4.0))
            .pt(px(20.0))
            .child(
                div()
                    .h(px(26.0))
                    .pl(px(8.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .debug_selector(move || format!("mini-month-{month_title}"))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title_text),
                    )
                    .child(
                        nav_button("month-prev", "icons/chevron-up.svg", 12.0).on_click(
                            context.listener(|app, _, _, context| {
                                app.shift_mini_month(false);
                                context.notify();
                            }),
                        ),
                    )
                    .child(
                        nav_button("month-next", "icons/chevron-down.svg", 12.0).on_click(
                            context.listener(|app, _, _, context| {
                                app.shift_mini_month(true);
                                context.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .mt(px(2.0))
                    .children(weekdays.into_iter().map(|day| {
                        div()
                            .flex_1()
                            .h(px(20.0))
                            .text_center()
                            .line_height(px(20.0))
                            .text_size(px(10.5))
                            .text_color(rgb(palette.muted))
                            .child(day)
                    })),
            )
            .children(cells.chunks(7).enumerate().map(|(row, dates)| {
                div()
                    .flex()
                    .h(px(MINI_ROW))
                    .children(dates.iter().enumerate().map(|(column, date)| {
                        let date = *date;
                        div()
                            .id(("month-day", row * 7 + column))
                            .flex_1()
                            .h(px(MINI_ROW))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .when(self.date_visible(date), |element| {
                                element.bg(rgb(palette.track))
                            })
                            .when(
                                !self.date_visible(date - Duration::days(1)) || column == 0,
                                |element| element.rounded_l(px(RADIUS_MD)),
                            )
                            .when(
                                !self.date_visible(date + Duration::days(1)) || column == 6,
                                |element| element.rounded_r(px(RADIUS_MD)),
                            )
                            .text_color(rgb(if date.month() == focus_month {
                                palette.foreground
                            } else {
                                palette.faint
                            }))
                            .when(date != today, |element| {
                                element.hover(|style| style.bg(rgb(palette.hover)))
                            })
                            .on_click(context.listener(move |app, _, _, context| {
                                app.select_date(date);
                                tracing::info!(action = "date_selected");
                                context.notify();
                            }))
                            .child(
                                div()
                                    .size(px(TODAY_CHIP))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(date == today, |chip| {
                                        chip.rounded(px(crate::theme::RADIUS_CHIP))
                                            .bg(rgb(palette.today))
                                            .text_color(rgb(palette.on_today))
                                    })
                                    .child(date.day().to_string()),
                            )
                    }))
            }))
    }

    /// One block per account: its address with a chevron that folds the list, then its calendars
    /// with a coloured tick, and "Add calendar account".
    fn account_calendars(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();

        div()
            .id("account-calendars")
            .px(px(6.0))
            .pt(px(22.0))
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
                        let collapsed = self.collapsed_accounts.contains(&account.account_id);
                        div()
                            .child(
                                div()
                                    .id(SharedString::from(format!("account-{account_id}")))
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                                        context.stop_propagation()
                                    })
                                    .h(px(26.0))
                                    .mb(px(6.0))
                                    .px(px(8.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .rounded(px(RADIUS_MD))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(palette.sidebar_hover)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.0))
                                            .text_color(rgb(palette.muted))
                                            .child(account.email.clone()),
                                    )
                                    .when(account.needs_reconnect(), |element| {
                                        element.child(icon(
                                            "icons/triangle-alert.svg",
                                            14.0,
                                            palette.destructive,
                                        ))
                                    })
                                    .child(icon(
                                        if collapsed {
                                            "icons/chevron-right.svg"
                                        } else {
                                            "icons/chevron-down.svg"
                                        },
                                        12.0,
                                        palette.muted,
                                    ))
                                    .on_click(context.listener(move |app, _, _, context| {
                                        if !app.collapsed_accounts.remove(&account_id) {
                                            app.collapsed_accounts.insert(account_id.clone());
                                        }
                                        context.notify();
                                    })),
                            )
                            .when(!collapsed, |block| {
                                block.children(account.calendars.iter().map(|calendar| {
                                    let calendar_key = calendar.key.clone();
                                    let tile_key = calendar.key.clone();
                                    let menu_key = calendar.key.clone();
                                    let current = self
                                        .upcoming_panel
                                        .as_ref()
                                        .is_some_and(|panel| panel.calendar_key == calendar.key);
                                    calendar_row(
                                        SharedString::from(format!("calendar-{}", calendar.key)),
                                        SharedString::from(calendar.summary.clone()),
                                        crate::theme::tone(
                                            self.calendar_color_override(&calendar.key)
                                                .unwrap_or(calendar.color),
                                        ),
                                        (
                                            !self.hidden_calendars.contains(&calendar.key),
                                            super::upcoming::is_feed(
                                                &calendar.key,
                                                calendar.writable,
                                            ),
                                            current,
                                            self.calendar_menu
                                                .as_ref()
                                                .is_some_and(|(key, _)| key == &calendar.key),
                                        ),
                                        self.snapshot.calendar_extras(&calendar.key).is_default,
                                        Some(Box::new(context.listener(
                                            move |app, event: &MouseDownEvent, _, context| {
                                                app.calendar_menu =
                                                    Some((menu_key.clone(), event.position));
                                                app.calendar_menu_colors = false;
                                                context.notify();
                                            },
                                        ))),
                                        Some(Box::new(context.listener(
                                            move |app, _, _, context| {
                                                app.toggle_calendar_visibility(&tile_key);
                                                tracing::info!(
                                                    action = "calendar_visibility_changed"
                                                );
                                                context.notify();
                                            },
                                        ))),
                                    )
                                    .on_click(
                                        context.listener(move |app, _, _, context| {
                                            app.toggle_upcoming(&calendar_key, context);
                                            tracing::info!(action = "calendar_panel_toggled");
                                        }),
                                    )
                                }))
                            })
                    }),
            )
            .child(
                div()
                    .id("add-calendar-account")
                    .occlude()
                    .cursor_pointer()
                    .debug_selector(|| "add-calendar-account".into())
                    .h(px(30.0))
                    .mt(px(10.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .text_size(px(13.0))
                    .text_color(rgb(palette.muted))
                    .hover(|style| style.bg(rgb(palette.sidebar_hover)))
                    .child(icon("icons/plus.svg", 15.0, palette.muted))
                    .child("Add calendar account")
                    .on_click(context.listener(|app, _, window, context| {
                        app.open_settings("accounts", window, context)
                    })),
            )
    }
}

/// "just now", "2 min ago", "3 h ago" or "2 days ago" for a sync `minutes` ago.
pub(super) fn synced_ago(minutes: i64) -> String {
    match minutes {
        ..=0 => "just now".to_owned(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::synced_ago;
    use core::prelude::v1::test;

    #[test]
    fn the_sync_age_reads_as_minutes_hours_or_days() {
        assert_eq!(synced_ago(-3), "just now");
        assert_eq!(synced_ago(0), "just now");
        assert_eq!(synced_ago(2), "2 min ago");
        assert_eq!(synced_ago(59), "59 min ago");
        assert_eq!(synced_ago(60), "1 h ago");
        assert_eq!(synced_ago(1440), "1 days ago");
    }
}
