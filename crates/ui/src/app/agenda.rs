//! The tray flyout (left click on the tray icon): today's date and week, today's events from the
//! cache and an unread-mail summary, in the "Tray flyout" canvas design. It is the shell in
//! `agenda_only` mode, shown in its own small window that closes when it loses focus. The window
//! takes the height of its content (`platform::fit_flyout`), up to the flyout's maximum.

use super::preferences::ClockFormat;
use super::*;
use crate::widgets::{icon, micro_label, muted_text, primary_button, secondary_button_with};
use chrono::{DateTime, TimeZone};

/// Events listed in the flyout before "+N more".
const MAX_EVENTS: usize = 4;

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

/// The event the flyout fills: the first timed one that has not started. A running or all-day
/// event is not "next".
fn next_event_index(events: &[CalendarEvent], now: DateTime<Utc>) -> Option<usize> {
    events
        .iter()
        .position(|event| !event.all_day && event.start > now)
}

/// "In 14 min" for a timed event that starts within the hour, otherwise nothing. Rounds up, so an
/// event 20 seconds away still says "In 1 min".
fn starts_in(event: &CalendarEvent, now: DateTime<Utc>) -> Option<String> {
    let seconds = (event.start - now).num_seconds();
    let minutes = (seconds + 59) / 60;
    (!event.all_day && seconds > 0 && (1..60).contains(&minutes))
        .then(|| format!("In {minutes} min"))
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

/// A day's leading bar and its two lines: the title in medium weight, the detail muted. The next
/// event is `hot` (filled).
fn agenda_row(color: u32, title: String, detail: String, hot: bool) -> Div {
    div()
        .px(px(10.0))
        .py(px(8.0))
        .flex()
        .gap(px(10.0))
        .items_stretch()
        .rounded(px(crate::theme::RADIUS_MD))
        .when(hot, |element| element.bg(rgb(p().sidebar)))
        .child(
            div()
                .w(px(3.0))
                .flex_shrink_0()
                .rounded(px(2.0))
                .bg(rgb(crate::theme::tone(color))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(rgb(p().muted))
                        .child(detail),
                ),
        )
}

impl Shell {
    fn flyout_section(label: String) -> Div {
        div()
            .px(px(18.0))
            .pt(px(10.0))
            .pb(px(4.0))
            .child(micro_label(label))
    }

    /// The rows of one day in the flyout: the events, then "+N more".
    fn flyout_day(
        &self,
        events: Vec<CalendarEvent>,
        hidden: usize,
        now: DateTime<Utc>,
        highlight_next: bool,
        context: &mut Context<Self>,
    ) -> Div {
        let clock = self.preferences.clock;
        let next = highlight_next
            .then(|| next_event_index(&events, now))
            .flatten();

        div()
            .px(px(8.0))
            .flex()
            .flex_col()
            .children(events.into_iter().enumerate().map(|(index, event)| {
                let range = time_range(&event, &self.timezone, clock);
                let mut detail = starts_in(&event, now)
                    .map(|soon| format!("{soon} · {range}"))
                    .unwrap_or(range);
                if !event.location.trim().is_empty() {
                    detail = format!("{detail} · {}", event.location.trim());
                }
                agenda_row(
                    event.color,
                    event.title.clone(),
                    detail,
                    next == Some(index),
                )
                .id(SharedString::from(format!("agenda-{}", event.event_id)))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(p().sidebar)))
                .on_click(context.listener(move |_, _, window, context| {
                    crate::show_event(event.clone(), context);
                    window.remove_window();
                }))
            }))
            .when(hidden > 0, |element| {
                element.child(
                    div()
                        .px(px(10.0))
                        .py(px(4.0))
                        .child(muted_text(format!("+{hidden} more in the calendar"))),
                )
            })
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
        let all_day = self.preferences.tray_all_day;
        let (today_events, today_hidden) =
            agenda_day(&visible, now, &self.timezone, all_day, 0, MAX_EVENTS);
        let (tomorrow_events, tomorrow_hidden) =
            agenda_day(&visible, now, &self.timezone, all_day, 1, MAX_EVENTS);
        // An empty day keeps the bar of the first calendar.
        let first_color = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .map(|calendar| calendar.color)
            .next()
            .unwrap_or_default();
        // Before the first snapshot nothing is known: no "No events" or "not connected" yet.
        let loaded = self.snapshot_loaded;
        let failed = self
            .snapshot
            .accounts
            .iter()
            .any(|account| account.error.is_some());
        let status = if failed {
            "Saved events, refresh failed".to_owned()
        } else if self.syncing {
            "Syncing…".to_owned()
        } else {
            self.last_sync_clock()
                .map(|clock| format!("Synced {clock}"))
                .unwrap_or_else(|| "Up to date".into())
        };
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
            .text_size(px(13.0))
            .text_color(rgb(palette.foreground))
            .child(
                div()
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(8.0))
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(today.format("%A, %-d %B").to_string()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .text_color(rgb(palette.muted))
                            .child(status),
                    ),
            )
            .child(
                div()
                    .id("agenda-list")
                    .flex_shrink(1.0)
                    .min_h_0()
                    .pb(px(6.0))
                    .overflow_y_scroll()
                    .child(Self::flyout_section("Today".into()))
                    .when(loaded && today_events.is_empty(), |element| {
                        element.child(div().px(px(8.0)).child(agenda_row(
                            first_color,
                            "No events".into(),
                            "Enjoy the day".into(),
                            false,
                        )))
                    })
                    .child(self.flyout_day(today_events, today_hidden, now, true, context))
                    .when(!tomorrow_events.is_empty(), |element| {
                        element
                            .child(Self::flyout_section("Tomorrow".into()))
                            .child(self.flyout_day(
                                tomorrow_events,
                                tomorrow_hidden,
                                now,
                                false,
                                context,
                            ))
                    }),
            )
            .child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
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
                                .gap(px(6.0))
                                .child(icon("icons/plus.svg", 13.0, palette.foreground))
                                .child("New event"),
                        )
                        .on_click(|_, _, context| crate::open_new_event(context)),
                    )
                    .child(div().flex_1())
                    .child(primary_button("agenda-open", "Open Brief").on_click(
                        |_, _, context| {
                            context.activate(true);
                            crate::open_main(context);
                        },
                    )),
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
        assert_eq!(starts_in(&events[0], now).as_deref(), Some("In 14 min"));
        assert_eq!(starts_in(&events[1], now), None, "not within the hour");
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
    fn only_the_next_event_that_has_not_started_is_filled() {
        let now = at(24, 9);
        let events = [
            event("Holiday", at(24, 0), 24, true),
            event("Running", at(24, 8), 2, false),
            event("Next", at(24, 11), 1, false),
            event("Later", at(24, 13), 1, false),
        ];
        assert_eq!(next_event_index(&events, now), Some(2));
        assert_eq!(next_event_index(&events[..2], now), None);
    }

    #[test]
    fn a_start_under_a_minute_away_rounds_up() {
        let now = at(24, 9);
        let soon = event("Soon", now + Duration::seconds(20), 1, false);
        let hour = event("Hour", now + Duration::minutes(60), 1, false);
        assert_eq!(starts_in(&soon, now).as_deref(), Some("In 1 min"));
        assert_eq!(starts_in(&hour, now), None);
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
