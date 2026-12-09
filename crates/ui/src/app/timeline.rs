//! The Calendar grids: the day and week time grid (gutter, hatch over past time, events, now
//! line) and the month grid.

use super::calendar_page::COLUMN_HEADER_HEIGHT;
use super::navigation::in_focus_month;
use super::zones::{ZONE_COLUMN, shifted_hour_label};
use super::*;
use crate::theme::{HEADER_HEIGHT, RADIUS_EVENT, RADIUS_SM, RADIUS_XS, event_fill};
use chrono::{DateTime, NaiveTime};

/// Space between an event block and its column edges and between side-by-side events.
pub(super) const EVENT_INSET: f32 = 4.0;
const EVENT_GAP: f32 = 2.0;
/// Events at or under this height (30 minutes) show title and time on one line.
const ONE_LINE_HEIGHT: f32 = 30.0;
const EVENT_MINIMUM_HEIGHT: f32 = 18.0;

/// Month grid metrics from the board: weekday row 34, cells padded 4 with a 24 px date row and 2 px
/// under it, event rows 20 high, the "+N more" row 18 high.
const MONTH_WEEKDAY_HEIGHT: f32 = COLUMN_HEADER_HEIGHT;
const MONTH_CELL_HEAD: f32 = 30.0;
const MONTH_CHIP_STEP: f32 = 20.0;
const MONTH_MORE_STEP: f32 = 18.0;

/// How many event rows a cell `cell_height` high (its bottom border included) shows: whole rows
/// under the date row with room left for the "+N more" row.
fn month_chip_capacity(cell_height: f32) -> usize {
    (((cell_height - MONTH_CELL_HEAD - MONTH_MORE_STEP) / MONTH_CHIP_STEP)
        .floor()
        .max(0.0)) as usize
}

/// Event rows drawn and rows left for "+N more" in a cell that shows `capacity` rows.
fn month_chips_shown(count: usize, capacity: usize) -> (usize, usize) {
    let shown = count.min(capacity);

    (shown, count - shown)
}

/// Weeks the month grid always shows, so scrolling by one week never changes the row height.
const MONTH_WEEKS: usize = 6;

/// Opacity of the now line outside today's column.
const NOW_LINE_FAINT: f32 = 0.28;

/// How much of a day's column is past, in minutes from midnight: all of it for an earlier day,
/// up to the current minute for today, nothing for later days.
pub(super) fn past_minutes(date: NaiveDate, today: NaiveDate, now_minute: u32) -> Option<u32> {
    match date.cmp(&today) {
        std::cmp::Ordering::Less => Some(1440),
        std::cmp::Ordering::Equal => Some(now_minute),
        std::cmp::Ordering::Greater => None,
    }
}

/// The span, in minutes, that the gutter bar marks: the earliest start to the latest end of the
/// visible days' working hours; `None` when no visible day has any.
pub(super) fn working_span(
    ranges: impl IntoIterator<Item = Option<(u32, u32)>>,
) -> Option<(u32, u32)> {
    ranges
        .into_iter()
        .flatten()
        .fold(None, |span, (from, to)| match span {
            None => Some((from, to)),
            Some((start, end)) => Some((start.min(from), end.max(to))),
        })
}

/// The horizontal extent, in px from the left of the day columns, of today's column that is
/// inside the visible `width`, or `None` when today is out of view. `today_offset` is today's
/// column index from the first displayed date.
fn today_span(
    today_offset: i64,
    day_width: f32,
    horizontal_offset: f32,
    width: f32,
) -> Option<(f32, f32)> {
    let from = (today_offset as f32 * day_width - horizontal_offset).max(0.0);
    let to = ((today_offset + 1) as f32 * day_width - horizontal_offset).min(width);

    (to > from + 0.5).then_some((from, to))
}

/// The 135-degree hatch over past time: a 1 px line every 6 px.
fn hatch() -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top_0()
        .bg(pattern_slash(p().past_hatch, 1.0, 5.0))
}

