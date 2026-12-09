//! The tray flyout (left click on the tray icon): a compact Windows 11-style card with a header
//! (the date, refresh, Settings and Open Brief), all-day strips, a highlight for the running or
//! next event, then Later today and Tomorrow, or an empty state. It is the shell in `agenda_only`
//! mode, shown in its own small window that closes when it loses focus.
//!
//! Every block has a fixed height, so the window's height is known from the data alone
//! (`AgendaData::height`): the window opens at that height and is never resized after it is shown
//! unless the data changes (`platform::fit_flyout` corrects a difference of more than 1 px).

use super::preferences::ClockFormat;
use super::*;
use crate::widgets::{icon, primary_button_with, secondary_button_with, tip};
use chrono::{DateTime, TimeZone};

/// Events listed per day in the flyout before "+N more".
const MAX_ROWS: usize = 5;
/// All-day events drawn as strips; the rest count into "+N more".
const MAX_STRIPS: usize = 3;

/// The surface's 1 px border on both sides.
const BORDER: f32 = 2.0;
const HEADER_HEIGHT: f32 = 44.0;
/// The highlight card: 10 px padding, a 16 px line, 4 px, a 19 px title and a 1 px border.
const CARD_HEIGHT: f32 = 61.0;
/// A running event adds 8 px and a 3 px progress bar.
const CARD_PROGRESS: f32 = 11.0;
const CARD_GAP: f32 = 6.0;
const STRIP_HEIGHT: f32 = 26.0;
const STRIP_GAP: f32 = 6.0;
const GROUP_LABEL_HEIGHT: f32 = 24.0;
const ROW_HEIGHT: f32 = 28.0;
const MORE_HEIGHT: f32 = 20.0;
/// Space between Later today and Tomorrow, in place of a hairline.
const GROUP_GAP: f32 = 4.0;
const LIST_BOTTOM: f32 = 6.0;
/// The empty block: 14 px above, the 34 px icon, 10 px, a 19 px title, 4 px, a 17 px line, 16 px.
const EMPTY_HEIGHT: f32 = 14.0 + 34.0 + 10.0 + 19.0 + 4.0 + 17.0 + 16.0;
/// A 12 px gap and a 26 px button under the empty block's line.
const EMPTY_ACTION_HEIGHT: f32 = 12.0 + BUTTON_HEIGHT;
const BUTTON_HEIGHT: f32 = 26.0;
/// Side padding of the highlight card and the strips.
const SIDE: f32 = 10.0;
/// Left padding of the header and the group labels.
const EDGE: f32 = 14.0;
/// Width of the time column of a row.
const TIME_COLUMN: f32 = 40.0;
/// Opacity of the Tomorrow group while there is something to do today.
const TOMORROW_OPACITY: f32 = 0.82;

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

/// The top line of the highlight card: "Now · until 10:30" for a running event, "Next · in 25 min"
/// (the start time when it is a day or more away) otherwise, then the location.
fn featured_detail(
    event: &CalendarEvent,
    running: bool,
    now: DateTime<Utc>,
    zone: &Tz,
    clock: ClockFormat,
) -> String {
    let mut detail = if running {
        format!(
            "Now · until {}",
            clock.compact(&event.end.with_timezone(zone))
        )
    } else {
        let when = starts_in(event, now)
            .unwrap_or_else(|| clock.compact(&event.start.with_timezone(zone)));
        format!("Next · {when}")
    };
    if !event.location.trim().is_empty() {
        detail = format!("{detail} · {}", event.location.trim());
    }

    detail
}

/// The share of a running event that has passed, between 0 and 1.
fn elapsed_share(event: &CalendarEvent, now: DateTime<Utc>) -> f32 {
    let total = (event.end - event.start).num_seconds();
    if total <= 0 {
        return 1.0;
    }

    ((now - event.start).num_seconds() as f32 / total as f32).clamp(0.0, 1.0)
}

/// "30m", "1h" or "1h 30m"; nothing for an all-day event.
fn duration_label(event: &CalendarEvent) -> String {
    if event.all_day {
        return String::new();
    }
    let minutes = (event.end - event.start).num_minutes().max(0);

    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}

