//! The tray flyout (left click on the tray icon): a compact Windows 11-style card with today's
//! date and the sync state, a highlight for the running or next event, today's remaining events,
//! tomorrow's, and New event / Open Brief. It is the shell in `agenda_only` mode, shown in its own
//! small window that closes when it loses focus.
//!
//! Every block has a fixed height, so the window's height is known from the data alone
//! (`AgendaData::height`): the window opens at that height and is never resized after it is shown
//! unless the data changes (`platform::fit_flyout` corrects a difference of more than 1 px).

use super::preferences::ClockFormat;
use super::*;
use crate::widgets::{icon, primary_button_with, secondary_button_with};
use chrono::{DateTime, TimeZone};

/// Events listed per day in the flyout before "+N more".
const MAX_ROWS: usize = 5;

/// The surface's 1 px border on both sides.
const BORDER: f32 = 2.0;
const HEADER_HEIGHT: f32 = 32.0;
/// The highlight card: two lines (15 + 14) in 4 px of padding and a 1 px border.
const FEATURED_HEIGHT: f32 = 39.0;
const FEATURED_GAP: f32 = 4.0;
const SECTION_HEIGHT: f32 = 20.0;
const ROW_HEIGHT: f32 = 24.0;
const EMPTY_HEIGHT: f32 = 22.0;
const MORE_HEIGHT: f32 = 20.0;
/// The hairline between the Today and Tomorrow groups with 6 px above and below.
const SEPARATOR_HEIGHT: f32 = 13.0;
/// Side padding of the header, labels, card and footer.
const SIDE: f32 = 10.0;
const LIST_BOTTOM: f32 = 4.0;
/// A 24 px button centred with the hairline above.
const FOOTER_HEIGHT: f32 = 36.0;
/// Width of the time column of a row.
const TIME_COLUMN: f32 = 48.0;

/// The events of the day `days_ahead` after today that have not ended, all-day events first (left
/// out when `include_all_day` is off), at most `limit` of them, and how many more did not fit.
pub(super) fn agenda_day(
    events: &[CalendarEvent],
    now: DateTime<Utc>,
    zone: &Tz,
    include_all_day: bool,
    days_ahead: i64,
    limit: usize,
) -> (Vec<CalendarEvent>, usize) {
    let day = now.with_timezone(zone).date_naive() + Duration::days(days_ahead);
    let start = start_of_day(day, zone);
    let end = start_of_day(day + Duration::days(1), zone);
    let mut listed: Vec<CalendarEvent> = events
        .iter()
        .filter(|event| {
            event.start < end
                && event.end > start
                && event.end > now
                && (include_all_day || !event.all_day)
        })
        .cloned()
        .collect();
    listed.sort_by_key(|event| (!event.all_day, event.start));
    let hidden = listed.len().saturating_sub(limit);
    listed.truncate(limit);

    (listed, hidden)
}

/// First valid instant of `date` in `zone`: a zone whose clocks skip midnight (a DST gap, as in
/// America/Havana) starts its day at the first local time that exists.
fn start_of_day(date: NaiveDate, zone: &Tz) -> DateTime<Utc> {
    let mut local = date.and_time(chrono::NaiveTime::MIN);
    loop {
        match zone.from_local_datetime(&local) {
            chrono::LocalResult::Single(instant) | chrono::LocalResult::Ambiguous(instant, _) => {
                return instant.with_timezone(&Utc);
            }
            chrono::LocalResult::None => local += Duration::minutes(30),
        }
    }
}

/// The event the highlight card shows and whether it is running: the first timed event that has
/// started and not ended, else the first timed one that has not started. All-day events never
/// are.
fn featured_index(events: &[CalendarEvent], now: DateTime<Utc>) -> Option<(usize, bool)> {
    events
        .iter()
        .position(|event| !event.all_day && event.start <= now && event.end > now)
        .map(|index| (index, true))
        .or_else(|| {
            events
                .iter()
                .position(|event| !event.all_day && event.start > now)
                .map(|index| (index, false))
        })
}

