use super::*;

/// Days the week view can show, and the day view; the day-count popover clamps to these.
pub(super) const WEEK_DAY_LIMITS: (i64, i64) = (2, 14);
/// A day column never gets narrower than this; more days than fit scroll sideways.
pub(super) const MIN_DAY_COLUMN: f32 = 84.0;
pub(super) const DAY_VIEW_DAY_LIMITS: (i64, i64) = (1, 5);
/// Wheel travel that moves the month grid by one week.
const MONTH_WEEK_SCROLL_PIXELS: f32 = 48.0;

/// The inclusive limits of the day count of `view`; the month view has none.
pub(super) fn day_count_limits(view: GridView) -> Option<(i64, i64)> {
    match view {
        GridView::Day => Some(DAY_VIEW_DAY_LIMITS),
        GridView::Week => Some(WEEK_DAY_LIMITS),
        GridView::Month => None,
    }
}

/// `requested` days moved inside the limits of `view`, and whether it had to move.
pub(super) fn clamp_day_count(view: GridView, requested: i64) -> (i64, bool) {
    match day_count_limits(view) {
        Some((least, most)) => {
            let clamped = requested.clamp(least, most);

            (clamped, clamped != requested)
        }
        None => (requested, false),
    }
}

/// Whole weeks a wheel movement of `delta` pixels (positive moves the content down, towards
/// earlier weeks) adds to the pixels left over from the earlier ones, and the new remainder.
pub(super) fn weeks_for_scroll(remainder: f32, delta: f32) -> (i64, f32) {
    if !delta.is_finite() {
        return (0, remainder);
    }
    let total = remainder - delta;
    let weeks = (total / MONTH_WEEK_SCROLL_PIXELS).trunc();

    (weeks as i64, total - weeks * MONTH_WEEK_SCROLL_PIXELS)
}

/// First day of the first row of a month-aligned grid showing the month of `date`.
pub(super) fn month_view_start(date: NaiveDate, sunday_first: bool) -> NaiveDate {
    week_start(date.with_day(1).unwrap(), sunday_first)
}

/// The date whose month the grid is "in focus" for: the middle of its third row, which lies in
/// the month for a month-aligned grid and decides it for a grid scrolled by weeks.
pub(super) fn month_focus_date(grid_start: NaiveDate) -> NaiveDate {
    grid_start + Duration::days(17)
}

/// Whether `date` belongs to the focused month; other months' dates are drawn muted.
pub(super) fn in_focus_month(date: NaiveDate, focus: NaiveDate) -> bool {
    date.year() == focus.year() && date.month() == focus.month()
}

impl Shell {
    pub(super) fn go_today(&mut self) {
        self.close_calendar_layers();
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        self.select_date(today);
        // With fewer than seven days the week is split into chunks of that size: show the one
        // that holds today, not always the first.
        if self.view == GridView::Week && self.week_days < 7 {
            let offset = (today - self.date).num_days() / self.week_days * self.week_days;
            self.date += Duration::days(offset);
        }
    }

    /// Day columns of the time grid: the day view's count (1 to 5), the week view's (2 to 14);
    /// the month view always has seven columns.
    pub(super) fn visible_days(&self) -> i64 {
        match self.view {
            GridView::Day => self.day_view_days,
            GridView::Week => self.week_days,
            GridView::Month => 7,
        }
    }

    /// Sets how many days the current view shows, inside its limits. The popover shows the limit
    /// when the request had to move.
    pub(super) fn set_day_count(&mut self, requested: i64, context: &mut Context<Self>) {
        let (count, limited) = clamp_day_count(self.view, requested);
        match self.view {
            GridView::Day => self.day_view_days = count,
            GridView::Week => self.week_days = count,
            GridView::Month => return,
        }
        self.day_count_limited = limited;
        self.horizontal_fraction = 0.0;
        tracing::info!(action = "day_count_changed", count, view = ?self.view);
        context.notify();
    }

    /// The date whose month the month view shows, or the grid's date in the other views.
    pub(super) fn focus_date(&self) -> NaiveDate {
        if self.view == GridView::Month {
            month_focus_date(self.month_grid_start())
        } else {
            self.date
        }
    }

    /// First day of the month grid's first row.
    pub(super) fn month_grid_start(&self) -> NaiveDate {
        week_start(self.date, self.preferences.sunday_first)
    }

    /// Scrolls the month grid by whole weeks; the grid crosses into the next or previous month.
    pub(super) fn scroll_weeks(&mut self, delta: f32, context: &mut Context<Self>) {
        let (weeks, remainder) = weeks_for_scroll(self.month_scroll, delta);
        self.month_scroll = remainder;
        if weeks != 0 {
            self.month_anchor = None;
            self.multi_selected.clear();
            self.date = self.month_grid_start() + Duration::days(weeks * 7);
            tracing::info!(action = "month_scrolled", weeks);
            context.notify();
        }
    }