/// "You are clear until 07:00 tomorrow." from tomorrow's first timed event, without the time
/// clause when it has none.
fn clear_until_line(tomorrow: &[CalendarEvent], zone: &Tz, clock: ClockFormat) -> String {
    tomorrow.iter().find(|event| !event.all_day).map_or(
        "You are clear until tomorrow.".to_owned(),
        |event| {
            format!(
                "You are clear until {} tomorrow.",
                clock.compact(&event.start.with_timezone(zone))
            )
        },
    )
}

/// What the flyout shows below its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Body {
    /// Before the first snapshot: nothing is known, so nothing is drawn.
    Loading,
    /// No account: Connect Google.
    NotConnected,
    /// Nothing today or tomorrow: "Nothing planned" and New event.
    NothingPlanned,
    /// Nothing left today, tomorrow has events: "Nothing left today" above Tomorrow.
    QuietDay,
    /// Strips, the highlight card and the day groups.
    Busy,
}

/// What the flyout lists, from the visible events: the all-day strips, the highlighted event, then
/// each day's rows without them. Built the same way for the drawn view and for the height the
/// window opens at.
pub(super) struct AgendaData {
    connected: bool,
    all_day: Vec<CalendarEvent>,
    featured: Option<(CalendarEvent, bool)>,
    later: Vec<CalendarEvent>,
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
        connected: bool,
    ) -> Self {
        let (mut today, _) = agenda_day(events, now, zone, include_all_day, 0, usize::MAX);
        let mut all_day: Vec<CalendarEvent> = Vec::new();
        today.retain(|event| {
            if event.all_day {
                all_day.push(event.clone());
            }
            !event.all_day
        });
        let strips_hidden = all_day.len().saturating_sub(MAX_STRIPS);
        all_day.truncate(MAX_STRIPS);
        let featured =
            featured_index(&today, now).map(|(index, running)| (today.remove(index), running));
        let today_hidden = today.len().saturating_sub(MAX_ROWS) + strips_hidden;
        today.truncate(MAX_ROWS);
        let (tomorrow, tomorrow_hidden) =
            agenda_day(events, now, zone, include_all_day, 1, MAX_ROWS);

        Self {
            connected,
            all_day,
            featured,
            later: today,
            today_hidden,
            tomorrow,
            tomorrow_hidden,
        }
    }

    pub(super) fn body(&self, loaded: bool) -> Body {
        let quiet = self.featured.is_none() && self.later.is_empty();
        if !loaded {
            Body::Loading
        } else if !self.connected {
            Body::NotConnected
        } else if quiet && !self.tomorrow.is_empty() {
            Body::QuietDay
        } else if quiet && self.all_day.is_empty() {
            Body::NothingPlanned
        } else {
            Body::Busy
        }
    }

    /// The flyout's height: the sum of its fixed-height blocks. Before the first snapshot the
    /// body is not drawn at all, only the header.
    pub(super) fn height(&self, loaded: bool) -> f32 {
        let group = |rows: &[CalendarEvent], hidden: usize| {
            GROUP_LABEL_HEIGHT
                + rows.len() as f32 * ROW_HEIGHT
                + if hidden > 0 { MORE_HEIGHT } else { 0.0 }
        };
        let body = match self.body(loaded) {
            Body::Loading => 0.0,
            Body::NotConnected | Body::NothingPlanned => EMPTY_HEIGHT + EMPTY_ACTION_HEIGHT,
            body => {
                let strips = self.all_day.len() as f32 * (STRIP_HEIGHT + STRIP_GAP);
                let card = self.featured.as_ref().map_or(0.0, |(_, running)| {
                    CARD_HEIGHT + if *running { CARD_PROGRESS } else { 0.0 } + CARD_GAP
                });
                let quiet = if body == Body::QuietDay {
                    EMPTY_HEIGHT
                } else {
                    0.0
                };
                let later = if self.later.is_empty() {
                    // "+N more" of an all-day overflow still sits under the strips.
                    if self.today_hidden > 0 {
                        MORE_HEIGHT
                    } else {
                        0.0
                    }
                } else {
                    group(&self.later, self.today_hidden)
                };
                let tomorrow = if self.tomorrow.is_empty() {
                    0.0
                } else {
                    let gap = if self.later.is_empty() {
                        0.0
                    } else {
                        GROUP_GAP
                    };
                    gap + group(&self.tomorrow, self.tomorrow_hidden)
                };

                strips + card + quiet + later + tomorrow + LIST_BOTTOM
            }
        };

        (BORDER + HEADER_HEIGHT + body).min(crate::platform::FLYOUT_HEIGHT)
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
        !model.snapshot.accounts.is_empty(),
    );

    data.height(model.snapshot_loaded)
}