/// "in 25 min" or "in 2 h 5 min", rounded up to the minute; nothing for a start that is a day or
/// more away or has passed.
fn starts_in(event: &CalendarEvent, now: DateTime<Utc>) -> Option<String> {
    let seconds = (event.start - now).num_seconds();
    let minutes = (seconds + 59) / 60;
    if event.all_day || seconds <= 0 || minutes >= 24 * 60 {
        return None;
    }

    Some(match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("in {minutes} min"),
        (hours, 0) => format!("in {hours} h"),
        (hours, minutes) => format!("in {hours} h {minutes} min"),
    })
}

/// `10 AM–11:30 AM` (or `10:00–11:30`), as in the week grid, or `All day`.
fn time_range(event: &CalendarEvent, zone: &Tz, clock: ClockFormat) -> String {
    if event.all_day {
        return "All day".into();
    }

    clock.range(
        &event.start.with_timezone(zone),
        &event.end.with_timezone(zone),
    )
}

/// The second line of the highlight card: "Now, ends 10:30" for a running event, otherwise the
/// range and when it starts ("10:30–11 AM · in 25 min"), then the location.
fn featured_detail(
    event: &CalendarEvent,
    running: bool,
    now: DateTime<Utc>,
    zone: &Tz,
    clock: ClockFormat,
) -> String {
    let mut detail = if running {
        format!(
            "Now, ends {}",
            clock.compact(&event.end.with_timezone(zone))
        )
    } else {
        let range = time_range(event, zone, clock);
        starts_in(event, now).map_or(range.clone(), |soon| format!("{range} · {soon}"))
    };
    if !event.location.trim().is_empty() {
        detail = format!("{detail} · {}", event.location.trim());
    }

    detail
}

/// What the flyout lists, from the visible events: the highlighted event, then each day's rows
/// without it. Built the same way for the drawn view and for the height the window opens at.
pub(super) struct AgendaData {
    featured: Option<(CalendarEvent, bool)>,
    today: Vec<CalendarEvent>,
    today_hidden: usize,
    tomorrow: Vec<CalendarEvent>,
    tomorrow_hidden: usize,
}

impl AgendaData {
    pub(super) fn build(
        events: &[CalendarEvent],
        now: DateTime<Utc>,
        zone: &Tz,
        include_all_day: bool,
    ) -> Self {
        let (mut today, _) = agenda_day(events, now, zone, include_all_day, 0, usize::MAX);
        let featured =
            featured_index(&today, now).map(|(index, running)| (today.remove(index), running));
        let today_hidden = today.len().saturating_sub(MAX_ROWS);
        today.truncate(MAX_ROWS);
        let (tomorrow, tomorrow_hidden) =
            agenda_day(events, now, zone, include_all_day, 1, MAX_ROWS);

        Self {
            featured,
            today,
            today_hidden,
            tomorrow,
            tomorrow_hidden,
        }
    }

    /// The flyout's height: the sum of its fixed-height blocks. Before the first snapshot the
    /// lists are not drawn at all, only the header and the footer.
    pub(super) fn height(&self, loaded: bool) -> f32 {
        let day = |rows: &[CalendarEvent], hidden: usize| {
            SECTION_HEIGHT
                + if rows.is_empty() {
                    EMPTY_HEIGHT
                } else {
                    rows.len() as f32 * ROW_HEIGHT
                }
                + if hidden > 0 { MORE_HEIGHT } else { 0.0 }
        };
        let list = if loaded {
            self.featured
                .as_ref()
                .map_or(0.0, |_| FEATURED_HEIGHT + FEATURED_GAP)
                + day(&self.today, self.today_hidden)
                + SEPARATOR_HEIGHT
                + day(&self.tomorrow, self.tomorrow_hidden)
                + LIST_BOTTOM
        } else {
            0.0
        };

        (BORDER + HEADER_HEIGHT + list + FOOTER_HEIGHT).min(crate::platform::FLYOUT_HEIGHT)
    }
}

/// The height the flyout window opens at for the model as it is now, so a window never has to be
/// resized after it is shown (the flyout shows no calendar's visibility toggles: all are on).
pub fn flyout_height_for(model: &Model, preferences: &Preferences) -> f32 {
    let zone = model
        .snapshot
        .zone
        .or_else(brief_sync::system_zone)
        .unwrap_or(Tz::UTC);
    let data = AgendaData::build(
        &model.snapshot.events,
        Utc::now(),
        &zone,
        preferences.tray_all_day,
    );

    data.height(model.snapshot_loaded)
}