    /// Height of one hour in the current time grid.
    pub(super) fn hour_height(&self) -> f32 {
        if self.view == GridView::Day {
            DAY_HOUR
        } else {
            HOUR
        }
    }

    /// Width of one day column: the grid split evenly, but never under `MIN_DAY_COLUMN`.
    pub(super) fn day_width(&self, window: &Window) -> f32 {
        self.day_width_for(f32::from(window.viewport_size().width))
    }

    pub(super) fn day_width_for(&self, viewport_width: f32) -> f32 {
        ((viewport_width - self.sidebar_width() - self.gutter_width()) / self.visible_days() as f32)
            .max(MIN_DAY_COLUMN)
    }

    /// How many of the displayed day columns have their centre inside the grid. With many extra
    /// zones at the minimum window width the right columns are clipped; they do not count as
    /// shown.
    pub(super) fn columns_in_view(&self) -> i64 {
        let day_width = self.day_width_for(self.viewport_width);
        let strip = self.viewport_width - self.sidebar_width() - self.gutter_width();
        let shift = self.horizontal_fraction.round() - self.horizontal_fraction;

        (0..self.visible_days())
            .filter(|column| (*column as f32 + shift + 0.5) * day_width <= strip)
            .count() as i64
    }

    /// Shows `date`: in the week view the calendar week that contains it, first day by the
    /// week-start setting (so Wednesday shows Monday to Sunday, never Wednesday to Tuesday); in
    /// the day and month views `date` itself. Free horizontal scrolling is the only way to start
    /// a week on another day.
    pub(super) fn select_date(&mut self, date: NaiveDate) {
        self.date = match self.view {
            GridView::Week => week_start(date, self.preferences.sunday_first),
            GridView::Month => month_view_start(date, self.preferences.sunday_first),
            GridView::Day => date,
        };
        self.month_anchor = (self.view == GridView::Month).then_some(date);
        self.horizontal_fraction = 0.0;
        self.month_scroll = 0.0;
        self.multi_selected.clear();
        self.hover_slot = None;
    }

    /// The mini-month arrows: the previous or next month. In the week view that is the first
    /// week whose first day lies in that month, so the month label always follows.
    pub(super) fn shift_mini_month(&mut self, forward: bool) {
        let first = self.focus_date().with_day(1).unwrap();
        let target = if forward {
            (first + Duration::days(32)).with_day(1).unwrap()
        } else {
            (first - Duration::days(1)).with_day(1).unwrap()
        };
        self.date = match self.view {
            GridView::Week => week_start(target + Duration::days(6), self.preferences.sunday_first),
            GridView::Day => target,
            GridView::Month => month_view_start(target, self.preferences.sunday_first),
        };
        self.horizontal_fraction = 0.0;
        self.month_scroll = 0.0;
        self.month_anchor = None;
        self.multi_selected.clear();
        self.hover_slot = None;
    }

    /// The mini month's six rows: the month of the focus date, aligned to the week start.
    pub(super) fn display_month_cells(&self) -> Vec<NaiveDate> {
        let start = month_view_start(self.focus_date(), self.preferences.sunday_first);
        (0..42)
            .map(|offset| start + Duration::days(offset))
            .collect()
    }

    /// The month view's six rows, from the week the grid is scrolled to.
    pub(super) fn month_view_cells(&self) -> Vec<NaiveDate> {
        let start = self.month_grid_start();
        (0..42)
            .map(|offset| start + Duration::days(offset))
            .collect()
    }