/// The label of a day: its name (12 px semibold) and its date muted.
fn group_label(name: &'static str, date: NaiveDate) -> Div {
    let palette = p();

    div()
        .h(px(GROUP_LABEL_HEIGHT))
        .px(px(EDGE))
        .flex()
        .items_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.foreground))
                .child(name),
        )
        .child(
            div()
                .text_color(rgb(palette.muted))
                .child(date.format("%a %-d").to_string()),
        )
}

/// The centred block of an empty state: a 34 px icon circle, a title and one muted line.
fn empty_block(
    icon_path: &'static str,
    title: &'static str,
    line: String,
    action: Option<AnyElement>,
) -> Div {
    let palette = p();

    div()
        .h(px(if action.is_some() {
            EMPTY_HEIGHT + EMPTY_ACTION_HEIGHT
        } else {
            EMPTY_HEIGHT
        }))
        .flex_shrink_0()
        .pt(px(14.0))
        .pb(px(16.0))
        .px(px(24.0))
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .size(px(34.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(palette.surface))
                .border_1()
                .border_color(rgb(palette.border_subtle))
                .child(icon(icon_path, 16.0, palette.muted)),
        )
        .child(
            div()
                .mt(px(10.0))
                .h(px(19.0))
                .text_size(px(14.0))
                .line_height(px(19.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .mt(px(4.0))
                .h(px(17.0))
                .w_full()
                .flex()
                .justify_center()
                .whitespace_nowrap()
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(rgb(palette.muted))
                .child(line),
        )
        .children(action.map(|button| div().mt(px(12.0)).flex_shrink_0().child(button)))
}

/// A 26 px square icon button of the header: a muted 14 px icon, 6 px radius, a tooltip.
fn header_icon_button(
    id: &'static str,
    path: &'static str,
    tooltip: impl Into<SharedString>,
    color: u32,
) -> Stateful<Div> {
    tip(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .size(px(26.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(crate::theme::RADIUS_SM))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(p().hover)))
            .child(icon(path, 14.0, color)),
        tooltip,
    )
}

impl Shell {
    /// One 28 px row: the start time (or "All day") in a fixed column, a dot in the event's colour,
    /// the title and its duration. A click opens the event in Brief.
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
            .mx(px(4.0))
            .px(px(SIDE))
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
                    .text_color(rgb(palette.muted))
                    .child(time),
            )
            .child(
                div()
                    .size(px(7.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(crate::theme::tone(event.color))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .child(event.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(palette.muted))
                    .child(duration_label(event)),
            )
            .on_click(context.listener(move |_, _, window, context| {
                crate::show_event(opened.clone(), context);
                window.remove_window();
            }))
    }

    /// A 26 px strip of an all-day event: the colour mixed into the surface, a dot, the title and
    /// "All day" muted at the right.
    fn flyout_strip(&self, event: &CalendarEvent, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let tone = crate::theme::tone(event.color);
        let opened = event.clone();

        div()
            .id(SharedString::from(format!("agenda-{}", event.event_id)))
            .mx(px(SIDE))
            .mb(px(STRIP_GAP))
            .h(px(STRIP_HEIGHT))
            .px(px(10.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(crate::theme::RADIUS_LG))
            .bg(rgb(crate::theme::mix(tone, palette.popover, 0.14)))
            .text_size(px(12.0))
            .cursor_pointer()
            .child(
                div()
                    .size(px(7.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgb(tone)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(event.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(palette.muted))
                    .child("All day"),
            )
            .on_click(context.listener(move |_, _, window, context| {
                crate::show_event(opened.clone(), context);
                window.remove_window();
            }))
    }

    /// The highlight card of the running or next event: a colour dot with when, the title and,
    /// for a running event, a progress bar.
    fn flyout_featured(
        &self,
        event: &CalendarEvent,
        running: bool,
        now: DateTime<Utc>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let tone = crate::theme::tone(event.color);
        let detail = featured_detail(event, running, now, &self.timezone, self.preferences.clock);
        let opened = event.clone();

        div()
            .id("agenda-next")
            .debug_selector(|| "agenda-next".into())
            .mx(px(SIDE))
            .mb(px(CARD_GAP))
            .h(px(if running {
                CARD_HEIGHT + CARD_PROGRESS
            } else {
                CARD_HEIGHT
            }))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .rounded(px(crate::theme::RADIUS_MD))
            .border_1()
            .border_color(rgb(palette.border_subtle))
            .bg(rgb(crate::theme::mix(
                palette.foreground,
                palette.popover,
                0.045,
            )))
            .cursor_pointer()
            .child(
                div()
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(12.0))
                    .text_color(rgb(palette.muted))
                    .child(
                        div()
                            .size(px(7.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(tone)),
                    )
                    .child(div().min_w_0().truncate().child(detail)),
            )
            .child(
                div()
                    .mt(px(4.0))
                    .h(px(19.0))
                    .truncate()
                    .text_size(px(14.0))
                    .line_height(px(19.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(event.title.clone()),
            )
            .when(running, |card| {
                card.child(
                    div()
                        .id("agenda-progress")
                        .debug_selector(|| "agenda-progress".into())
                        .mt(px(8.0))
                        .h(px(3.0))
                        .w_full()
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(palette.border))
                        .child(
                            div()
                                .h_full()
                                .w(relative(elapsed_share(event, now)))
                                .rounded_full()
                                .bg(rgb(tone)),
                        ),
                )
            })
            .on_click(context.listener(move |_, _, window, context| {
                crate::show_event(opened.clone(), context);
                window.remove_window();
            }))
    }

    /// A day: its label, the rows and "+N more".
    fn flyout_day(
        &self,
        label: &'static str,
        date: NaiveDate,
        events: &[CalendarEvent],
        hidden: usize,
        context: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(group_label(label, date))
            .children(events.iter().map(|event| self.flyout_row(event, context)))
            .when(hidden > 0, |day| day.child(more_line(hidden)))
    }

    /// The date on the left ("Tuesday" 15 px semibold, "8 Dec" muted); on the right a red
    /// "Refresh failed" when the last refresh failed, the refresh and Settings icon buttons and
    /// Open Brief. Before an account exists only Settings is shown.
    fn flyout_header(&self, today: NaiveDate, connected: bool, context: &mut Context<Self>) -> Div {
        let palette = p();
        let failed = connected
            && self
                .snapshot
                .accounts
                .iter()
                .any(|account| account.error.is_some());
        let status = if self.syncing {
            "Syncing…".to_owned()
        } else {
            self.last_sync_clock()
                .map(|clock| format!("Synced {clock}"))
                .unwrap_or_else(|| "Up to date".into())
        };

        div()
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(EDGE))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(today.format("%A").to_string()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(rgb(palette.muted))
                            .child(today.format("%-d %b").to_string()),
                    ),
            )
            .when(failed, |header| {
                header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .text_color(rgb(palette.destructive))
                        .child(
                            div()
                                .size(px(6.0))
                                .rounded_full()
                                .bg(rgb(palette.destructive)),
                        )
                        .child("Refresh failed"),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(2.0))
                    .when(connected, |buttons| {
                        buttons.child(
                            header_icon_button(
                                "agenda-refresh",
                                "icons/refresh-cw.svg",
                                status,
                                if self.syncing {
                                    palette.faint
                                } else {
                                    palette.muted
                                },
                            )
                            .on_click(context.listener(|app, _, _, _| app.handle.sync_now())),
                        )
                    })
                    .child(
                        header_icon_button(
                            "agenda-settings",
                            "icons/settings.svg",
                            "Settings",
                            palette.muted,
                        )
                        .on_click(|_, _, context| crate::open_settings("general", context)),
                    )
                    .when(connected, |buttons| {
                        buttons.child(
                            primary_button_with("agenda-open", "Open Brief")
                                .debug_selector(|| "agenda-open".into())
                                .h(px(BUTTON_HEIGHT))
                                .ml(px(4.0))
                                .px(px(10.0))
                                .rounded(px(crate::theme::RADIUS_SM))
                                .text_size(px(12.0))
                                .on_click(|_, _, context| {
                                    context.activate(true);
                                    crate::open_main(context);
                                }),
                        )
                    }),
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
        let connected = !self.snapshot.accounts.is_empty();
        let data = AgendaData::build(
            &visible,
            now,
            &self.timezone,
            self.preferences.tray_all_day,
            connected,
        );
        // Before the first snapshot nothing is known: no empty states or "not connected" yet.
        let body = data.body(self.snapshot_loaded);
        let clock = self.preferences.clock;
        let tomorrow_date = today + Duration::days(1);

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
            .child(self.flyout_header(today, connected || !self.snapshot_loaded, context))
            .when(body == Body::NotConnected, |element| {
                element.child(empty_block(
                    "icons/link.svg",
                    "Connect Google Calendar",
                    "Sign in once and today's events show up here.".into(),
                    Some(
                        primary_button_with("agenda-connect", "Connect Google")
                            .debug_selector(|| "agenda-connect".into())
                            .h(px(BUTTON_HEIGHT))
                            .px(px(12.0))
                            .rounded(px(crate::theme::RADIUS_SM))
                            .text_size(px(12.0))
                            .on_click(|_, _, context| crate::open_settings("google", context))
                            .into_any_element(),
                    ),
                ))
            })
            .when(body == Body::NothingPlanned, |element| {
                element.child(empty_block(
                    "icons/calendar.svg",
                    "Nothing planned",
                    "No events today or tomorrow.".into(),
                    Some(
                        secondary_button_with(
                            "agenda-new-event",
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(icon("icons/plus.svg", 12.0, palette.foreground))
                                .child("New event"),
                        )
                        .h(px(BUTTON_HEIGHT))
                        .debug_selector(|| "agenda-new-event".into())
                        .px(px(10.0))
                        .rounded(px(crate::theme::RADIUS_SM))
                        .text_size(px(12.0))
                        .on_click(|_, _, context| crate::open_new_event(context))
                        .into_any_element(),
                    ),
                ))
            })
            .when(matches!(body, Body::QuietDay | Body::Busy), |element| {
                element.child(
                    div()
                        .id("agenda-list")
                        .flex_shrink(1.0)
                        .min_h_0()
                        .pb(px(LIST_BOTTOM))
                        .overflow_y_scroll()
                        .children(
                            data.all_day
                                .iter()
                                .map(|event| self.flyout_strip(event, context)),
                        )
                        .when_some(data.featured.as_ref(), |list, (event, running)| {
                            list.child(self.flyout_featured(event, *running, now, context))
                        })
                        .when(body == Body::QuietDay, |list| {
                            list.child(empty_block(
                                "icons/calendar-check.svg",
                                "Nothing left today",
                                clear_until_line(&data.tomorrow, &self.timezone, clock),
                                None,
                            ))
                        })
                        .when(!data.later.is_empty(), |list| {
                            list.child(self.flyout_day(
                                "Later today",
                                today,
                                &data.later,
                                data.today_hidden,
                                context,
                            ))
                        })
                        .when(data.later.is_empty() && data.today_hidden > 0, |list| {
                            list.child(more_line(data.today_hidden))
                        })
                        .when(!data.tomorrow.is_empty(), |list| {
                            list.child(
                                div()
                                    .mt(px(if data.later.is_empty() {
                                        0.0
                                    } else {
                                        GROUP_GAP
                                    }))
                                    .when(body == Body::Busy, |group| {
                                        group.opacity(TOMORROW_OPACITY)
                                    })
                                    .child(self.flyout_day(
                                        "Tomorrow",
                                        tomorrow_date,
                                        &data.tomorrow,
                                        data.tomorrow_hidden,
                                        context,
                                    )),
                            )
                        }),
                )
            })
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

/// "+N more" under a day's rows.
fn more_line(hidden: usize) -> Div {
    div()
        .h(px(MORE_HEIGHT))
        .px(px(EDGE))
        .flex()
        .items_center()
        .text_size(px(11.0))
        .text_color(rgb(p().muted))
        .child(format!("+{hidden} more"))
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

    fn titles(events: &[CalendarEvent]) -> Vec<&str> {
        events.iter().map(|event| event.title.as_str()).collect()
    }

    #[test]
    fn the_data_lists_the_rest_of_each_day_without_strips_or_highlight() {
        let now = at(24, 9);
        let mut events = vec![
            event("Holiday", at(24, 0), 24, true),
            event("Running", at(24, 8), 2, false),
        ];
        for index in 0..7 {
            events.push(event(&format!("E{index}"), at(24, 11 + index), 1, false));
        }
        events.push(event("Gym", at(25, 7), 1, false));

        let data = AgendaData::build(&events, now, &Tz::UTC, true, true);
        assert_eq!(
            data.featured.as_ref().map(|(e, r)| (e.title.as_str(), *r)),
            Some(("Running", true))
        );
        assert_eq!(titles(&data.all_day), ["Holiday"]);
        assert_eq!(
            data.later.len(),
            MAX_ROWS,
            "no all-day event among the rows"
        );
        assert_eq!(data.later[0].title, "E0");
        assert_eq!(data.today_hidden, 7 - MAX_ROWS);
        assert_eq!(titles(&data.tomorrow), ["Gym"]);
        assert_eq!(data.body(true), Body::Busy);

        let without_all_day = AgendaData::build(&events, now, &Tz::UTC, false, true);
        assert!(
            without_all_day.all_day.is_empty(),
            "the tray preference hides them"
        );
    }

    #[test]
    fn the_body_follows_the_data_and_the_height_is_the_sum_of_its_blocks() {
        let now = at(24, 9);
        let head = BORDER + HEADER_HEIGHT;
        let build = |events: &[CalendarEvent], connected| {
            AgendaData::build(events, now, &Tz::UTC, true, connected)
        };

        let empty = build(&[], true);
        assert_eq!(empty.body(true), Body::NothingPlanned);
        assert_eq!(
            empty.height(true),
            head + EMPTY_HEIGHT + EMPTY_ACTION_HEIGHT
        );
        assert_eq!(empty.body(false), Body::Loading);
        assert_eq!(
            empty.height(false),
            head,
            "only the header before the first snapshot"
        );

        let signed_out = build(&[], false);
        assert_eq!(signed_out.body(true), Body::NotConnected);
        assert_eq!(signed_out.height(true), empty.height(true));
        assert_eq!(signed_out.body(false), Body::Loading);

        let tomorrow = [
            event("Gym", at(25, 7), 1, false),
            event("Standup", at(25, 9), 1, false),
        ];
        let quiet = build(&tomorrow, true);
        assert_eq!(quiet.body(true), Body::QuietDay);
        assert_eq!(
            quiet.height(true),
            head + EMPTY_HEIGHT + GROUP_LABEL_HEIGHT + 2.0 * ROW_HEIGHT + LIST_BOTTOM
        );

        let running = [event("Running", at(24, 8), 2, false)];
        assert_eq!(
            build(&running, true).height(true),
            head + CARD_HEIGHT + CARD_PROGRESS + CARD_GAP + LIST_BOTTOM
        );
        let next = [event("Next", at(24, 10), 1, false)];
        assert_eq!(
            build(&next, true).height(true),
            head + CARD_HEIGHT + CARD_GAP + LIST_BOTTOM,
            "no progress bar for the next event"
        );

        let mut busy = vec![
            event("Holiday", at(24, 0), 24, true),
            event("Running", at(24, 8), 2, false),
            event("Lunch", at(24, 12), 1, false),
        ];
        busy.extend(tomorrow.iter().cloned());
        assert_eq!(
            build(&busy, true).height(true),
            head + (STRIP_HEIGHT + STRIP_GAP)
                + (CARD_HEIGHT + CARD_PROGRESS + CARD_GAP)
                + (GROUP_LABEL_HEIGHT + ROW_HEIGHT)
                + GROUP_GAP
                + (GROUP_LABEL_HEIGHT + 2.0 * ROW_HEIGHT)
                + LIST_BOTTOM
        );

        let holiday_only = [event("Holiday", at(24, 0), 24, true)];
        assert_eq!(
            build(&holiday_only, true).body(true),
            Body::Busy,
            "a strip alone is not an empty day"
        );

        let many: Vec<_> = (0..9)
            .map(|index| event(&format!("E{index}"), at(24, 10 + index), 1, false))
            .collect();
        assert!(
            build(&many, true).height(true) <= crate::platform::FLYOUT_HEIGHT,
            "the height is capped and the list scrolls"
        );
    }

    #[test]
    fn the_highlight_line_says_when_and_where() {
        let now = at(24, 9);
        let mut next = event("Next", at(24, 9) + Duration::minutes(25), 1, false);
        next.location = "Room 4".into();
        assert_eq!(
            featured_detail(&next, false, now, &Tz::UTC, ClockFormat::Hours24),
            "Next · in 25 min · Room 4"
        );
        let running = event("Running", at(24, 8), 2, false);
        assert_eq!(
            featured_detail(&running, true, now, &Tz::UTC, ClockFormat::Hours24),
            "Now · until 10:00"
        );
        assert_eq!(
            featured_detail(&running, true, now, &Tz::UTC, ClockFormat::Hours12),
            "Now · until 10 AM"
        );
        let far = event("Far", at(25, 14), 1, false);
        assert_eq!(
            featured_detail(&far, false, now, &Tz::UTC, ClockFormat::Hours24),
            "Next · 14:00",
            "a start a day away has no countdown"
        );
    }

    #[test]
    fn the_progress_bar_shows_the_elapsed_share_of_the_event() {
        let running = event("Running", at(24, 8), 2, false);
        assert_eq!(elapsed_share(&running, at(24, 8)), 0.0);
        assert_eq!(elapsed_share(&running, at(24, 9)), 0.5);
        assert_eq!(elapsed_share(&running, at(24, 10)), 1.0);
        assert_eq!(
            elapsed_share(&running, at(24, 12)),
            1.0,
            "never past the end"
        );
        assert_eq!(
            elapsed_share(&running, at(24, 6)),
            0.0,
            "never before the start"
        );
    }

    #[test]
    fn a_row_shows_its_duration_and_the_empty_line_names_tomorrows_first_start() {
        let mut half = event("Half", at(24, 9), 1, false);
        half.end = half.start + Duration::minutes(30);
        let mut long = event("Long", at(24, 9), 1, false);
        long.end = long.start + Duration::minutes(90);
        assert_eq!(duration_label(&half), "30m");
        assert_eq!(duration_label(&event("Hour", at(24, 9), 1, false)), "1h");
        assert_eq!(duration_label(&long), "1h 30m");
        assert_eq!(duration_label(&event("Day", at(24, 0), 24, true)), "");

        let tomorrow = [
            event("Holiday", at(25, 0), 24, true),
            event("Gym", at(25, 7), 1, false),
        ];
        assert_eq!(
            clear_until_line(&tomorrow, &Tz::UTC, ClockFormat::Hours24),
            "You are clear until 07:00 tomorrow."
        );
        assert_eq!(
            clear_until_line(&tomorrow, &Tz::UTC, ClockFormat::Hours12),
            "You are clear until 7 AM tomorrow."
        );
        assert_eq!(
            clear_until_line(&tomorrow[..1], &Tz::UTC, ClockFormat::Hours24),
            "You are clear until tomorrow.",
            "no timed event, no time clause"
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

    /// The flyout as a window of its content, with `events` for the Work/Personal demo accounts
    /// (or no account at all), and the surface's drawn height next to the computed one.
    fn flyout_in_window(
        context: &mut TestAppContext,
        signed_in: bool,
        events: Vec<CalendarEvent>,
    ) -> (Entity<Shell>, &mut VisualTestContext, f32, f32) {
        context.update(gpui_kit::init);
        let (app, context) = context.add_window_view(|window, context| {
            let model = context.new(|_| Model::default());
            let mut app = Shell::new(
                window,
                context,
                true,
                model,
                Handle::disconnected(),
                Preferences::default(),
            );
            app.demo = true;
            let variant = if signed_in {
                crate::demo::Variant::Healthy
            } else {
                crate::demo::Variant::Empty
            };
            let today = Utc::now().with_timezone(&crate::demo::ZONE).date_naive();
            let mut snapshot = crate::demo::snapshot_for(variant, today, false);
            snapshot.events = events;
            app.snapshot = Arc::new(snapshot);
            app.snapshot_loaded = true;
            app
        });
        context.draw(
            point(px(0.0), px(0.0)),
            size(px(312.0), px(700.0)),
            |_, _| app.clone().into_any_element(),
        );
        let drawn = f32::from(
            context
                .debug_bounds("agenda-surface")
                .expect("the flyout surface")
                .size
                .height,
        );
        let expected = app.read_with(context, |app, _| {
            let data = AgendaData::build(
                &app.snapshot.events,
                Utc::now(),
                &app.timezone,
                app.preferences.tray_all_day,
                !app.snapshot.accounts.is_empty(),
            );
            data.height(true)
        });

        (app, context, drawn, expected)
    }

    fn tomorrow_noon(minutes: i64) -> DateTime<Utc> {
        let today = Utc::now().with_timezone(&Tz::UTC).date_naive();
        start_of_day(today + Duration::days(1), &Tz::UTC) + Duration::minutes(minutes)
    }

    #[gpui::test]
    fn the_drawn_surface_is_as_tall_as_the_computed_height_in_every_state(
        context: &mut TestAppContext,
    ) {
        let now = Utc::now();
        let running = event("Running", now - Duration::minutes(10), 1, false);
        let tomorrow = vec![
            event("Gym", tomorrow_noon(7 * 60), 1, false),
            event("Standup", tomorrow_noon(9 * 60), 1, false),
        ];
        let mut busy = vec![running.clone()];
        busy.extend(tomorrow.iter().cloned());
        let cases: [(&str, bool, Vec<CalendarEvent>); 5] = [
            ("busy", true, busy),
            ("running only", true, vec![running]),
            ("quiet day", true, tomorrow),
            ("nothing planned", true, Vec::new()),
            ("not connected", false, Vec::new()),
        ];

        for (name, signed_in, events) in cases {
            let (_, _, drawn, expected) = flyout_in_window(context, signed_in, events);
            assert!(
                (drawn - expected).abs() <= 0.5,
                "{name}: drawn {drawn} px, computed {expected} px"
            );
        }
    }

    #[gpui::test]
    fn the_header_buttons_and_empty_actions_follow_the_state(context: &mut TestAppContext) {
        let (_, context, _, _) = flyout_in_window(context, false, Vec::new());
        assert!(context.debug_bounds("agenda-settings").is_some());
        assert!(
            context.debug_bounds("agenda-connect").is_some(),
            "Connect Google"
        );
        assert!(
            context.debug_bounds("agenda-refresh").is_none(),
            "no refresh without account"
        );
        assert!(
            context.debug_bounds("agenda-open").is_none(),
            "no Open Brief without account"
        );
        assert!(context.debug_bounds("agenda-new-event").is_none());
    }

    #[gpui::test]
    fn an_empty_day_offers_new_event_and_the_header_keeps_its_buttons(
        context: &mut TestAppContext,
    ) {
        let (_, context, _, _) = flyout_in_window(context, true, Vec::new());
        for id in [
            "agenda-refresh",
            "agenda-settings",
            "agenda-open",
            "agenda-new-event",
        ] {
            assert!(context.debug_bounds(id).is_some(), "{id}");
        }
        assert!(context.debug_bounds("agenda-connect").is_none());
        let refresh = context.debug_bounds("agenda-refresh").unwrap();
        let settings = context.debug_bounds("agenda-settings").unwrap();
        let open = context.debug_bounds("agenda-open").unwrap();
        assert_eq!(f32::from(refresh.size.width), 26.0);
        assert_eq!(f32::from(open.size.height), 26.0);
        assert!(refresh.right() <= settings.left() && settings.right() <= open.left());
    }

    #[gpui::test]
    fn a_busy_day_has_no_footer_and_no_new_event(context: &mut TestAppContext) {
        let running = event("Running", Utc::now() - Duration::minutes(10), 1, false);
        let (_, context, _, _) = flyout_in_window(context, true, vec![running]);
        assert!(context.debug_bounds("agenda-new-event").is_none());
        assert!(context.debug_bounds("agenda-next").is_some());
        assert!(context.debug_bounds("agenda-progress").is_some());
    }
}