/// The label of a day: its name in the foreground colour (11 px medium) and its date muted.
fn section_label(name: &'static str, date: NaiveDate) -> Div {
    let palette = p();

    div()
        .h(px(SECTION_HEIGHT))
        .px(px(SIDE))
        .flex()
        .items_center()
        .gap(px(5.0))
        .text_size(px(11.0))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.foreground))
                .child(name),
        )
        .child(
            div()
                .text_color(rgb(palette.muted))
                .child(date.format("%a %-d").to_string()),
        )
}

/// A full-width hairline with 6 px above and below, between two days.
fn day_separator() -> Div {
    div()
        .h(px(SEPARATOR_HEIGHT))
        .flex()
        .items_center()
        .child(div().h(px(1.0)).w_full().bg(rgb(p().border_subtle)))
}

/// A line of muted text where a day has nothing to list.
fn empty_line(text: &'static str) -> Div {
    div()
        .h(px(EMPTY_HEIGHT))
        .px(px(SIDE))
        .flex()
        .items_center()
        .text_size(px(12.0))
        .text_color(rgb(p().muted))
        .child(text)
}

impl Shell {
    /// One 28 px row: the start time (or "All day") in a fixed column, a dot in the event's colour
    /// and the title. A click opens the event in Brief.
    fn flyout_row(&self, event: &CalendarEvent, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let time = if event.all_day {
            "All day".to_owned()
        } else {
            self.preferences
                .clock
                .compact(&event.start.with_timezone(&self.timezone))
        };
        let opened = event.clone();

        div()
            .id(SharedString::from(format!("agenda-{}", event.event_id)))
            .h(px(ROW_HEIGHT))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(crate::theme::RADIUS_LG))
            .text_size(px(12.0))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(palette.hover)))
            .child(
                div()
                    .w(px(TIME_COLUMN))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .child(time),
            )
            .child(
                div()
                    .size(px(6.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(crate::theme::tone(event.color))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(event.title.clone()),
            )
            .on_click(context.listener(move |_, _, window, context| {
                crate::show_event(opened.clone(), context);
                window.remove_window();
            }))
    }

    /// The highlight card of the running or next event: a colour bar, the title, then when.
    fn flyout_featured(
        &self,
        event: &CalendarEvent,
        running: bool,
        now: DateTime<Utc>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let detail = featured_detail(event, running, now, &self.timezone, self.preferences.clock);
        let opened = event.clone();

        div()
            .id("agenda-next")
            .mx(px(SIDE))
            .mb(px(FEATURED_GAP))
            .h(px(FEATURED_HEIGHT))
            .px(px(10.0))
            .py(px(4.0))
            .flex()
            .gap(px(10.0))
            .items_stretch()
            .rounded(px(crate::theme::RADIUS_LG))
            .border_1()
            .border_color(rgb(palette.border_subtle))
            .bg(rgb(crate::theme::mix(
                palette.foreground,
                palette.popover,
                0.05,
            )))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(palette.hover)))
            .child(
                div()
                    .w(px(3.0))
                    .flex_shrink_0()
                    .rounded(px(2.0))
                    .bg(rgb(crate::theme::tone(event.color))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .h(px(15.0))
                            .truncate()
                            .text_size(px(12.0))
                            .line_height(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(event.title.clone()),
                    )
                    .child(
                        div()
                            .h(px(14.0))
                            .truncate()
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(rgb(palette.muted))
                            .child(detail),
                    ),
            )
            .on_click(context.listener(move |_, _, window, context| {
                crate::show_event(opened.clone(), context);
                window.remove_window();
            }))
    }

    /// A day: its label, the rows or the empty line, and "+N more".
    fn flyout_day(
        &self,
        label: &'static str,
        date: NaiveDate,
        empty: &'static str,
        events: &[CalendarEvent],
        hidden: usize,
        context: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .child(section_label(label, date))
            .when(events.is_empty(), |element| {
                element.child(empty_line(empty))
            })
            .when(!events.is_empty(), |element| {
                element.child(
                    div()
                        .px(px(2.0))
                        .flex()
                        .flex_col()
                        .children(events.iter().map(|event| self.flyout_row(event, context))),
                )
            })
            .when(hidden > 0, |element| {
                element.child(
                    div()
                        .h(px(MORE_HEIGHT))
                        .px(px(SIDE))
                        .flex()
                        .items_center()
                        .text_size(px(11.0))
                        .text_color(rgb(p().muted))
                        .child(format!("+{hidden} more")),
                )
            })
    }

    /// The date on the left; on the right the sync state: a dot and "Synced 20:44", or a warning
    /// when the last refresh failed.
    fn flyout_header(&self, today: NaiveDate) -> Div {
        let palette = p();
        let failed = self
            .snapshot
            .accounts
            .iter()
            .any(|account| account.error.is_some());
        let (status, dot) = if failed {
            ("Refresh failed".to_owned(), palette.destructive)
        } else if self.syncing {
            ("Syncing…".to_owned(), palette.muted)
        } else {
            (
                self.last_sync_clock()
                    .map(|clock| format!("Synced {clock}"))
                    .unwrap_or_else(|| "Up to date".into()),
                palette.muted,
            )
        };

        div()
            .h(px(HEADER_HEIGHT))
            .px(px(SIDE))
            .flex()
            .items_center()
            .gap(px(8.0))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(today.format("%a, %-d %b").to_string()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .child(div().size(px(6.0)).rounded_full().bg(rgb(dot)))
                    .child(status),
            )
    }

    pub(super) fn agenda(&self, window: &Window, context: &mut Context<Self>) -> Div {
        let palette = p();
        // Laid out free of the window's height, so the window can follow the content's height.
        let max_height =
            window
                .display(context)
                .map_or(px(crate::platform::FLYOUT_HEIGHT), |display| {
                    px(crate::platform::FLYOUT_HEIGHT)
                        .min(display.visible_bounds().size.height - px(24.0))
                });
        let now = Utc::now();
        let today = now.with_timezone(&self.timezone).date_naive();
        let visible: Vec<CalendarEvent> = self
            .snapshot
            .events
            .iter()
            .filter(|event| self.calendar_visible(event))
            .cloned()
            .collect();
        let data = AgendaData::build(&visible, now, &self.timezone, self.preferences.tray_all_day);
        // Before the first snapshot nothing is known: no empty lines or "not connected" yet.
        let loaded = self.snapshot_loaded;

        div()
            .debug_selector(|| "agenda-surface".into())
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .max_h(max_height)
            .flex()
            .flex_col()
            .bg(rgb(palette.popover))
            .border_1()
            .border_color(rgb(palette.border))
            .font_family(crate::fonts::SANS)
            .text_size(px(12.0))
            .text_color(rgb(palette.foreground))
            .child(self.flyout_header(today))
            .when(loaded, |element| {
                element.child(
                    div()
                        .id("agenda-list")
                        .flex_shrink(1.0)
                        .min_h_0()
                        .pb(px(LIST_BOTTOM))
                        .overflow_y_scroll()
                        .when_some(data.featured.as_ref(), |list, (event, running)| {
                            list.child(self.flyout_featured(event, *running, now, context))
                        })
                        .child(self.flyout_day(
                            "Today",
                            today,
                            "Nothing else today",
                            &data.today,
                            data.today_hidden,
                            context,
                        ))
                        .child(day_separator())
                        .child(self.flyout_day(
                            "Tomorrow",
                            today + Duration::days(1),
                            "No events tomorrow",
                            &data.tomorrow,
                            data.tomorrow_hidden,
                            context,
                        )),
                )
            })
            .child(
                div()
                    .h(px(FOOTER_HEIGHT))
                    .px(px(SIDE))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(palette.border_subtle))
                    .child(
                        secondary_button_with(
                            "agenda-new-event",
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(icon("icons/plus.svg", 12.0, palette.foreground))
                                .child("New event"),
                        )
                        .h(px(24.0))
                        .px(px(10.0))
                        .text_size(px(12.0))
                        .on_click(|_, _, context| crate::open_new_event(context)),
                    )
                    .child(div().flex_1())
                    .child(
                        primary_button_with("agenda-open", "Open Brief")
                            .h(px(24.0))
                            .px(px(10.0))
                            .text_size(px(12.0))
                            .on_click(|_, _, context| {
                                context.activate(true);
                                crate::open_main(context);
                            }),
                    ),
            )
            .child(
                canvas(
                    |bounds, window, context| {
                        crate::platform::fit_flyout(bounds.size.height, window, context)
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn event(title: &str, start: DateTime<Utc>, hours: i64, all_day: bool) -> CalendarEvent {
        CalendarEvent {
            event_id: title.into(),
            calendar_id: "a/c".into(),
            title: title.into(),
            start,
            end: start + Duration::hours(hours),
            timezone: "UTC".into(),
            all_day,
            description: String::new(),
            location: String::new(),
            color: 0,
            revision: 0,
            read_only: false,
        }
    }

    fn at(day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, day, hour, 0, 0).unwrap()
    }

    #[test]
    fn only_todays_events_that_have_not_ended_are_listed() {
        let now = at(24, 9);
        let events = [
            event("Review", at(24, 10), 1, false),
            event("Tomorrow", at(25, 10), 1, false),
            event("Sync", at(26, 14), 1, false),
            event("Over", at(24, 7), 1, false),
            event("Running", at(24, 8), 2, false),
        ];

        let (today, hidden) = agenda_day(&events, now, &Tz::UTC, true, 0, 6);
        let titles: Vec<_> = today.iter().map(|event| event.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Running", "Review"],
            "ended and later days are left out"
        );
        assert_eq!(hidden, 0);

        let (today, hidden) = agenda_day(&events[1..3], now, &Tz::UTC, true, 0, 6);
        assert!(today.is_empty(), "a day without events lists nothing");
        assert_eq!(hidden, 0);
    }

    #[test]
    fn all_day_events_follow_the_preference_and_today_is_capped() {
        let now = at(24, 9);
        let mut events = vec![event("Holiday", at(24, 0), 24, true)];
        for index in 0..8 {
            events.push(event(&format!("E{index}"), at(24, 10 + index), 1, false));
        }

        let (today, hidden) = agenda_day(&events, now, &Tz::UTC, false, 0, 6);
        assert_eq!(today.len(), 6);
        assert!(today.iter().all(|event| !event.all_day));
        assert_eq!(hidden, 2);

        let (today, hidden) = agenda_day(&events, now, &Tz::UTC, true, 0, 6);
        assert_eq!(today[0].title, "Holiday", "all-day events come first");
        assert_eq!(hidden, 3);
    }

    #[test]
    fn tomorrow_lists_the_next_day_and_a_soon_event_says_when() {
        let now = at(24, 9);
        let events = [
            event("Today", at(24, 9) + Duration::minutes(14), 1, false),
            event("Gym", at(25, 7), 1, false),
            event("Later", at(26, 7), 1, false),
        ];

        let (tomorrow, hidden) = agenda_day(&events, now, &Tz::UTC, true, 1, 6);
        assert_eq!(
            tomorrow
                .iter()
                .map(|e| e.title.as_str())
                .collect::<Vec<_>>(),
            ["Gym"]
        );
        assert_eq!(hidden, 0);
        assert_eq!(starts_in(&events[0], now).as_deref(), Some("in 14 min"));
        assert_eq!(starts_in(&events[1], now).as_deref(), Some("in 22 h"));
        assert_eq!(starts_in(&events[2], now), None, "a day or more away");
        assert_eq!(starts_in(&events[0], at(24, 10)), None, "already started");
    }

    #[test]
    fn a_dst_gap_at_midnight_still_lists_the_day() {
        // Cuba's clocks jump from 00:00 to 01:00 on 2026-03-08, so that midnight does not exist.
        let havana: Tz = "America/Havana".parse().unwrap();
        let now = Utc.with_ymd_and_hms(2026, 3, 8, 12, 0, 0).unwrap();
        let events = [event(
            "Early",
            Utc.with_ymd_and_hms(2026, 3, 8, 16, 0, 0).unwrap(),
            1,
            false,
        )];

        let (today, _) = agenda_day(&events, now, &havana, true, 0, 6);
        assert_eq!(today.len(), 1);
        let (tomorrow, _) = agenda_day(&events, now - Duration::days(1), &havana, true, 1, 6);
        assert_eq!(tomorrow.len(), 1, "the day before reaches into the gap day");
    }

    #[test]
    fn the_highlight_is_the_running_event_else_the_next_one() {
        let now = at(24, 9);
        let events = [
            event("Holiday", at(24, 0), 24, true),
            event("Running", at(24, 8), 2, false),
            event("Next", at(24, 11), 1, false),
            event("Later", at(24, 13), 1, false),
        ];
        assert_eq!(featured_index(&events, now), Some((1, true)));
        assert_eq!(featured_index(&events[2..], now), Some((0, false)));
        assert_eq!(
            featured_index(&events[..1], now),
            None,
            "all-day is never featured"
        );
    }

    #[test]
    fn the_data_lists_the_rest_of_each_day_without_the_highlight() {
        let now = at(24, 9);
        let mut events = vec![
            event("Holiday", at(24, 0), 24, true),
            event("Running", at(24, 8), 2, false),
        ];
        for index in 0..7 {
            events.push(event(&format!("E{index}"), at(24, 11 + index), 1, false));
        }
        events.push(event("Gym", at(25, 7), 1, false));

        let data = AgendaData::build(&events, now, &Tz::UTC, true);
        assert_eq!(
            data.featured.as_ref().map(|(e, r)| (e.title.as_str(), *r)),
            Some(("Running", true))
        );
        assert_eq!(data.today.len(), MAX_ROWS);
        assert_eq!(data.today[0].title, "Holiday", "all-day first");
        assert_eq!(data.today_hidden, 8 - MAX_ROWS);
        assert_eq!(data.tomorrow.len(), 1);

        let empty = AgendaData::build(&[], now, &Tz::UTC, true);
        let rows = SECTION_HEIGHT * 2.0 + EMPTY_HEIGHT * 2.0 + SEPARATOR_HEIGHT + LIST_BOTTOM;
        assert_eq!(
            empty.height(true),
            BORDER + HEADER_HEIGHT + rows + FOOTER_HEIGHT
        );
        assert_eq!(
            empty.height(false),
            BORDER + HEADER_HEIGHT + FOOTER_HEIGHT,
            "nothing listed before the first snapshot"
        );
    }

    #[test]
    fn the_highlight_line_says_when_and_where() {
        let now = at(24, 9);
        let mut next = event("Next", at(24, 9) + Duration::minutes(25), 1, false);
        next.location = "Room 4".into();
        assert_eq!(
            featured_detail(&next, false, now, &Tz::UTC, ClockFormat::Hours24),
            "09:25–10:25 · in 25 min · Room 4"
        );
        let running = event("Running", at(24, 8), 2, false);
        assert_eq!(
            featured_detail(&running, true, now, &Tz::UTC, ClockFormat::Hours24),
            "Now, ends 10:00"
        );
    }

    #[test]
    fn a_start_under_a_minute_away_rounds_up() {
        let now = at(24, 9);
        let soon = event("Soon", now + Duration::seconds(20), 1, false);
        let hour = event("Hour", now + Duration::minutes(60), 1, false);
        assert_eq!(starts_in(&soon, now).as_deref(), Some("in 1 min"));
        assert_eq!(starts_in(&hour, now).as_deref(), Some("in 1 h"));
    }

    #[test]
    fn a_range_follows_the_clock_format() {
        let meeting = event("M", at(24, 14), 1, false);
        assert_eq!(
            time_range(&meeting, &Tz::UTC, ClockFormat::Hours24),
            "14:00–15:00"
        );
        assert_eq!(
            time_range(&meeting, &Tz::UTC, ClockFormat::Hours12),
            "2 PM–3 PM"
        );
        assert_eq!(
            time_range(
                &event("D", at(24, 0), 24, true),
                &Tz::UTC,
                ClockFormat::Hours24
            ),
            "All day"
        );
    }
}
