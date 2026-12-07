//! The calendar events panel: a click on a calendar row docks a 300 px list of that calendar's
//! events next to the sidebar, grouped by local day (`service/upcoming.rs` holds the data).
//!
//! The panel asks the service for the list when it opens (`Handle::load_upcoming`) and gives it
//! back when it closes (`Handle::release_upcoming`). It only draws the snapshot: loading, failure,
//! stale and truncated lists are said next to the events, never instead of them.

use super::preferences::ClockFormat;
use super::*;
use crate::service::UpcomingEvents;
use crate::service::snapshot::split_calendar_key;
use crate::theme::{RADIUS_MD, UPCOMING_PANEL_WIDTH};
use crate::widgets::{icon, tip};

/// Which calendar's panel is open and whether it is pinned (a pinned panel stays open after an
/// event is picked from it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UpcomingPanel {
    pub(super) calendar_key: String,
    pub(super) pinned: bool,
}

/// Events grouped by the local day of their start, in the order given.
pub(super) fn group_by_day(
    events: &[CalendarEvent],
    zone: Tz,
) -> Vec<(NaiveDate, Vec<&CalendarEvent>)> {
    let mut groups: Vec<(NaiveDate, Vec<&CalendarEvent>)> = Vec::new();
    for event in events {
        let date = event.start.with_timezone(&zone).date_naive();
        match groups.last_mut() {
            Some((last, list)) if *last == date => list.push(event),
            _ => groups.push((date, vec![event])),
        }
    }

    groups
}

/// "Wed Dec 16", with the year ("Thu May 6, 2027") when it is not `today`'s year.
pub(super) fn day_heading(date: NaiveDate, today: NaiveDate) -> String {
    if date.year() == today.year() {
        date.format("%a %b %-d").to_string()
    } else {
        date.format("%a %b %-d, %Y").to_string()
    }
}

/// "30 min", "1 h", "1 h 30 min".
pub(super) fn duration_text(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The time line of an event row: "All-day" (with the day count of a longer one), or the range
/// "6 – 6:30 PM" and its duration "30 min".
pub(super) fn when_text(
    event: &CalendarEvent,
    zone: Tz,
    clock: ClockFormat,
) -> (String, Option<String>) {
    if event.all_day {
        let days = (event.end - event.start).num_days();

        return ("All-day".into(), (days > 1).then(|| format!("{days} days")));
    }
    let start = event.start.with_timezone(&zone);
    let end = event.end.with_timezone(&zone);
    let minutes = (event.end - event.start).num_minutes();
    let same_half_day =
        (start.hour() < 12) == (end.hour() < 12) && start.date_naive() == end.date_naive();
    let range = if clock == ClockFormat::Hours12 && same_half_day {
        // "6 – 6:30 PM": the suffix is written once.
        let compact = clock.compact(&start);
        let first = compact
            .rsplit_once(' ')
            .map_or(compact.as_str(), |(time, _)| time);

        format!("{first} – {}", clock.compact(&end))
    } else {
        format!("{} – {}", clock.compact(&start), clock.compact(&end))
    };

    (range, Some(duration_text(minutes)))
}

/// What the panel body shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PanelState {
    /// The first read has not come back and nothing is cached yet.
    Loading,
    /// The read failed and there is nothing to show: unknown, not empty.
    Failed(String),
    /// Read, and no event from today on.
    Empty,
    Events,
}

pub(super) fn panel_state(upcoming: &UpcomingEvents) -> PanelState {
    if !upcoming.events.is_empty() {
        PanelState::Events
    } else if let Some(error) = &upcoming.error {
        PanelState::Failed(error.clone())
    } else if upcoming.loading
        || (upcoming.fetched_at.is_none() && upcoming.complete_through.is_none())
    {
        PanelState::Loading
    } else {
        PanelState::Empty
    }
}