    /// Width of the content column: the window less the sidebar.
    pub(super) fn content_width(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width) - self.sidebar_width()
    }

    /// Width left of the content column: the Calendar sidebar and the column's border.
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.sidebar_hidden {
            return 0.0;
        }
        modules::entry(Module::Calendar).sidebar_width
            + 1.0
            + if self.upcoming_panel.is_some() {
                crate::theme::UPCOMING_PANEL_WIDTH + 1.0
            } else {
                0.0
            }
    }

    /// Folds the sidebar away or brings it back; the layers that point at it close.
    pub(super) fn set_sidebar_hidden(&mut self, hidden: bool, context: &mut Context<Self>) {
        self.sidebar_hidden = hidden;
        self.close_calendar_layers();
        context.notify();
    }

    pub(super) fn set_view(&mut self, view: GridView, context: &mut Context<Self>) {
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let shown = self.date + Duration::days(self.horizontal_fraction.round() as i64);
        // Out of the month view: the date picked there, else today when the focused month has
        // it, else that month's first day.
        let focus = self.focus_date();
        let picked = self
            .month_anchor
            .filter(|date| in_focus_month(*date, focus));
        let today_in_month = self.date_visible(today).then_some(today);
        let first_of_month = focus.with_day(1).unwrap();
        let month_day = today_in_month.unwrap_or(picked.unwrap_or(first_of_month));
        let month_week = picked.or(today_in_month).unwrap_or(first_of_month);
        self.date = match (self.view, view) {
            (from, to) if from == to => self.date,
            // Into the day view: today when it is on screen, else the first date shown.
            (GridView::Week, GridView::Day) if self.date_visible(today) => today,
            (GridView::Week, GridView::Day) => shown,
            (GridView::Month, GridView::Day) => month_day,
            (GridView::Month, GridView::Week) => {
                week_start(month_week, self.preferences.sunday_first)
            }
            (_, GridView::Week) => week_start(self.date, self.preferences.sunday_first),
            (_, GridView::Month) => month_view_start(
                self.date + Duration::days(self.visible_days() / 2),
                self.preferences.sunday_first,
            ),
            _ => self.date,
        };
        self.month_scroll = 0.0;
        self.month_anchor = None;
        self.multi_selected.clear();
        self.hover_slot = None;
        self.close_calendar_layers();
        // The same time stays at the top when the hour height changes.
        let scale = if view == GridView::Day {
            DAY_HOUR
        } else {
            HOUR
        } / self.hour_height();
        let offset = self.scroll.offset();
        self.scroll.set_offset(point(offset.x, offset.y * scale));
        self.view = view;
        self.horizontal_fraction = 0.0;
        tracing::info!(action = "view_changed", mode = ?view);
        context.notify();
    }

    pub(super) fn scroll_dates(&mut self, delta: f32, day_width: f32, context: &mut Context<Self>) {
        if !delta.is_finite() {
            return;
        }
        let position = self.horizontal_fraction - delta / day_width;
        let days = position.floor() as i64;
        self.date += Duration::days(days);
        self.horizontal_fraction = position - days as f32;
        self.hover_slot = None;
        if days != 0 {
            self.multi_selected.clear();
            tracing::info!(action = "timeline_scrolled", offset_days = days);
        }
        context.notify();
    }

    pub(super) fn scroll_timeline(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.hover_slot = None;
        let delta = event.delta.pixel_delta(px(32.0));
        let horizontal = if event.modifiers.shift && delta.x == px(0.0) {
            delta.y
        } else {
            delta.x
        };
        if event.modifiers.shift || horizontal.abs() > delta.y.abs() {
            context.stop_propagation();
            let day_width = self.day_width(window);
            self.scroll_dates(f32::from(horizontal), day_width, context);
        }
    }

    /// The wheel over the month grid: one week per step, crossing into the next or the previous
    /// month. Shift or a mostly horizontal movement is left alone.
    pub(super) fn scroll_month(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        context: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(px(32.0));
        if delta.y.abs() >= delta.x.abs() && !event.modifiers.shift {
            context.stop_propagation();
            // A wheel notch (lines) is one week; a touchpad (pixels) accumulates.
            let pixels = match event.delta {
                ScrollDelta::Lines(lines) => lines.y * MONTH_WEEK_SCROLL_PIXELS,
                ScrollDelta::Pixels(_) => f32::from(delta.y),
            };
            self.hover_slot = None;
            self.scroll_weeks(pixels, context);
        }
    }

    /// The first date whose column is mostly in view: the grid's date, moved on by free
    /// horizontal scrolling and rounded to the nearest column.
    pub(super) fn first_displayed_date(&self) -> NaiveDate {
        if self.view == GridView::Month {
            return self.focus_date();
        }

        displayed_first_date(self.date, self.horizontal_fraction)
    }

    pub(super) fn date_visible(&self, date: NaiveDate) -> bool {
        if self.view == GridView::Month {
            return in_focus_month(date, self.focus_date());
        }
        // Follow the day-column centers, not a clipped sliver at either edge.
        (0..self.visible_days().min(self.columns_in_view()))
            .contains(&(date - self.first_displayed_date()).num_days())
    }

    /// Previous or next: a day, a week or a month, by the view.
    pub(super) fn navigate(&mut self, forward: bool, context: &mut Context<Self>) {
        let step = if forward { 1 } else { -1 };
        self.close_calendar_layers();
        self.date = if self.view == GridView::Month {
            let first = self.focus_date().with_day(1).unwrap();
            let target = if forward {
                (first + Duration::days(32)).with_day(1).unwrap()
            } else {
                (first - Duration::days(1)).with_day(1).unwrap()
            };
            month_view_start(target, self.preferences.sunday_first)
        } else {
            self.date + Duration::days(step * self.visible_days())
        };
        self.horizontal_fraction = 0.0;
        self.month_scroll = 0.0;
        self.month_anchor = None;
        self.multi_selected.clear();
        self.hover_slot = None;
        tracing::info!(action = "calendar_navigated", forward, view = ?self.view);
        context.notify();
    }
}