impl Shell {
    pub(super) fn week_grid(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = p();
        let day_width = self.day_width(window);
        let days = self.visible_days();
        let hour_height = self.hour_height();
        let minute_height = hour_height / 60.0;
        let width = day_width * days as f32;
        let gutter = self.gutter_width();
        let first_date = self.date;
        let now = Utc::now().with_timezone(&self.timezone);
        let today = now.date_naive();
        let now_minute = now.hour() * 60 + now.minute();
        let visible: Vec<_> = self
            .events()
            .iter()
            .filter(|event| self.calendar_visible(event))
            .cloned()
            .collect();
        let placements = range_layout(&visible, first_date, days as usize + 1, self.timezone);
        let working = working_span(
            (0..=days).map(|column| self.working_range(first_date + Duration::days(column))),
        );
        let extra_zones = self.extra_zone_shifts(today);
        let mut grid = div()
            .relative()
            .w(px(width + gutter))
            .h(px(24.0 * hour_height));
        for hour in 0..24 {
            let top = hour as f32 * hour_height;
            let worked = working.is_some_and(|(from, to)| from <= hour * 60 && hour * 60 <= to);
            // The hour line starts at the day columns; its label is centred on it in the gutter.
            grid = grid
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .left(px(gutter))
                        .right_0()
                        .h(px(1.0))
                        .bg(rgb(palette.grid_line)),
                )
                .when(hour > 0, |grid| {
                    grid.child(
                        div()
                            .absolute()
                            .top(px(top - 7.0))
                            .left_0()
                            .w(px(GUTTER - 10.0))
                            .h(px(14.0))
                            .text_right()
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(rgb(if worked {
                                palette.foreground
                            } else {
                                palette.muted
                            }))
                            .when(worked, |label| label.font_weight(FontWeight::MEDIUM))
                            .child(self.preferences.clock.hour(hour)),
                    )
                })
                .children(extra_zones.iter().enumerate().filter(|_| hour > 0).map(
                    |(index, (_, _, shift))| {
                        div()
                            .absolute()
                            .top(px(top - 7.0))
                            .left(px(GUTTER + ZONE_COLUMN * index as f32))
                            .w(px(ZONE_COLUMN - 8.0))
                            .h(px(14.0))
                            .text_right()
                            .text_size(px(10.5))
                            .line_height(px(14.0))
                            .text_color(rgb(palette.muted))
                            .child(shifted_hour_label(self.preferences.clock, hour, *shift))
                    },
                ));
        }
        // Working hours: a 2 px bar at the gutter's right edge, never shading in the columns.
        if let Some((from, to)) = working {
            grid = grid.child(
                div()
                    .absolute()
                    .left(px(gutter - 2.0))
                    .top(px(from as f32 * minute_height))
                    .w(px(2.0))
                    .h(px((to - from) as f32 * minute_height))
                    .rounded(px(1.0))
                    .bg(rgb(palette.foreground).opacity(0.5)),
            );
        }
        let horizontal_offset = self.horizontal_fraction * day_width;
        let mut days_grid = div()
            .absolute()
            .left(px(gutter))
            .top_0()
            .w(px(width))
            .h_full()
            .overflow_hidden();
        for day in 0..=days {
            let date = first_date + Duration::days(day);
            days_grid = days_grid.child(
                div()
                    .id(("day-grid", day as usize))
                    .absolute()
                    .left(px(day as f32 * day_width - horizontal_offset))
                    .top_0()
                    .w(px(day_width))
                    .h_full()
                    .border_l_1()
                    .border_color(rgb(palette.grid_line))
                    .when_some(past_minutes(date, today, now_minute), |column, minutes| {
                        column.child(hatch().h(px(minutes as f32 * minute_height)))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(|app, event: &MouseDownEvent, window, context| {
                            app.begin_create(event.position, window, context)
                        }),
                    ),
            );
        }
        // The half-hour under the pointer: a soft highlight with a plus and its time.
        if let Some((day, minute)) = self.hover_slot {
            let time = NaiveTime::from_hms_opt(minute / 60, minute % 60, 0).unwrap();
            days_grid = days_grid.child(
                div()
                    .id("hover-slot")
                    .debug_selector(|| "hover-slot".into())
                    .absolute()
                    .left(px(day as f32 * day_width - horizontal_offset + 1.0))
                    .top(px(minute as f32 * minute_height))
                    .w(px(day_width - 1.0))
                    .h(px(30.0 * minute_height))
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(RADIUS_SM))
                    .bg(rgb(palette.hover))
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .child(crate::widgets::icon("icons/plus.svg", 12.0, palette.muted))
                    .child(self.preferences.clock.compact(&time)),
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
            // The column's inner width is `day_width - 1` (its left border); side-by-side events
            // split what the insets leave.
            let columns = placement.column_count as f32;
            let slot = (day_width - 1.0 - 2.0 * EVENT_INSET) / columns;
            let height = ((placement.end_minute - placement.start_minute) * minute_height - 2.0)
                .max(EVENT_MINIMUM_HEIGHT);
            let one_line = height <= ONE_LINE_HEIGHT;
            let drag_event = event.clone();
            let resize_event = event.clone();
            let menu_event = event.clone();
            let toggle_id = event.event_id.clone();
            let writable = self.can_write(&event);
            let multi = self.multi_selected.contains(&event.event_id);
            let dragged = self.gesture.as_ref().is_some_and(|gesture| {
                gesture.is_move()
                    && gesture
                        .preview
                        .as_ref()
                        .is_some_and(|p| p.event_id == event.event_id)
            });
            let saving = self.is_saving(&event.event_id);
            let selected = self
                .selected
                .as_ref()
                .is_some_and(|open| open.event_id == event.event_id);
            // The block of a new event that is not saved yet: a soft tint, no bar, no outline.
            let draft = selected && self.sheet.as_ref().is_some_and(|sheet| sheet.create);
            let time = if saving {
                "Saving…".to_owned()
            } else {
                self.preferences.clock.range(
                    &event.start.with_timezone(&self.timezone),
                    &event.end.with_timezone(&self.timezone),
                )
            };
            days_grid = days_grid.child(
                div()
                    .id(SharedString::from(format!(
                        "{}-{}",
                        event.event_id,
                        first_date + Duration::days(placement.day as i64)
                    )))
                    .absolute()
                    .left(px(placement.day as f32 * day_width - horizontal_offset
                        + 1.0
                        + EVENT_INSET
                        + placement.column as f32 * slot))
                    .top(px(placement.start_minute * minute_height + 1.0))
                    .w(px(slot - if columns > 1.0 { EVENT_GAP } else { 0.0 }))
                    .h(px(height))
                    .rounded(px(RADIUS_EVENT))
                    .overflow_hidden()
                    .when(dragged, |block| {
                        block.shadow(crate::widgets::raised_shadow())
                    })
                    .bg(rgb(if draft {
                        crate::theme::event_fill_draft(self.event_color(&event))
                    } else if selected || multi {
                        crate::theme::event_fill_selected(self.event_color(&event))
                    } else {
                        event_fill(self.event_color(&event))
                    }))
                    .cursor_pointer()
                    .when(saving, |element| element.opacity(0.6))
                    .on_mouse_down(
                        MouseButton::Right,
                        context.listener(move |app, mouse: &MouseDownEvent, _, context| {
                            context.stop_propagation();
                            app.open_event_menu(menu_event.clone(), mouse.position, context)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(move |app, event: &MouseDownEvent, _, context| {
                            context.stop_propagation();
                            if event.modifiers.control {
                                return app.toggle_multi_selection(&toggle_id, context);
                            }
                            app.begin_gesture(
                                GestureKind::Move,
                                drag_event.clone(),
                                event.position,
                                context,
                            )
                        }),
                    )
                    .when(selected, |block| {
                        // The event form sits beside this block: its bounds are read next frame.
                        let anchor = self.event_anchor.clone();
                        block.child(
                            canvas(
                                move |bounds, window, _| {
                                    let moved = anchor.get().is_none_or(|old| {
                                        (old.origin - bounds.origin).magnitude() > 0.5
                                            || (old.size.width - bounds.size.width).abs() > px(0.5)
                                    });
                                    if moved {
                                        anchor.set(Some(bounds));
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("resize-{}", event.event_id)))
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .w_full()
                            .h(px(if writable { 6.0 } else { 0.0 }))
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
                    // The 3 px bar down the left edge carries the event colour.
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(3.0))
                            .when(!draft, |bar| {
                                bar.bg(rgb(crate::theme::tone(self.event_color(&event))))
                            }),
                    )
                    // Text is pinned to the top of the block and clipped at the bottom; a
                    // 30-minute event keeps title and time on one line.
                    .child(
                        div()
                            .pl(px(9.0))
                            .pr(px(7.0))
                            .py(px(2.0))
                            .flex()
                            .when(one_line, |content| content.items_baseline().gap(px(6.0)))
                            .when(!one_line, |content| content.flex_col())
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .line_height(px(15.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(palette.foreground))
                                    .child(event.title.clone()),
                            )
                            .child(
                                div()
                                    .when(one_line, |time| time.flex_shrink_0())
                                    .when(!one_line, |time| time.truncate())
                                    .text_size(px(11.0))
                                    .line_height(px(14.0))
                                    .text_color(rgb(palette.muted))
                                    .child(time),
                            ),
                    ),
            );
        }
        // A drag shows where the event lands: a dashed outline at the old place of a moved event
        // and a tooltip with the new time or the new length beside the dragged block.
        if let Some((preview, text, moving)) = self.drag_feedback() {
            let local = |time: DateTime<Utc>| time.with_timezone(&self.timezone);
            let column = (local(preview.start).date_naive() - first_date).num_days();
            let minute_of =
                |time: DateTime<Utc>| (local(time).hour() * 60 + local(time).minute()) as f32;
            let top = minute_of(preview.start) * minute_height;
            if moving && let Some(gesture) = &self.gesture {
                let origin = &gesture.event;
                let origin_column = (local(origin.start).date_naive() - first_date).num_days();
                days_grid = days_grid.child(
                    div()
                        .id("drag-ghost")
                        .debug_selector(|| "drag-ghost".into())
                        .absolute()
                        .left(px(origin_column as f32 * day_width - horizontal_offset
                            + 1.0
                            + EVENT_INSET))
                        .top(px(minute_of(origin.start) * minute_height + 1.0))
                        .w(px(day_width - 1.0 - 2.0 * EVENT_INSET))
                        .h(px(((origin.end - origin.start).num_minutes() as f32
                            * minute_height
                            - 2.0)
                            .max(EVENT_MINIMUM_HEIGHT)))
                        .rounded(px(RADIUS_SM))
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(crate::theme::tone(self.event_color(origin)))),
                );
            }
            let (tooltip_left, tooltip_top) = super::selection::clamp_tooltip(
                column as f32 * day_width - horizontal_offset + 8.0,
                top - 28.0,
                text.chars().count(),
                day_width * days as f32,
                24.0 * hour_height,
            );
            days_grid = days_grid.child(
                div()
                    .id("drag-tooltip")
                    .debug_selector(|| "drag-tooltip".into())
                    .absolute()
                    .left(px(tooltip_left))
                    .top(px(tooltip_top))
                    .h(px(22.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .rounded(px(RADIUS_SM))
                    .bg(rgb(palette.foreground))
                    .text_color(rgb(palette.background))
                    .text_size(px(11.5))
                    .child(text),
            );
        }
        let now_top = now_minute as f32 * minute_height;
        let today_offset = (today - first_date).num_days();
        let primary = palette.today;
        // The same line crosses the whole week, faint; across today's column it is solid. The
        // time label in the gutter and the dot appear only while today is in view.
        let mut now_marks = vec![
            div()
                .absolute()
                .left(px(gutter))
                .top(px(now_top - 0.5))
                .w(px(width))
                .h(px(1.0))
                .bg(rgb(primary).opacity(NOW_LINE_FAINT))
                .into_any_element(),
        ];
        if let Some((from, to)) = today_span(today_offset, day_width, horizontal_offset, width) {
            now_marks.push(
                div()
                    .absolute()
                    .left(px(gutter + from))
                    .top(px(now_top - 1.0))
                    .w(px(to - from))
                    .h(px(2.0))
                    .bg(rgb(primary))
                    .into_any_element(),
            );
            // The dot marks the left end of today's column, only while that end is in view.
            if today_offset as f32 * day_width - horizontal_offset >= 0.0 {
                now_marks.push(
                    div()
                        .absolute()
                        .left(px(gutter + from - 4.0))
                        .top(px(now_top - 4.0))
                        .size(px(8.0))
                        .rounded_full()
                        .bg(rgb(primary))
                        .into_any_element(),
                );
            }
            now_marks.push(
                div()
                    .absolute()
                    .left(px(6.0))
                    .top(px(now_top - 9.0))
                    .h(px(18.0))
                    .px(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_SM))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(primary))
                    .text_color(rgb(palette.on_today))
                    .child(self.preferences.clock.time(&now))
                    .into_any_element(),
            );
        }
        div()
            .id("week-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_hover(context.listener(|app, hovered: &bool, _, context| {
                // The pointer left the grid: the highlight goes with it.
                if !*hovered && app.hover_slot.take().is_some() {
                    context.notify();
                }
            }))
            .child(
                grid.child(days_grid)
                    .children(now_marks)
                    .on_scroll(context.listener(Self::scroll_timeline)),
            )
    }

    pub(super) fn month_grid(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = p();
        let cells = self.month_view_cells();
        let rows = MONTH_WEEKS;
        let focus = self.focus_date();
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        // The equal rows share what the header, the banner and the weekday row leave over.
        let banner = self.banner_rows_height(self.content_width(window));
        let cell_height = (f32::from(window.viewport_size().height)
            - HEADER_HEIGHT
            - MONTH_WEEKDAY_HEIGHT
            - banner)
            / rows as f32;
        let chip_capacity = month_chip_capacity(cell_height);
        let all_events = self.events();
        div()
            .id("month-grid")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_scroll(context.listener(Self::scroll_month))
            .child(
                div()
                    .h(px(MONTH_WEEKDAY_HEIGHT))
                    .flex()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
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
                                .h_full()
                                .flex()
                                .items_center()
                                .pl(px(10.0))
                                .border_l_1()
                                .border_color(rgb(palette.grid_line))
                                .child(day)
                        }),
                    ),
            )
            .children(cells.chunks(7).take(rows).enumerate().map(|(row, dates)| {
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .border_b_1()
                    .border_color(rgb(palette.grid_line))
                    .children(dates.iter().enumerate().map(|(column, date)| {
                        let date = *date;
                        let past = date < today;
                        let in_month = in_focus_month(date, focus);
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
                        let (shown, hidden) = month_chips_shown(events.len(), chip_capacity);
                        div()
                            .id(("month-cell", row * 7 + column))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .p(px(4.0))
                            .border_l_1()
                            .border_color(rgb(palette.grid_line))
                            .when(past, |cell| {
                                cell.bg(pattern_slash(palette.past_hatch, 1.0, 5.0))
                            })
                            // Dates of the neighbouring months are muted, with no rule between
                            // the months: the grid lines stay the plain ones.
                            .when(!in_month && !past, |cell| {
                                cell.bg(rgb(palette.sidebar).opacity(0.6))
                            })
                            .when(!in_month, |cell| {
                                cell.debug_selector(move || format!("month-muted-{date}"))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(px(24.0))
                                    .mb(px(2.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id(("month-day-number", row * 7 + column))
                                            .cursor_pointer()
                                            .h(px(22.0))
                                            .px(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(RADIUS_SM))
                                            .text_size(px(12.5))
                                            .text_color(rgb(if in_month && !past {
                                                palette.foreground
                                            } else {
                                                palette.muted
                                            }))
                                            .when(!in_month, |number| number.opacity(0.6))
                                            .when(in_month && !past, |number| {
                                                number.font_weight(FontWeight::MEDIUM)
                                            })
                                            .when(date == today, |number| {
                                                number
                                                    .min_w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded(px(crate::theme::RADIUS_CHIP))
                                                    .px(px(4.0))
                                                    .bg(rgb(palette.today))
                                                    .text_color(rgb(palette.on_today))
                                            })
                                            .child(date.day().to_string())
                                            .on_click(context.listener(
                                                move |app, _, _, context| {
                                                    // The date number opens that date's week.
                                                    app.view = GridView::Week;
                                                    app.select_date(date);
                                                    context.notify();
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("month-events", row * 7 + column))
                                    .when(!in_month, |events| events.opacity(0.6))
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .children(events.iter().take(shown).map(|event| {
                                        let event = (*event).clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "month-{}-{date}",
                                                event.event_id
                                            )))
                                            .h(px(MONTH_CHIP_STEP - 2.0))
                                            .my(px(1.0))
                                            .relative()
                                            .pl(px(9.0))
                                            .pr(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .rounded(px(RADIUS_XS + 1.0))
                                            .bg(rgb(event_fill(self.event_color(&event))))
                                            .text_size(px(11.5))
                                            .cursor_pointer()
                                            .text_color(rgb(palette.foreground))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .left_0()
                                                    .top_0()
                                                    .bottom_0()
                                                    .w(px(3.0))
                                                    .bg(rgb(crate::theme::tone(
                                                        self.event_color(&event),
                                                    ))),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(event.title.clone()),
                                            )
                                            .when(!event.all_day, |element| {
                                                element.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(11.0))
                                                        .text_color(rgb(
                                                            palette.foreground_secondary
                                                        ))
                                                        .child(
                                                            self.preferences.clock.compact(
                                                                &event
                                                                    .start
                                                                    .with_timezone(&self.timezone),
                                                            ),
                                                        ),
                                                )
                                            })
                                            .on_click(context.listener(
                                                move |app, _, _, context| {
                                                    context.stop_propagation();
                                                    app.show_details(event.clone(), context);
                                                },
                                            ))
                                    }))
                                    .when(hidden > 0, |element| {
                                        element.child(
                                            div()
                                                .id(("month-more", row * 7 + column))
                                                .h(px(MONTH_MORE_STEP))
                                                .px(px(6.0))
                                                .flex()
                                                .items_center()
                                                .text_size(px(11.0))
                                                .text_color(rgb(palette.muted))
                                                .cursor_pointer()
                                                .hover(|style| {
                                                    style.text_color(rgb(palette.foreground))
                                                })
                                                .child(format!("+{hidden} more"))
                                                .on_click(context.listener(
                                                    move |app, _, _, context| {
                                                        // The week view lists every event of the day.
                                                        app.view = GridView::Week;
                                                        app.select_date(date);
                                                        context.notify();
                                                    },
                                                )),
                                        )
                                    }),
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
    use super::{
        gmt_label, month_chip_capacity, month_chips_shown, past_minutes, today_span, working_span,
    };
    use chrono::NaiveDate;
    use core::prelude::v1::test;

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    #[test]
    fn offsets_are_labelled_without_padding_and_with_minutes_only_when_needed() {
        assert_eq!(gmt_label(0), "GMT+0");
        assert_eq!(gmt_label(7 * 3600), "GMT+7");
        assert_eq!(gmt_label(-(5 * 3600 + 1800)), "GMT-5:30");
        assert_eq!(gmt_label(5 * 3600 + 45 * 60), "GMT+5:45");
    }

    #[test]
    fn a_month_cell_keeps_room_for_the_more_row() {
        // The board's 113 px cell: 30 for the date row, 18 for "+N more": two rows of 20.
        assert_eq!(month_chip_capacity(113.0), 3);
        assert_eq!(month_chip_capacity(20.0), 0);
        assert_eq!(month_chips_shown(2, 2), (2, 0));
        assert_eq!(month_chips_shown(3, 2), (2, 1));
        assert_eq!(month_chips_shown(5, 3), (3, 2));
        assert_eq!(month_chips_shown(1, 0), (0, 1));
    }

    #[test]
    fn only_past_time_is_hatched() {
        let today = date(9);
        assert_eq!(past_minutes(date(8), today, 600), Some(1440));
        assert_eq!(past_minutes(today, today, 853), Some(853));
        assert_eq!(past_minutes(date(10), today, 853), None);
    }

    #[test]
    fn the_gutter_bar_spans_the_visible_days_working_hours() {
        assert_eq!(
            working_span([Some((540, 1020)), None, Some((480, 960))]),
            Some((480, 1020))
        );
        assert_eq!(working_span([None, None]), None);
        assert_eq!(working_span([]), None);
    }

    #[test]
    fn the_bright_part_of_the_now_line_is_only_todays_column() {
        // Wednesday in a Monday-first week of 100 px columns.
        assert_eq!(today_span(2, 100.0, 0.0, 700.0), Some((200.0, 300.0)));
        // Scrolled half a day: the column moves left by 50.
        assert_eq!(today_span(2, 100.0, 50.0, 700.0), Some((150.0, 250.0)));
        // Clipped at the left and at the right edge.
        assert_eq!(today_span(0, 100.0, 40.0, 700.0), Some((0.0, 60.0)));
        assert_eq!(today_span(6, 100.0, 0.0, 650.0), Some((600.0, 650.0)));
        // Out of view: only the faint line remains.
        assert_eq!(today_span(9, 100.0, 0.0, 700.0), None);
        assert_eq!(today_span(-2, 100.0, 0.0, 700.0), None);
    }
}