/// The note under the header: a failed refresh with a copy to show, an outdated copy, a refresh
/// in progress.
pub(super) fn panel_note(upcoming: &UpcomingEvents) -> Option<String> {
    if upcoming.events.is_empty() {
        return None;
    }
    if let Some(error) = &upcoming.error {
        return Some(format!(
            "Could not refresh: {error} Showing the saved list."
        ));
    }
    if upcoming.loading {
        return Some("Updating events…".into());
    }
    upcoming
        .stale
        .then(|| "Saved list, it may be out of date.".to_owned())
}

/// A subscribed calendar (holidays, imported feeds) reads like a feed: Google gives it no write
/// access, or its id names it as a holiday or import calendar.
pub(super) fn is_feed(calendar_key: &str, writable: bool) -> bool {
    let calendar_id = split_calendar_key(calendar_key).map_or("", |(_, id)| id);

    !writable || calendar_id.contains("#holiday@") || calendar_id.contains("@import.calendar.")
}

impl Shell {
    /// Opens the events panel of `calendar_key`, or closes it when it is already that calendar's.
    pub(super) fn toggle_upcoming(&mut self, calendar_key: &str, context: &mut Context<Self>) {
        if self
            .upcoming_panel
            .as_ref()
            .is_some_and(|panel| panel.calendar_key == calendar_key)
        {
            self.close_upcoming(context);
            return;
        }
        let pinned = self
            .upcoming_panel
            .as_ref()
            .is_some_and(|panel| panel.pinned);
        self.release_upcoming_list();
        self.upcoming_panel = Some(UpcomingPanel {
            calendar_key: calendar_key.to_owned(),
            pinned,
        });
        self.request_upcoming_list();
        self.close_calendar_layers();
        context.notify();
    }

    pub(super) fn close_upcoming(&mut self, context: &mut Context<Self>) {
        self.release_upcoming_list();
        self.upcoming_panel = None;
        context.notify();
    }

    fn request_upcoming_list(&self) {
        if let Some((account_id, calendar_id)) = self
            .upcoming_panel
            .as_ref()
            .and_then(|panel| split_calendar_key(&panel.calendar_key))
        {
            self.handle.load_upcoming(account_id, calendar_id);
        }
    }

    fn release_upcoming_list(&self) {
        if let Some((account_id, calendar_id)) = self
            .upcoming_panel
            .as_ref()
            .and_then(|panel| split_calendar_key(&panel.calendar_key))
        {
            self.handle.release_upcoming(account_id, calendar_id);
        }
    }

    /// An event of the panel: its day and week open, with the event selected.
    pub(super) fn open_upcoming_event(
        &mut self,
        event: CalendarEvent,
        context: &mut Context<Self>,
    ) {
        let date = event.start.with_timezone(&self.timezone).date_naive();
        self.select_date(date);
        self.show_details(event, context);
        if self
            .upcoming_panel
            .as_ref()
            .is_some_and(|panel| !panel.pinned)
        {
            self.close_upcoming(context);
        }
    }

    /// A new event in the panel's calendar.
    fn new_event_in_panel_calendar(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(key) = self
            .upcoming_panel
            .as_ref()
            .map(|panel| panel.calendar_key.clone())
        else {
            return;
        };
        let now = Utc::now().with_timezone(&self.timezone);
        let minute = ((now.hour() + 1) * 60).min(22 * 60);
        let Some(color) = self
            .writable_calendars()
            .find(|calendar| calendar.key == key)
            .map(|calendar| calendar.color)
        else {
            self.write_notice =
                Some("This calendar is read-only, so it cannot hold new events.".into());
            context.notify();
            return;
        };
        match self.draft(now.date_naive(), minute, 60) {
            Ok(mut draft) => {
                draft.calendar_id = key;
                draft.color = color;
                self.open_editor(draft, true, window, context);
            }
            Err(reason) => {
                self.write_notice = Some(reason);
                context.notify();
            }
        }
    }