impl Shell {
    /// Demo only: applies the Calendar review flags of `brief-ui --demo`.
    pub(super) fn launch_calendar_states(
        &mut self,
        launch: &Launch,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if launch.calendar_month {
            self.set_view(GridView::Month, context);
        }
        if launch.calendar_day {
            self.set_view(GridView::Day, context);
        }
        if let Some(days) = launch.calendar_days {
            self.set_day_count(days, context);
        }
        if let Some(calendar) = &launch.calendar_panel {
            let key = self
                .snapshot
                .accounts
                .iter()
                .flat_map(|account| account.calendars.iter())
                .find(|candidate| candidate.key.ends_with(&format!("/{calendar}")))
                .map(|candidate| candidate.key.clone());
            if let Some(key) = key {
                self.toggle_upcoming(&key, context);
            }
        }
        if launch.calendar_event || launch.calendar_edit || launch.calendar_menu {
            // The first event on the selected week's third day, else the first event.
            let third_day = self.date + Duration::days(2);
            let event = self
                .snapshot
                .events
                .iter()
                .filter(|event| event.start.with_timezone(&self.timezone).date_naive() == third_day)
                .min_by_key(|event| event.start)
                .or_else(|| self.snapshot.events.first())
                .cloned();
            if let Some(event) = event {
                if launch.calendar_edit {
                    self.open_editor(event, false, window, context);
                } else if launch.calendar_menu {
                    self.open_event_menu(event, point(px(520.0), px(220.0)), context);
                } else if launch.calendar_event {
                    self.show_details(event, context);
                }
            }
        }
    }
}

/// `date` moved on by `fraction` of a column, rounded to the nearest column.
fn displayed_first_date(date: NaiveDate, fraction: f32) -> NaiveDate {
    date + Duration::days(fraction.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::{
        GridView, clamp_day_count, displayed_first_date, in_focus_month, month_focus_date,
        month_view_start, weeks_for_scroll,
    };
    use chrono::NaiveDate;
    use core::prelude::v1::test;

    #[test]
    fn the_displayed_first_date_rounds_to_the_nearest_column() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();

        assert_eq!(displayed_first_date(monday, 0.0), monday);
        assert_eq!(displayed_first_date(monday, 0.4), monday);
        assert_eq!(
            displayed_first_date(monday, 0.6),
            monday.succ_opt().unwrap()
        );
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn the_week_view_shows_two_to_fourteen_days_and_the_day_view_one_to_five() {
        assert_eq!(clamp_day_count(GridView::Week, 4), (4, false));
        assert_eq!(clamp_day_count(GridView::Week, 1), (2, true));
        assert_eq!(clamp_day_count(GridView::Week, 8), (8, false));
        assert_eq!(clamp_day_count(GridView::Week, 15), (14, true));
        assert_eq!(clamp_day_count(GridView::Day, 0), (1, true));
        assert_eq!(clamp_day_count(GridView::Day, 5), (5, false));
        assert_eq!(clamp_day_count(GridView::Day, 6), (5, true));
        // The month view has no day count to limit.
        assert_eq!(clamp_day_count(GridView::Month, 40), (40, false));
    }

    #[test]
    fn wheel_pixels_add_up_to_whole_weeks_and_keep_the_remainder() {
        // Scrolling down (negative delta) goes to later weeks.
        assert_eq!(weeks_for_scroll(0.0, -96.0), (2, 0.0));
        assert_eq!(weeks_for_scroll(0.0, -20.0), (0, 20.0));
        assert_eq!(weeks_for_scroll(20.0, -30.0), (1, 2.0));
        assert_eq!(weeks_for_scroll(0.0, 48.0), (-1, 0.0));
        assert_eq!(weeks_for_scroll(5.0, f32::NAN), (0, 5.0));
    }

    #[test]
    fn the_focused_month_is_the_one_in_the_middle_of_the_grid() {
        // December 2026, Monday first: the grid starts on 30 November.
        let start = month_view_start(date(2026, 12, 20), false);
        assert_eq!(start, date(2026, 11, 30));
        assert_eq!(month_focus_date(start), date(2026, 12, 17));
        // Scrolled by two weeks the January dates of the last rows are not yet the focus ...
        assert!(in_focus_month(
            date(2026, 12, 28),
            month_focus_date(start + chrono::Duration::days(14))
        ));
        // ... and by five weeks January is.
        let scrolled = month_focus_date(start + chrono::Duration::days(35));
        assert_eq!(scrolled, date(2027, 1, 21));
        assert!(!in_focus_month(date(2026, 12, 28), scrolled));
        assert!(in_focus_month(date(2027, 1, 4), scrolled));
        // A Sunday start moves the first row.
        assert_eq!(
            month_view_start(date(2026, 12, 20), true),
            date(2026, 11, 29)
        );
    }
}
