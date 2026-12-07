//! The Calendar app's header and content column: avatar and view dropdown, the column header
//! with the time zone in the gutter corner, the all-day row, then the grid (`timeline.rs`).

use super::modules::AppHeader;
use super::*;
use crate::theme::{CONTROL_HEIGHT, RADIUS_LG, RADIUS_XS};
use crate::widgets::{
    Tone, banner_with, icon, nav_button, raised_ring_shadow, secondary_button,
    secondary_button_with, small_primary_button, tip,
};

/// Most all-day rows the header grows to; more events on a day end in "+N more".
const ALL_DAY_ROWS: usize = 3;
const ALL_DAY_ROW_HEIGHT: f32 = 22.0;
/// The column header: day name and date on one line.
pub(super) const COLUMN_HEADER_HEIGHT: f32 = 30.0;
/// Height a one-line banner takes above the grid (its card and the gap under it).
pub(super) const BANNER_HEIGHT: f32 = 48.0;
/// Height of each further wrapped line of a banner.
const BANNER_LINE_HEIGHT: f32 = 18.0;
/// Width a banner's text never gets: the card's padding, icon and gap plus its margins.
const BANNER_CHROME_WIDTH: f32 = 24.0 + 20.0 + 26.0;
/// Estimated width of one character of banner text (13 px Geist).
const BANNER_CHAR_WIDTH: f32 = 6.8;

/// Height of a banner whose text has `chars` characters in a column `column_width` px wide, with
/// a button of `button_width` px beside the text: the text wraps, so the banner grows by a line
/// each time it overflows.
pub(super) fn banner_height(chars: usize, button_width: f32, column_width: f32) -> f32 {
    let usable = (column_width - BANNER_CHROME_WIDTH - button_width).max(120.0);
    let lines = ((chars as f32 * BANNER_CHAR_WIDTH) / usable)
        .ceil()
        .max(1.0);

    BANNER_HEIGHT + (lines - 1.0) * BANNER_LINE_HEIGHT
}

/// Room kept at the right end of the day header row for the days button (24 px and its margin).
const DAY_COUNT_RESERVE: f32 = 28.0;
const FIRST_SYNC_BOLD: &str = "First sync.";
const FIRST_SYNC_TEXT: &str = "Fetching your calendars from Google. Saved events appear first.";
/// The all-day row's height for none or one event.
const ALL_DAY_MINIMUM: f32 = 28.0;

/// Events listed on a day with `count` all-day events: all of them up to `ALL_DAY_ROWS`, else one
/// row less so the last row can say how many more there are.
fn all_day_shown(count: usize) -> usize {
    if count > ALL_DAY_ROWS {
        ALL_DAY_ROWS - 1
    } else {
        count
    }
}

/// Height of the all-day row for the busiest day: 28 px for none or one event, then one row more
/// per event, at most `ALL_DAY_ROWS`.
fn all_day_height(busiest: usize) -> f32 {
    let rows = busiest.clamp(1, ALL_DAY_ROWS) as f32;

    (rows * ALL_DAY_ROW_HEIGHT + 6.0).max(ALL_DAY_MINIMUM)
}

/// The header title: the full date in the day view, otherwise month and year.
/// "Scrolled 3 days" or "Scrolled 2 weeks" once today has left the displayed dates; `None` while
/// today is on screen. `first` is the first displayed date and `days` how many are shown (the
/// month view passes its 42 cells). The distance is counted from the nearest edge; the month view
/// rounds it up to whole weeks.
fn scrolled_label(view: GridView, today: NaiveDate, first: NaiveDate, days: i64) -> Option<String> {
    let last = first + Duration::days(days - 1);
    if (first..=last).contains(&today) {
        return None;
    }
    let distance = if today < first {
        (first - today).num_days()
    } else {
        (today - last).num_days()
    };
    let (count, unit) = if view == GridView::Month {
        ((distance + 6) / 7, "week")
    } else {
        (distance, "day")
    };

    Some(format!(
        "Scrolled {count} {unit}{} · press T to return to today",
        if count == 1 { "" } else { "s" }
    ))
}

