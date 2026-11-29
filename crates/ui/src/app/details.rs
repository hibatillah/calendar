use super::*;
use crate::widgets::{danger_button, primary_button};

impl Shell {
    pub(super) fn show_details(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        self.selected = Some(event);
        context.notify();
    }

    /// Account email and calendar name for a view key, for the details popover.
    pub(super) fn calendar_label(&self, calendar_key: &str) -> String {
        self.snapshot
            .accounts
            .iter()
            .find_map(|account| {
                account
                    .calendars
                    .iter()
                    .find(|calendar| calendar.key == calendar_key)
                    .map(|calendar| format!("{} · {}", calendar.summary, account.email))
            })
            .unwrap_or_default()
    }

    pub(super) fn details(&self, context: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected.as_ref().unwrap();
        // Show the placement while saving, not the version the popover was opened with.
        let current = self.events();
        let event = current
            .iter()
            .find(|event| event.event_id == selected.event_id)
            .unwrap_or(selected);
        let start = event.start.with_timezone(&self.timezone);
        let end = event.end.with_timezone(&self.timezone);
        let when = if event.all_day {
            let last_day = end.date_naive() - Duration::days(1);
            if last_day > start.date_naive() {
                format!(
                    "{} – {}",
                    start.format("%a %b %-d"),
                    last_day.format("%a %b %-d")
                )
            } else {
                start.format("%A, %B %-d").to_string()
            }
        } else if start.date_naive() == end.date_naive() {
            format!(
                "{} · {} – {}",
                start.format("%A, %B %-d"),
                start.format("%H:%M"),
                end.format("%H:%M")
            )
        } else {
            format!(
                "{} – {}",
                start.format("%a %b %-d %H:%M"),
                end.format("%a %b %-d %H:%M")
            )
        };
        // An icon column and the value, as in the canvas popover.
        let row = |icon_path: &'static str, value: String| {
            div()
                .flex()
                .gap(px(12.0))
                .text_size(px(13.0))
                .line_height(px(18.0))
                .child(
                    div()
                        .mt(px(1.0))
                        .child(crate::widgets::icon(icon_path, 16.0, p().muted)),
                )
                .child(div().flex_1().min_w_0().child(value))
        };

        let saving = self.is_saving(&event.event_id);
        let writable = self.can_write(event);
        let (edit, delete) = (event.clone(), event.clone());

        popover(
            div()
                .child(div().h(px(6.0)).rounded_t(px(13.0)).bg(rgb(event.color)))
                .child(
                    div()
                        .p(px(16.0))
                        .pt(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(17.0))
                                        .line_height(px(22.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(event.title.clone()),
                                )
                                .child(nav_button("close-editor", "icons/x.svg", 14.0).on_click(
                                    context.listener(|app, _, window, context| {
                                        app.selected = None;
                                        app.focus.focus(window, context);
                                        context.notify();
                                    }),
                                )),
                        )
                        .child(row("icons/clock.svg", when))
                        .when(!event.location.is_empty(), |element| {
                            element.child(row("icons/map-pin.svg", event.location.clone()))
                        })
                        .when(!event.description.is_empty(), |element| {
                            element.child(row("icons/text-align-start.svg", event.description.clone()))
                        })
                        .child(
                            div()
                                .flex()
                                .gap(px(12.0))
                                .text_size(px(13.0))
                                .line_height(px(18.0))
                                .child(
                                    div().mt(px(3.0)).mx(px(2.0)).size(px(12.0)).rounded(px(4.0)).bg(rgb(event.color)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.calendar_label(&event.calendar_id)),
                                ),
                        )
                        .when(
                            self.snapshot.recurring.contains(&event.event_id),
                            |element| element.child(note(RECURRING_NOTE, p().muted)),
                        )
                        .when(!writable, |element| {
                            element.child(note(
                                brief_sync::WriteError::ReadOnly.to_string(),
                                p().muted,
                            ))
                        })
                        .when(saving, |element| {
                            element.child(note(
                                if self
                                    .writes
                                    .iter()
                                    .any(|write| write.unknown && write.event_key == event.event_id)
                                {
                                    "This change may have been saved. Waiting for Google to confirm."
                                } else {
                                    "Saving…"
                                },
                                p().muted,
                            ))
                        })
                        .when(writable && !saving, |element| {
                            element.child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(primary_button("edit-event", "Edit").on_click(
                                        context.listener(move |app, _, window, context| {
                                            app.open_editor(edit.clone(), false, window, context)
                                        }),
                                    ))
                                    .child(danger_button("delete-event", "Delete").on_click(
                                        context.listener(move |app, _, _, context| {
                                            app.delete_event(delete.clone(), context)
                                        }),
                                    )),
                            )
                        }),
                ),
        )
    }
}
