use super::*;

impl Shell {
    pub(super) fn week_grid(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let day_width = self.day_width(window);
        let width = day_width * 7.0;
        let first_date = self.date;
        let visible: Vec<_> = self
            .events()
            .iter()
            .filter(|event| self.calendar_visible(event))
            .cloned()
            .collect();
        let placements = range_layout(&visible, first_date, 8, self.timezone);
        let mut grid = div().relative().w(px(width + GUTTER)).h(px(24.0 * HOUR));
        grid = grid.child(self.working_marker_layer(
            first_date,
            day_width,
            self.horizontal_fraction * day_width,
        ));
        for hour in 0..24 {
            let top = hour as f32 * HOUR;
            // The hour line starts at the day columns; its label is centred on it in the gutter.
            grid = grid
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .left(px(GUTTER))
                        .right_0()
                        .h(px(1.0))
                        .bg(rgb(p().border)),
                )
                .when(hour > 0, |grid| {
                    grid.child(
                        div()
                            .absolute()
                            .top(px(top - 7.0))
                            .left_0()
                            .w(px(GUTTER - 8.0))
                            .h(px(14.0))
                            .text_right()
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(rgb(p().muted))
                            .child(format!("{hour:02}:00")),
                    )
                });
        }
        let horizontal_offset = self.horizontal_fraction * day_width;
        let mut days_grid = div()
            .absolute()
            .left(px(GUTTER))
            .top_0()
            .w(px(width))
            .h_full()
            .overflow_hidden();
        for day in 0..8 {
            days_grid = days_grid.child(
                div()
                    .id(("day-grid", day as usize))
                    .absolute()
                    .left(px(day as f32 * day_width - horizontal_offset))
                    .top_0()
                    .w(px(day_width))
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(p().border))
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(|app, event: &MouseDownEvent, window, context| {
                            app.begin_create(event.position, window, context)
                        }),
                    ),
            );
        }
        for placement in placements {
            let Some(event) = visible
                .iter()
                .find(|event| event.event_id == placement.event_id)
                .cloned()
            else {
                continue;
            };
            let event_width = (day_width - 7.0) / placement.column_count as f32;
            // The 2 px ring in the background colour separates stacked events; the fill sits inside it.
            let height =
                ((placement.end_minute - placement.start_minute) * HOUR / 60.0 - 2.0).max(22.0);
            let drag_event = event.clone();
            let resize_event = event.clone();
            let saving = self.is_saving(&event.event_id);
            days_grid = days_grid.child(
                div()
                    .id(SharedString::from(format!(
                        "{}-{}",
                        event.event_id,
                        first_date + Duration::days(placement.day as i64)
                    )))
                    .absolute()
                    .left(px(placement.day as f32 * day_width - horizontal_offset
                        + placement.column as f32 * event_width
                        + 1.0))
                    .top(px(placement.start_minute * HOUR / 60.0 - 1.0))
                    .w(px(event_width
                        + 2.0
                        + if placement.column + 1 < placement.column_count {
                            (event_width * 0.18).min(22.0)
                        } else {
                            0.0
                        }))
                    .h(px(height + 4.0))
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_2()
                    .border_color(rgb(p().background))
                    .bg(rgb(event_surface(event.color)))
                    .cursor_pointer()
                    .when(saving, |element| element.opacity(0.6))
                    .hover(|style| style.bg(rgb(event_hover_surface(event.color))))
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(move |app, event: &MouseDownEvent, _, context| {
                            context.stop_propagation();
                            app.begin_gesture(
                                GestureKind::Move,
                                drag_event.clone(),
                                event.position,
                                context,
                            )
                        }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("resize-{}", event.event_id)))
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .h(px(6.0))
                            .cursor_row_resize()
                            .on_mouse_down(
                                MouseButton::Left,
                                context.listener(move |app, event: &MouseDownEvent, _, context| {
                                    context.stop_propagation();
                                    app.begin_gesture(
                                        GestureKind::Resize,
                                        resize_event.clone(),
                                        event.position,
                                        context,
                                    )
                                }),
                            ),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .text_size(px(12.0))
                            .line_height(px(15.0))
                            .text_color(rgb(p().foreground))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(calendar_pipe(event.color))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(event.title.clone()),
                                    ),
                            )
                            .when(height > 38.0, |element| {
                                element.child(
                                    div()
                                        .text_color(rgb(crate::theme::mix(
                                            event.color,
                                            p().foreground,
                                            0.62,
                                        )))
                                        .text_size(px(11.0))
                                        .line_height(px(14.0))
                                        .truncate()
                                        .font_weight(FontWeight::NORMAL)
                                        .child(if saving {
                                            "Saving…".to_owned()
                                        } else {
                                            format!(
                                                "{} – {}",
                                                event
                                                    .start
                                                    .with_timezone(&self.timezone)
                                                    .format("%H:%M"),
                                                event
                                                    .end
                                                    .with_timezone(&self.timezone)
                                                    .format("%H:%M")
                                            )
                                        }),
                                )
                            }),
                    ),
            );
        }
        let now = Utc::now().with_timezone(&self.timezone);
        let today_offset = (now.date_naive() - first_date).num_days();
        let now_top = (now.hour() * 60 + now.minute()) as f32 * HOUR / 60.0;
        let mut now_marks = Vec::new();
        if (0..8).contains(&today_offset) {
            // One line across every day with a dot at its left end and the time in the gutter.
            now_marks.push(
                div()
                    .absolute()
                    .left(px(GUTTER))
                    .top(px(now_top - 0.75))
                    .w(px(width))
                    .h(px(1.5))
                    .bg(rgb(p().accent))
                    .into_any_element(),
            );
            now_marks.push(
                div()
                    .absolute()
                    .left(px(GUTTER - 4.0))
                    .top(px(now_top - 4.0))
                    .size(px(8.0))
                    .rounded_full()
                    .bg(rgb(p().accent))
                    .into_any_element(),
            );
            now_marks.push(
                div()
                    .absolute()
                    .left_0()
                    .top(px(now_top - 7.0))
                    .w(px(GUTTER - 8.0))
                    .h(px(14.0))
                    .text_right()
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p().accent))
                    .bg(rgb(p().background))
                    .child(now.format("%H:%M").to_string())
                    .into_any_element(),
            );
        }
        div()
            .id("week-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                grid.child(days_grid)
                    .children(now_marks)
                    .on_scroll(context.listener(Self::scroll_timeline)),
            )
    }

    pub(super) fn month_grid(&self, context: &mut Context<Self>) -> impl IntoElement {
        let cells = self.display_month_cells();
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let all_events = self.events();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(28.0))
                    .flex()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(p().border))
                    .text_size(px(12.0))
                    .children(
                        (if self.preferences.sunday_first {
                            ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
                        } else {
                            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                        })
                        .into_iter()
                        .map(|day| {
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p().muted))
                                .child(day)
                        }),
                    ),
            )
            .children(cells.chunks(7).enumerate().map(|(row, dates)| {
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(dates.iter().enumerate().map(|(column, date)| {
                        let date = *date;
                        let mut events: Vec<_> = all_events
                            .iter()
                            .filter(|event| {
                                (self.calendar_visible(event))
                                    && event.start.with_timezone(&self.timezone).date_naive()
                                        <= date
                                    && (event.end - Duration::nanoseconds(1))
                                        .with_timezone(&self.timezone)
                                        .date_naive()
                                        >= date
                            })
                            .collect();
                        events.sort_by_key(|event| (!event.all_day, event.start));
                        div()
                            .id(("month-cell", row * 7 + column))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .px(px(6.0))
                            .pt(px(6.0))
                            .when(column < 6, |element| element.border_r_1())
                            .border_b_1()
                            .border_color(rgb(p().border))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .h(px(24.0))
                                    .flex_shrink_0()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if date.month() == self.date.month() {
                                        p().foreground
                                    } else {
                                        p().muted
                                    }))
                                    .when(date.month() != self.date.month(), |element| {
                                        element.font_weight(FontWeight::MEDIUM)
                                    })
                                    .child(
                                        div()
                                            .min_w(px(24.0))
                                            .h(px(24.0))
                                            .px(px(4.0))
                                            .rounded(px(12.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(date == today, |element| {
                                                element
                                                    .bg(rgb(p().accent))
                                                    .text_color(rgb(p().accent_foreground))
                                            })
                                            .child(if date.day() == 1 {
                                                date.format("%b %-d").to_string()
                                            } else {
                                                date.day().to_string()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("month-events", row * 7 + column))
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .children(events.into_iter().map(|event| {
                                        let event = event.clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "month-{}-{date}",
                                                event.event_id
                                            )))
                                            .mt(px(3.0))
                                            .pl(px(5.0))
                                            .pr(px(8.0))
                                            .h(px(22.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .rounded(px(6.0))
                                            .text_size(px(12.0))
                                            .cursor_pointer()
                                            .bg(rgb(event_surface(event.color)))
                                            .hover(|style| {
                                                style.bg(rgb(event_hover_surface(event.color)))
                                            })
                                            .text_color(rgb(p().foreground))
                                            .child(calendar_pipe(event.color))
                                            .when(!event.all_day, |element| {
                                                element.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(crate::theme::mix(
                                                            event.color,
                                                            p().foreground,
                                                            0.62,
                                                        )))
                                                        .child(
                                                            event
                                                                .start
                                                                .with_timezone(&self.timezone)
                                                                .format("%H:%M")
                                                                .to_string(),
                                                        ),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(event.title.clone()),
                                            )
                                            .on_click(context.listener(
                                                move |app, _, _, context| {
                                                    context.stop_propagation();
                                                    app.show_details(event.clone(), context);
                                                },
                                            ))
                                    })),
                            )
                    }))
            }))
    }
}

/// Label of a UTC offset in the grid's top-left corner, such as `GMT+7` or `GMT+5:30`.
pub(super) fn gmt_label(offset_seconds: i32) -> String {
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let minutes = offset_seconds.unsigned_abs() / 60;
    let (hours, remainder) = (minutes / 60, minutes % 60);
    if remainder == 0 {
        format!("GMT{sign}{hours}")
    } else {
        format!("GMT{sign}{hours}:{remainder:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::gmt_label;

    #[test]
    fn offsets_are_labelled_without_padding_and_with_minutes_only_when_needed() {
        assert_eq!(gmt_label(0), "GMT+0");
        assert_eq!(gmt_label(7 * 3600), "GMT+7");
        assert_eq!(gmt_label(-(5 * 3600 + 1800)), "GMT-5:30");
        assert_eq!(gmt_label(5 * 3600 + 45 * 60), "GMT+5:45");
    }
}