fn title_for(view: GridView, date: NaiveDate) -> String {
    match view {
        GridView::Day => date.format("%A, %-d %B").to_string(),
        // A week is named by its middle day, like its number.
        GridView::Week => (date + Duration::days(3)).format("%B %Y").to_string(),
        GridView::Month => date.format("%B %Y").to_string(),
    }
}

/// "Week 50" beside the title in the day and week views; the month view says how it scrolls. A week is named
/// by its middle day so a Sunday start and a Monday start agree.
fn week_label(view: GridView, date: NaiveDate) -> Option<String> {
    match view {
        GridView::Day => Some(format!("Week {}", date.iso_week().week())),
        GridView::Week => Some(format!(
            "Week {}",
            (date + Duration::days(3)).iso_week().week()
        )),
        GridView::Month => None,
    }
}

impl Shell {
    /// All-day events visible on `date` (the end date of an all-day event is exclusive).
    fn all_day_on<'a>(
        &self,
        events: &'a [CalendarEvent],
        date: NaiveDate,
    ) -> Vec<&'a CalendarEvent> {
        events
            .iter()
            .filter(|event| {
                event.all_day
                    && event.start.with_timezone(&self.timezone).date_naive() <= date
                    && event.end.with_timezone(&self.timezone).date_naive() > date
                    && self.calendar_visible(event)
            })
            .collect()
    }

    /// The signed-in account's initial in a circle at the top bar's start; it opens the accounts
    /// page of Settings.
    fn account_avatar(&self, context: &mut Context<Self>) -> Option<Stateful<Div>> {
        let palette = p();
        let account = self.snapshot.accounts.first()?;
        let letter = account
            .name
            .chars()
            .chain(account.email.chars())
            .find(|letter| letter.is_alphanumeric())
            .map_or('?', |letter| letter.to_ascii_uppercase());
        let background = crate::theme::mix(
            crate::theme::tone(account.color()),
            palette.background,
            0.45,
        );

        Some(
            tip(
                div().id("account-avatar"),
                format!("Signed in as {}", account.email),
            )
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .size(px(26.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(rgb(background))
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(palette.foreground))
            .child(letter.to_string())
            .on_click(
                context.listener(|app, _, window, context| {
                    app.open_settings("accounts", window, context)
                }),
            ),
        )
    }

    /// Avatar and view dropdown, the title with its week number, then Today and the arrows.
    pub(super) fn calendar_header(&self, context: &mut Context<Self>) -> AppHeader {
        let palette = p();
        let view_label = match self.view {
            GridView::Day => "Day",
            GridView::Week => "Week",
            GridView::Month => "Month",
        };
        let view_button = tip(
            secondary_button_with(
                "view-button",
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(view_label)
                    .child(icon("icons/chevron-down.svg", 12.0, palette.muted)),
            ),
            "Change view (D, W, M)",
        )
        .on_click(context.listener(|app, _, _, context| {
            let open = !app.view_menu_open;
            app.close_calendar_layers();
            app.close_zone_and_days();
            app.view_menu_open = open;
            context.notify();
        }));
        let leading = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .children(self.account_avatar(context))
            .child(view_button)
            .into_any_element();
        let today = tip(secondary_button("today", "Today"), "Go to today (T)").on_click(
            context.listener(|app, _, _, context| {
                app.go_today();
                app.horizontal_fraction = 0.0;
                context.notify();
            }),
        );
        let arrows = div()
            .flex()
            .flex_shrink_0()
            .rounded(px(RADIUS_LG))
            .bg(rgb(palette.surface))
            .shadow(raised_ring_shadow())
            .child(
                nav_button("previous", "icons/chevron-left.svg", 14.0)
                    .on_click(context.listener(|app, _, _, context| app.navigate(false, context))),
            )
            .child(
                div()
                    .w(px(1.0))
                    .h(px(CONTROL_HEIGHT))
                    .bg(rgb(palette.border)),
            )
            .child(
                nav_button("next", "icons/chevron-right.svg", 14.0)
                    .on_click(context.listener(|app, _, _, context| app.navigate(true, context))),
            );

        AppHeader {
            leading: Some(leading),
            title: title_for(self.view, self.first_displayed_date()),
            meta: week_label(self.view, self.first_displayed_date()),
            controls: vec![today.into_any_element(), arrows.into_any_element()],
            primary: None,
        }
    }

    /// Accounts are connected and the first download is still running: saved events come first.
    pub(super) fn first_sync_running(&self) -> bool {
        !self.snapshot.accounts.is_empty() && self.snapshot.covered.is_none() && self.syncing
    }

    /// The height the banners above the day header add to the content column.
    pub(super) fn banner_rows_height(&self, column_width: f32) -> f32 {
        let mut height = 0.0;
        if self.snapshot.connectivity().is_offline() {
            let (bold, rest) = self.offline_message();
            height += banner_height(bold.len() + rest.len() + 1, 64.0, column_width);
        }
        if self.first_sync_running() {
            let chars = FIRST_SYNC_BOLD.len() + FIRST_SYNC_TEXT.len() + 1;
            height += banner_height(chars, 0.0, column_width);
        }
        if let Some((bold, rest)) = self.reconnect_message() {
            height += banner_height(bold.len() + rest.len() + 1, 96.0, column_width);
        }

        height
    }

    /// The offline banner's bold lead and its sentence.
    fn offline_message(&self) -> (String, String) {
        let saved = self.last_sync_clock().map_or_else(String::new, |clock| {
            format!(" Showing saved events from {clock}.")
        });

        (
            "You're offline.".to_owned(),
            format!("{saved} Changes will not save until you are back online.")
                .trim()
                .to_owned(),
        )
    }

    /// The reconnect banner's bold lead and its sentence; `None` when no account needs Google.
    fn reconnect_message(&self) -> Option<(String, String)> {
        let accounts = self.accounts_needing_reconnect();
        if accounts.is_empty() {
            return None;
        }
        let names = accounts
            .iter()
            .map(|account| account.email.clone())
            .collect::<Vec<_>>()
            .join(", ");

        Some((
            format!("Reconnect Google for {names}."),
            "Showing the last saved events.".to_owned(),
        ))
    }

    /// Whether the displayed days of a day or week view hold no visible event, once the range is
    /// downloaded and the accounts answered.
    pub(super) fn displayed_days_are_empty(&self) -> bool {
        if self.view == GridView::Month
            || self.snapshot.accounts.is_empty()
            || self.snapshot.covered.is_none()
            || self.syncing
        {
            return false;
        }
        let (first, after_last) = self.displayed_dates();

        !self.events().iter().any(|event| {
            let start = event.start.with_timezone(&self.timezone).date_naive();
            let end = event.end.with_timezone(&self.timezone).date_naive();

            self.calendar_visible(event) && start < after_last && end >= first
        })
    }

    /// Centred hint over an empty week: what to do next, with a New event button.
    fn empty_week_hint(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let noun = if self.view == GridView::Day {
            "day"
        } else {
            "week"
        };

        div()
            .id("empty-week")
            .debug_selector(|| "empty-week".into())
            .absolute()
            .top(px(COLUMN_HEADER_HEIGHT + 120.0))
            .left(px(self.gutter_width()))
            .right_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(format!("Nothing scheduled this {noun}")),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(palette.muted))
                    .child("Drag on the grid or press N to add an event."),
            )
            .child(div().mt(px(8.0)).child(
                crate::widgets::primary_button("empty-new-event", "New event").on_click(
                    context.listener(|app, _, window, context| app.new_event(window, context)),
                ),
            ))
    }

    /// "HH:MM" of the last successful sync in the window's zone, or `None` before any.
    pub(super) fn last_sync_clock(&self) -> Option<String> {
        self.snapshot
            .connectivity()
            .last_successful_sync
            .map(|time| {
                self.preferences
                    .clock
                    .time(&time.with_timezone(&self.timezone))
            })
    }

    /// Google cannot be reached: the cached events stay, with a Retry that syncs at once.
    fn offline_banner(&self, context: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.snapshot.connectivity().is_offline() {
            return None;
        }
        let (bold, rest) = self.offline_message();

        Some(
            div()
                .id("offline-banner")
                .debug_selector(|| "offline-banner".into())
                .mx(px(12.0))
                .mb(px(8.0))
                .flex_shrink_0()
                .child(
                    banner_with(
                        Tone::Warning,
                        "icons/triangle-alert.svg",
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(bold))
                            .child(rest),
                    )
                    .child(
                        small_primary_button("offline-retry", "Retry").on_click(context.listener(
                            |app, _, _, context| {
                                app.handle.retry_sync();
                                context.notify();
                            },
                        )),
                    ),
                ),
        )
    }

    /// An info banner for the first sync; the grid below stays usable.
    fn first_sync_banner(&self) -> Option<Stateful<Div>> {
        self.first_sync_running().then(|| {
            div()
                .id("first-sync-banner")
                .debug_selector(|| "first-sync-banner".into())
                .mx(px(12.0))
                .mb(px(8.0))
                .flex_shrink_0()
                .child(banner_with(
                    Tone::Info,
                    "icons/refresh-cw.svg",
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(FIRST_SYNC_BOLD))
                        .child(FIRST_SYNC_TEXT),
                ))
        })
    }

    /// Names the accounts that need Google again; the cached events below stay readable.
    fn reconnect_banner(&self, context: &mut Context<Self>) -> Option<Div> {
        let (bold, rest) = self.reconnect_message()?;
        let account_id = self
            .accounts_needing_reconnect()
            .first()?
            .account_id
            .clone();

        Some(
            div().mx(px(12.0)).mb(px(8.0)).flex_shrink_0().child(
                banner_with(
                    Tone::Warning,
                    "icons/triangle-alert.svg",
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(bold))
                        .child(rest),
                )
                .child(
                    small_primary_button("reconnect-google", "Reconnect")
                        .debug_selector(|| "reconnect-google".into())
                        .on_click(context.listener(move |app, _, _, context| {
                            app.reconnect_account(&account_id, context)
                        })),
                ),
            ),
        )
    }

    /// One cell of the column header: "Mon 7" in muted text; today is the name in foreground 600
    /// and the date in a primary chip.
    fn day_column_header(
        &self,
        date: NaiveDate,
        today: bool,
        (index, left, width): (i64, f32, f32),
        reserve_right: bool,
    ) -> Div {
        let palette = p();

        div()
            .absolute()
            .top_0()
            .left(px(left))
            .h_full()
            .w(px(width))
            .flex()
            .items_center()
            .justify_center()
            .border_l_1()
            .border_color(rgb(palette.grid_line))
            .text_size(px(13.0))
            .text_color(rgb(if today {
                palette.foreground
            } else {
                palette.muted
            }))
            .when(today, |element| element.font_weight(FontWeight::MEDIUM))
            // The last column keeps its label clear of the days button at the row's end.
            .when(reserve_right, |element| element.pr(px(DAY_COUNT_RESERVE)))
            .child(
                div()
                    .debug_selector(move || format!("day-header-{index}"))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(date.format("%a").to_string())
                    .child(
                        div()
                            .h(px(20.0))
                            .px(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .when(today, |element| {
                                element
                                    .min_w(px(20.0))
                                    .rounded(px(RADIUS_XS + 1.0))
                                    .bg(rgb(palette.today))
                                    .text_color(rgb(palette.on_today))
                            })
                            .child(date.day().to_string()),
                    ),
            )
    }

    pub(super) fn calendar_content(&self, window: &mut Window, context: &mut Context<Self>) -> Div {
        let palette = p();
        let first_date = self.date;
        let notices = self.notices();
        let all_events = self.events();
        let now = Utc::now().with_timezone(&self.timezone);
        let today = now.date_naive();
        // One row per all-day event of the busiest visible day, up to `ALL_DAY_ROWS`.
        let days = self.visible_days();
        let all_day_columns: Vec<Vec<CalendarEvent>> = (0..=days)
            .map(|day| {
                self.all_day_on(&all_events, first_date + Duration::days(day))
                    .into_iter()
                    .cloned()
                    .collect()
            })
            .collect();
        let all_day_height = all_day_height(
            all_day_columns
                .iter()
                .map(Vec::len)
                .max()
                .unwrap_or_default(),
        );
        let day_width = self.day_width(window);

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when_some(self.offline_banner(context), |element, banner| {
                element.child(banner)
            })
            .when_some(self.first_sync_banner(), |element, banner| {
                element.child(banner)
            })
            .when_some(self.reconnect_banner(context), |element, banner| {
                element.child(banner)
            })
            .when(self.view != GridView::Month, |element| {
                element
                    .child(
                        div()
                            .relative()
                            .h(px(COLUMN_HEADER_HEIGHT))
                            .flex_shrink_0()
                            .flex()
                            .border_b_1()
                            .border_color(rgb(palette.border))
                            .child(self.zone_corner(
                                chrono::Offset::fix(now.offset()).local_minus_utc(),
                                context,
                            ))
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .h_full()
                                    .overflow_hidden()
                                    .on_scroll(context.listener(Self::scroll_timeline))
                                    .children((0..=days).map(|day| {
                                        let date = first_date + Duration::days(day);
                                        let left =
                                            (day as f32 - self.horizontal_fraction) * day_width;
                                        // The days button sits over the row's last 28 px.
                                        let strip =
                                            self.content_width(window) - self.gutter_width();
                                        let reserve = left + day_width > strip - DAY_COUNT_RESERVE
                                            && left < strip;

                                        self.day_column_header(
                                            date,
                                            date == today,
                                            (day, left, day_width),
                                            reserve,
                                        )
                                    })),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px((COLUMN_HEADER_HEIGHT - 24.0) / 2.0))
                                    .right(px(4.0))
                                    .child(self.day_count_button(context)),
                            ),
                    )
                    .child(
                        div()
                            .h(px(all_day_height))
                            .flex_shrink_0()
                            .flex()
                            .border_b_1()
                            .border_color(rgb(palette.border))
                            .child(
                                div()
                                    .w(px(self.gutter_width()))
                                    .flex_shrink_0()
                                    .pr(px(10.0))
                                    .text_right()
                                    .text_size(px(11.0))
                                    .line_height(px(ALL_DAY_MINIMUM))
                                    .text_color(rgb(palette.muted))
                                    .child("All-day"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .h_full()
                                    .overflow_hidden()
                                    .on_scroll(context.listener(Self::scroll_timeline))
                                    .children((0..=days).map(|day| {
                                        self.all_day_cell(
                                            &all_day_columns[day as usize],
                                            day,
                                            (day as f32 - self.horizontal_fraction) * day_width,
                                            day_width,
                                            context,
                                        )
                                    })),
                            ),
                    )
                    .child(self.week_grid(window, context))
            })
            .when(self.view == GridView::Month, |element| {
                element.child(self.month_grid(window, context))
            })
            .when(self.day_count_open || self.zone_menu.is_some(), |element| {
                // Under the day header row: the banner (when shown) and the row itself.
                let top = COLUMN_HEADER_HEIGHT
                    + 2.0
                    + self.banner_rows_height(self.content_width(window));

                element
                    .child(self.calendar_layer_backdrop(top, context))
                    .children(self.zone_menu_view(top, context))
                    .when(self.day_count_open, |element| {
                        element.child(self.day_count_popover(top, context))
                    })
            })
            .when(self.displayed_days_are_empty(), |element| {
                element.child(self.empty_week_hint(context))
            })
            .child(self.bottom_stack(&notices, today, days, context))
    }

    /// The pill, the selection bar and the notices share one column at the bottom of the grid, so
    /// they stack instead of overlapping at narrow widths.
    fn bottom_stack(
        &self,
        notices: &[String],
        today: NaiveDate,
        days: i64,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let label = if self.view == GridView::Month {
            scrolled_label(self.view, today, self.month_grid_start(), 42)
        } else {
            scrolled_label(self.view, today, self.first_displayed_date(), days)
        };

        div()
            .id("bottom-stack")
            .absolute()
            .bottom_3()
            .left(px(self.gutter_width() + 12.0))
            .right_3()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .when(!notices.is_empty(), |element| {
                element.child(
                    div()
                        .id("calendar-notices")
                        .debug_selector(|| "calendar-notices".into())
                        .occlude()
                        .self_end()
                        .max_w(px(420.0))
                        .px_3()
                        .py(px(10.0))
                        .rounded(px(crate::theme::RADIUS_LG))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .shadow(crate::widgets::overlay_shadow())
                        .bg(rgb(palette.popover))
                        .text_size(px(12.0))
                        .text_color(rgb(palette.foreground))
                        .children(notices.iter().map(|notice| div().child(notice.clone()))),
                )
            })
            .when(self.selection_count() > 0, |element| {
                element.child(self.selection_bar(context))
            })
            .when_some(label, |element, label| {
                element.child(
                    div()
                        .id("jump-to-today")
                        .debug_selector(|| "jump-to-today".into())
                        .h(px(26.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .rounded(px(RADIUS_LG))
                        .bg(rgb(palette.popover))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .shadow(crate::widgets::overlay_shadow())
                        .text_size(px(12.0))
                        .text_color(rgb(palette.muted))
                        .hover(|style| style.bg(rgb(palette.hover)))
                        .child(label)
                        .on_click(context.listener(|app, _, _, context| {
                            app.go_today();
                            app.horizontal_fraction = 0.0;
                            context.notify();
                        })),
                )
            })
    }

    /// One day's cell of the all-day row: a 20 px pill per event, then "+N more".
    fn all_day_cell(
        &self,
        events: &[CalendarEvent],
        day: i64,
        left: f32,
        width: f32,
        context: &mut Context<Self>,
    ) -> Div {
        let palette = p();
        let shown = all_day_shown(events.len());

        div()
            .absolute()
            .top_0()
            .left(px(left))
            .h_full()
            .w(px(width))
            .overflow_hidden()
            .border_l_1()
            .border_color(rgb(palette.grid_line))
            .px(px(4.0))
            .py(px(3.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(events.iter().take(shown).map(|event| {
                let event = event.clone();
                div()
                    .id(SharedString::from(format!(
                        "all-day-{}-{day}",
                        event.event_id
                    )))
                    .h(px(20.0))
                    .flex_shrink_0()
                    .px(px(7.0))
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .rounded(px(RADIUS_XS))
                    .border_1()
                    .border_color(rgb(crate::theme::event_ring(event.color)))
                    .bg(rgb(crate::theme::event_fill(event.color)))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .child(div().min_w_0().truncate().child(event.title.clone()))
                    .on_click(context.listener(move |app, _, _, context| {
                        app.show_details(event.clone(), context)
                    }))
            }))
            .when(events.len() > ALL_DAY_ROWS, |element| {
                element.child(
                    div()
                        .h(px(18.0))
                        .px(px(7.0))
                        .flex()
                        .items_center()
                        .text_size(px(11.0))
                        .text_color(rgb(palette.muted))
                        .child(format!("+{} more", events.len() - shown)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ALL_DAY_ROWS, GridView, all_day_height, all_day_shown, scrolled_label, title_for,
        week_label,
    };
    use chrono::NaiveDate;
    use core::prelude::v1::test;

    #[test]
    fn the_all_day_row_grows_with_the_busiest_day_and_stops_at_three_rows() {
        assert_eq!(all_day_height(0), 28.0);
        assert_eq!(all_day_height(1), 28.0);
        assert!(all_day_height(2) > all_day_height(1));
        assert_eq!(all_day_height(3), all_day_height(9));
        // A second event is no longer clipped: two rows fit.
        assert!(all_day_height(2) >= 2.0 * 22.0);
    }

    #[test]
    fn the_scroll_hint_appears_only_once_today_has_left_the_displayed_dates() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        // Today (the 9th) is inside the seven shown days: nothing to say.
        assert_eq!(scrolled_label(GridView::Week, day(9), day(7), 7), None);
        assert_eq!(
            scrolled_label(GridView::Week, day(9), day(12), 7).as_deref(),
            Some("Scrolled 3 days · press T to return to today")
        );
        assert_eq!(
            scrolled_label(GridView::Day, day(9), day(8), 1).as_deref(),
            Some("Scrolled 1 day · press T to return to today")
        );
        assert_eq!(
            scrolled_label(GridView::Month, day(9), day(23), 7).as_deref(),
            Some("Scrolled 2 weeks · press T to return to today")
        );
    }

    #[test]
    fn the_month_hint_counts_from_the_six_rows_not_from_the_focus_month() {
        let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        // Today is the 7th of December; the grid starts 30 November and has 42 cells.
        assert_eq!(
            scrolled_label(GridView::Month, day(12, 7), day(11, 30), 42),
            None
        );
        assert_eq!(
            scrolled_label(GridView::Month, day(12, 7), day(12, 21), 42).as_deref(),
            Some("Scrolled 2 weeks · press T to return to today")
        );
        // Today after the last cell: counted from that edge, rounded up to a week.
        assert_eq!(
            scrolled_label(GridView::Month, day(12, 7), day(10, 26), 42).as_deref(),
            Some("Scrolled 1 week · press T to return to today")
        );
    }

    #[test]
    fn a_banner_grows_by_a_line_each_time_its_text_wraps() {
        use super::{BANNER_HEIGHT, banner_height};
        let text = "You're offline. Showing saved events from 09:12. Changes will not save until you are back online.".len();
        assert_eq!(banner_height(text, 64.0, 1600.0), BANNER_HEIGHT);
        assert!(banner_height(text, 64.0, 683.0) > BANNER_HEIGHT);
        assert!(banner_height(text, 64.0, 400.0) > banner_height(text, 64.0, 683.0));
    }

    #[test]
    fn more_than_three_all_day_events_end_in_a_more_row() {
        assert_eq!(all_day_shown(2), 2);
        assert_eq!(all_day_shown(ALL_DAY_ROWS), ALL_DAY_ROWS);
        assert_eq!(all_day_shown(ALL_DAY_ROWS + 4), ALL_DAY_ROWS - 1);
    }

    #[test]
    fn the_header_names_the_month_and_the_iso_week_of_the_displayed_week() {
        let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let sunday = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();

        assert_eq!(title_for(GridView::Week, monday), "December 2026");
        assert_eq!(
            week_label(GridView::Week, monday).as_deref(),
            Some("Week 50")
        );
        // A Sunday-first week agrees with the Monday-first one.
        assert_eq!(
            week_label(GridView::Week, sunday).as_deref(),
            Some("Week 50")
        );
        assert_eq!(title_for(GridView::Day, monday), "Monday, 7 December");
        assert_eq!(
            week_label(GridView::Day, monday).as_deref(),
            Some("Week 50")
        );
        assert_eq!(week_label(GridView::Month, monday).as_deref(), None);
    }
}