    /// The docked panel; `None` while it is closed.
    pub(super) fn upcoming_panel_view(&self, context: &mut Context<Self>) -> Option<Stateful<Div>> {
        let panel = self
            .upcoming_panel
            .as_ref()
            .filter(|_| !self.sidebar_hidden)?;
        let palette = p();
        let (account_id, calendar_id) = split_calendar_key(&panel.calendar_key)?;
        let calendar = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .find(|calendar| calendar.key == panel.calendar_key);
        let title = calendar
            .map(|calendar| calendar.summary.clone())
            .unwrap_or_default();
        let color = crate::theme::tone(
            self.calendar_color_override(&panel.calendar_key)
                .or(calendar.map(|calendar| calendar.color))
                .unwrap_or(palette.muted),
        );
        let feed = calendar.is_some_and(|calendar| is_feed(&calendar.key, calendar.writable));
        let upcoming = self.snapshot.upcoming_events(account_id, calendar_id);
        let state = panel_state(&upcoming);
        let note = panel_note(&upcoming);
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let (retry_account, retry_calendar) = (account_id.to_owned(), calendar_id.to_owned());
        let (menu_key, pinned) = (panel.calendar_key.clone(), panel.pinned);
        let header_button =
            |id: &'static str, path: &'static str, tooltip: &'static str, on: bool| {
                tip(div().id(id), tooltip)
                    .debug_selector(move || id.into())
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .cursor_pointer()
                    .size(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_MD))
                    .when(on, |button| button.bg(rgb(palette.sidebar_selected)))
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .child(icon(path, 15.0, palette.muted))
            };

        let body = match state {
            PanelState::Events => {
                let groups = group_by_day(&upcoming.events, self.timezone);
                div()
                    .flex()
                    .flex_col()
                    .children(groups.into_iter().map(|(date, events)| {
                        div()
                            .pb(px(10.0))
                            .child(
                                div()
                                    .h(px(30.0))
                                    .flex()
                                    .items_end()
                                    .pb(px(4.0))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(palette.muted))
                                    .child(day_heading(date, today)),
                            )
                            .children(
                                events
                                    .into_iter()
                                    .map(|event| self.upcoming_event_row(event, color, context)),
                            )
                    }))
                    .when(upcoming.truncated, |list| {
                        list.child(
                            div()
                                .py(px(8.0))
                                .text_size(px(11.5))
                                .text_color(rgb(palette.muted))
                                .child(match upcoming.complete_through {
                                    Some(through) => format!(
                                        "Events after {} are not loaded.",
                                        day_heading(
                                            through.with_timezone(&self.timezone).date_naive(),
                                            today
                                        )
                                    ),
                                    None => "Later events are not loaded.".into(),
                                }),
                        )
                    })
                    .into_any_element()
            }
            PanelState::Loading => div()
                .id("upcoming-loading")
                .debug_selector(|| "upcoming-loading".into())
                .pt(px(14.0))
                .text_size(px(12.5))
                .text_color(rgb(palette.muted))
                .child("Loading events…")
                .into_any_element(),
            PanelState::Failed(reason) => div()
                .id("upcoming-failed")
                .debug_selector(|| "upcoming-failed".into())
                .pt(px(14.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .text_size(px(12.5))
                .text_color(rgb(palette.muted))
                .child("Could not load events. This is not an empty calendar.")
                .child(div().text_size(px(11.5)).child(reason))
                .child(
                    div()
                        .id("upcoming-retry")
                        .cursor_pointer()
                        .text_color(rgb(palette.foreground))
                        .child("Retry")
                        .on_click(context.listener(move |app, _, _, _| {
                            app.handle.load_upcoming(&retry_account, &retry_calendar)
                        })),
                )
                .into_any_element(),
            PanelState::Empty => div()
                .id("upcoming-empty")
                .debug_selector(|| "upcoming-empty".into())
                .pt(px(8.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .w_full()
                        .h(px(84.0))
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.sidebar))
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children([150.0, 70.0, 110.0].map(|width| {
                            div()
                                .h(px(8.0))
                                .w(px(width))
                                .rounded_full()
                                .bg(rgb(palette.sidebar_selected))
                        })),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(palette.muted))
                        .child("No upcoming events"),
                )
                .into_any_element(),
        };

        Some(
            div()
                .id("upcoming-panel")
                .debug_selector(|| "upcoming-panel".into())
                .w(px(UPCOMING_PANEL_WIDTH))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .bg(rgb(palette.background))
                .border_l_1()
                .border_color(rgb(palette.border))
                .child(
                    div()
                        .h(px(crate::theme::HEADER_HEIGHT))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .pl(px(14.0))
                        .pr(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(9.0))
                                .child(super::controls::calendar_tile(color, true, feed))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                ),
                        )
                        .child(
                            header_button(
                                "upcoming-more",
                                "icons/ellipsis.svg",
                                "Calendar options",
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                context.listener(move |app, event: &MouseDownEvent, _, context| {
                                    context.stop_propagation();
                                    app.calendar_menu = Some((menu_key.clone(), event.position));
                                    context.notify();
                                }),
                            ),
                        )
                        .child(
                            header_button(
                                "upcoming-new",
                                "icons/plus.svg",
                                "New event in this calendar",
                                false,
                            )
                            .on_click(context.listener(
                                |app, _, window, context| {
                                    app.new_event_in_panel_calendar(window, context)
                                },
                            )),
                        )
                        .child(
                            header_button(
                                "upcoming-pin",
                                "icons/pin.svg",
                                if pinned { "Unpin" } else { "Pin: keep it open" },
                                pinned,
                            )
                            .on_click(context.listener(
                                |app, _, _, context| {
                                    if let Some(panel) = &mut app.upcoming_panel {
                                        panel.pinned = !panel.pinned;
                                    }
                                    context.notify();
                                },
                            )),
                        )
                        .child(
                            header_button(
                                "upcoming-close",
                                "icons/chevrons-left.svg",
                                "Close",
                                false,
                            )
                            .on_click(context.listener(
                                |app, _, window, context| {
                                    app.close_upcoming(context);
                                    app.focus.focus(window, context);
                                },
                            )),
                        ),
                )
                .when_some(note, |panel, note| {
                    panel.child(
                        div()
                            .id("upcoming-note")
                            .debug_selector(|| "upcoming-note".into())
                            .mx(px(14.0))
                            .mb(px(4.0))
                            .text_size(px(11.5))
                            .text_color(rgb(palette.muted))
                            .child(note),
                    )
                })
                .child(
                    div()
                        .id("upcoming-list")
                        .flex_1()
                        .min_h_0()
                        .px(px(14.0))
                        .overflow_y_scroll()
                        .on_scroll(|_, _, context| context.stop_propagation())
                        .child(body),
                ),
        )
    }

    fn upcoming_event_row(
        &self,
        event: &CalendarEvent,
        calendar_color: u32,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let (range, extra) = when_text(event, self.timezone, self.preferences.clock);
        let event_color = crate::theme::tone(event.color);
        let clicked = event.clone();
        let own_color = event_color != calendar_color;
        let bar = |color: u32| div().w(px(3.0)).h(px(34.0)).rounded_full().bg(rgb(color));

        div()
            .id(SharedString::from(format!(
                "upcoming-{}-{}",
                event.event_id,
                event.start.timestamp()
            )))
            .cursor_pointer()
            .flex()
            .gap(px(10.0))
            .px(px(4.0))
            .py(px(6.0))
            .rounded(px(RADIUS_MD))
            .hover(|style| style.bg(rgb(p().hover)))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap(px(3.0))
                    .child(bar(calendar_color))
                    .when(own_color, |bars| bars.child(bar(event_color))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if event.title.is_empty() {
                                "(No title)".to_owned()
                            } else {
                                event.title.clone()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .text_size(px(12.0))
                            .text_color(rgb(palette.muted))
                            .child(range)
                            .when_some(extra, |line, extra| {
                                line.child(div().text_size(px(11.5)).child(extra))
                            }),
                    ),
            )
            .on_click(context.listener(move |app, _, _, context| {
                app.open_upcoming_event(clicked.clone(), context)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;
    use core::prelude::v1::test;

    fn event(start: DateTime<Utc>, end: DateTime<Utc>, all_day: bool) -> CalendarEvent {
        CalendarEvent {
            event_id: "a/b/c".into(),
            calendar_id: "a/b".into(),
            title: "T".into(),
            start,
            end,
            timezone: "UTC".into(),
            all_day,
            description: String::new(),
            location: String::new(),
            color: 0,
            revision: 0,
            read_only: false,
        }
    }

    fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, day, hour, minute, 0).unwrap()
    }

    #[test]
    fn headings_add_the_year_only_for_another_year() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        assert_eq!(
            day_heading(NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), today),
            "Wed Dec 16"
        );
        assert_eq!(
            day_heading(NaiveDate::from_ymd_opt(2027, 5, 6).unwrap(), today),
            "Thu May 6, 2027"
        );
    }

    #[test]
    fn events_group_by_the_local_day_of_their_start() {
        // 18:00 UTC on the 15th is the 16th in Jakarta (UTC+7); 10:00 UTC stays on the 15th.
        let events = [
            event(utc(15, 10, 0), utc(15, 11, 0), false),
            event(utc(15, 18, 0), utc(15, 19, 0), false),
            event(utc(15, 20, 0), utc(15, 21, 0), false),
        ];
        let groups = group_by_day(&events, Tz::Asia__Jakarta);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].1.len(), 1);
        assert_eq!(groups[1].0, NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
        assert_eq!(groups[1].1.len(), 2);
    }

    #[test]
    fn the_time_line_reads_all_day_or_a_range_with_its_length() {
        let all_day = event(utc(16, 0, 0), utc(17, 0, 0), true);
        assert_eq!(
            when_text(&all_day, Tz::UTC, ClockFormat::Hours12),
            ("All-day".into(), None)
        );
        let timed = event(utc(16, 18, 0), utc(16, 18, 30), false);
        assert_eq!(
            when_text(&timed, Tz::UTC, ClockFormat::Hours12),
            ("6 – 6:30 PM".into(), Some("30 min".into()))
        );
        let across = event(utc(16, 11, 0), utc(16, 13, 30), false);
        assert_eq!(
            when_text(&across, Tz::UTC, ClockFormat::Hours12),
            ("11 AM – 1:30 PM".into(), Some("2 h 30 min".into()))
        );
        assert_eq!(
            when_text(&timed, Tz::UTC, ClockFormat::Hours24).0,
            "18:00 – 18:30"
        );
        assert_eq!(duration_text(60), "1 h");
    }

    #[test]
    fn a_failed_read_with_no_events_is_unknown_never_empty() {
        let mut upcoming = UpcomingEvents::default();
        assert_eq!(panel_state(&upcoming), PanelState::Loading);
        upcoming.error = Some("offline".into());
        assert_eq!(panel_state(&upcoming), PanelState::Failed("offline".into()));
        upcoming.error = None;
        upcoming.fetched_at = Some(Utc::now());
        assert_eq!(panel_state(&upcoming), PanelState::Empty);
        upcoming.events = Arc::from(vec![event(utc(16, 1, 0), utc(16, 2, 0), false)]);
        upcoming.stale = true;
        assert_eq!(panel_state(&upcoming), PanelState::Events);
        assert!(panel_note(&upcoming).unwrap().contains("out of date"));
        upcoming.error = Some("offline".into());
        assert!(panel_note(&upcoming).unwrap().contains("offline"));
    }

    #[test]
    fn a_read_only_or_holiday_calendar_reads_as_a_feed() {
        assert!(is_feed("a/x", false));
        assert!(is_feed(
            "a/en.indonesian#holiday@group.v.calendar.google.com",
            true
        ));
        assert!(!is_feed("a/primary", true));
    }
}
