//! Extra time zones: the chips in the gutter corner, the dropdown under a chip (change, rename,
//! remove, add) and the pure rules that shift the hour labels of the extra gutter columns.
//!
//! The primary zone is the Windows zone and cannot be changed here. The extra zones are kept by
//! the service (`Handle::add_extra_zone` and friends) and arrive in the next snapshot.

use super::preferences::ClockFormat;
use super::*;
use crate::theme::{CONTROL_HEIGHT, RADIUS_MD};
use crate::widgets::{disabled_because, icon, menu, menu_item, tip};
use brief_model::{ExtraZone, MAX_EXTRA_ZONES, default_zone_label};
use chrono::{NaiveTime, TimeZone};
use chrono_tz::TZ_VARIANTS;
use gpui_kit::component::input::InputEvent;

/// Width of the gutter column of each extra zone; the primary zone's column is `GUTTER` wide.
pub(super) const ZONE_COLUMN: f32 = 44.0;
const ZONE_MENU_WIDTH: f32 = 272.0;
/// Rows of the search list.
const ZONE_RESULTS: usize = 7;

/// Which chip the dropdown belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ZoneTarget {
    Primary,
    Extra(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ZoneMode {
    Menu,
    /// A search list that points the chip at another zone.
    Change,
    Rename,
    /// A search list that appends a zone.
    Add,
}

pub(super) struct ZoneMenu {
    pub(super) target: ZoneTarget,
    pub(super) mode: ZoneMode,
    /// The rename field or the search field of the current mode.
    pub(super) input: Option<Entity<InputState>>,
}

/// Minutes that `zone` is ahead of `primary` at noon on `date` (negative when behind).
pub(super) fn zone_shift_minutes(zone: Tz, primary: Tz, date: NaiveDate) -> i32 {
    let offset = |tz: Tz| {
        let noon = date.and_hms_opt(12, 0, 0).unwrap();
        // A gap or repeated noon is rare and one hour of error is harmless for a label.
        tz.from_local_datetime(&noon)
            .earliest()
            .or_else(|| {
                tz.from_local_datetime(&(noon + Duration::hours(1)))
                    .earliest()
            })
            .map_or(0, |time| {
                chrono::Offset::fix(time.offset()).local_minus_utc() / 60
            })
    };

    offset(zone) - offset(primary)
}

/// The label of the gutter row that sits at `hour` o'clock of the primary zone, in another zone
/// `shift_minutes` ahead: `3 PM` or `15:00`, and `3:30 PM` for a half-hour zone.
pub(super) fn shifted_hour_label(clock: ClockFormat, hour: u32, shift_minutes: i32) -> String {
    let total = (hour as i32 * 60 + shift_minutes).rem_euclid(1440) as u32;
    let time = NaiveTime::from_hms_opt(total / 60, total % 60, 0).unwrap();
    if total.is_multiple_of(60) {
        clock.hour(total / 60)
    } else {
        clock.compact(&time)
    }
}

/// "2 h ahead", "7 h behind", "5 h 30 min ahead" or "Same time".
pub(super) fn relative_text(shift_minutes: i32) -> String {
    let (hours, minutes) = (shift_minutes.abs() / 60, shift_minutes.abs() % 60);
    let amount = match (hours, minutes) {
        (0, 0) => return "Same time".into(),
        (hours, 0) => format!("{hours} h"),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    };

    format!(
        "{amount} {}",
        if shift_minutes > 0 { "ahead" } else { "behind" }
    )
}

/// Zones whose name contains every word of `query` (underscores read as spaces), best first: a
/// city that starts with the first word, then the rest in name order. At most `limit`.
pub(super) fn matching_zones(query: &str, listed: &[&str], limit: usize) -> Vec<Tz> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(bool, Tz)> = TZ_VARIANTS
        .iter()
        .filter(|zone| !listed.contains(&zone.name()))
        .filter_map(|zone| {
            let name = zone.name().to_lowercase().replace('_', " ");
            let matches = words.iter().all(|word| name.contains(word));
            let city = name.rsplit('/').next().unwrap_or(&name).to_owned();
            // Offsets such as "gmt+9" are matched through the zone's own label as well.
            (matches && name.contains('/')).then(|| {
                (
                    !words.first().is_some_and(|word| city.starts_with(word)),
                    *zone,
                )
            })
        })
        .collect();
    found.sort_by(|left, right| (left.0, left.1.name()).cmp(&(right.0, right.1.name())));

    found
        .into_iter()
        .take(limit)
        .map(|(_, zone)| zone)
        .collect()
}

impl Shell {
    /// Width of the gutter: the primary zone's column and one narrower column per extra zone.
    pub(super) fn gutter_width(&self) -> f32 {
        GUTTER + ZONE_COLUMN * self.snapshot.extra_zones().len() as f32
    }

    /// The extra zones with how far each is ahead of the primary zone on `date`, in list order.
    pub(super) fn extra_zone_shifts(&self, date: NaiveDate) -> Vec<(ExtraZone, Tz, i32)> {
        self.snapshot
            .extra_zones()
            .iter()
            .filter_map(|extra| {
                let zone: Tz = extra.zone_id.parse().ok()?;

                Some((
                    extra.clone(),
                    zone,
                    zone_shift_minutes(zone, self.timezone, date),
                ))
            })
            .collect()
    }

    pub(super) fn open_zone_menu(&mut self, target: ZoneTarget, context: &mut Context<Self>) {
        self.close_calendar_layers();
        self.zone_menu = Some(ZoneMenu {
            target,
            mode: ZoneMode::Menu,
            input: None,
        });
        context.notify();
    }

    fn set_zone_mode(
        &mut self,
        mode: ZoneMode,
        initial: String,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let input = context.new(|context| {
            let placeholder = if mode == ZoneMode::Rename {
                "Name"
            } else {
                "Search city or time zone"
            };
            let mut state = InputState::new(window, context).placeholder(placeholder);
            state.set_value(initial, window, context);
            state
        });
        context
            .subscribe_in(
                &input,
                window,
                |app, _, event: &InputEvent, window, context| match event {
                    InputEvent::PressEnter { .. } => app.confirm_zone_input(window, context),
                    _ => context.notify(),
                },
            )
            .detach();
        input.focus_handle(context).focus(window, context);
        if let Some(menu) = &mut self.zone_menu {
            menu.mode = mode;
            menu.input = Some(input);
        }
        context.notify();
    }

    fn zone_input_text(&self, context: &App) -> String {
        self.zone_menu
            .as_ref()
            .and_then(|menu| menu.input.as_ref())
            .map(|input| input.read(context).value().to_string())
            .unwrap_or_default()
    }

    /// The listed zone ids, which the search never offers again.
    fn listed_zone_ids(&self) -> Vec<String> {
        self.snapshot
            .extra_zones()
            .iter()
            .map(|extra| extra.zone_id.clone())
            .collect()
    }

    /// Enter in the open field: rename takes the text, a search takes its first result.
    fn confirm_zone_input(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(menu) = &self.zone_menu else {
            return;
        };
        let (mode, target) = (menu.mode, menu.target.clone());
        let text = self.zone_input_text(context);
        match (mode, target) {
            (ZoneMode::Rename, ZoneTarget::Extra(zone_id)) => self.rename_zone(&zone_id, &text),
            _ => {
                let listed = self.listed_zone_ids();
                let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
                if let Some(zone) = matching_zones(&text, &listed, 1).first() {
                    self.pick_zone(zone.name().to_owned());
                }
            }
        }
        self.zone_menu = None;
        self.focus.focus(window, context);
        context.notify();
    }

    fn rename_zone(&mut self, zone_id: &str, label: &str) {
        if let Err(reason) = self.handle.rename_extra_zone(zone_id, label) {
            self.write_notice = Some(reason);
        }
    }

    /// A result of the search list: adds a zone, or points the chip at it.
    pub(super) fn pick_zone(&mut self, zone_id: String) {
        let outcome = match self
            .zone_menu
            .as_ref()
            .map(|menu| (menu.mode, menu.target.clone()))
        {
            Some((ZoneMode::Change, ZoneTarget::Extra(old))) => {
                self.handle.change_extra_zone(&old, &zone_id)
            }
            Some((ZoneMode::Add, _)) => self.handle.add_extra_zone(&zone_id, ""),
            _ => return,
        };
        if let Err(reason) = outcome {
            self.write_notice = Some(reason);
        }
        self.zone_menu = None;
    }

    /// The chips of the gutter corner: the primary zone (GMT offset), one per extra zone and a plus.
    pub(super) fn zone_corner(&self, offset_seconds: i32, context: &mut Context<Self>) -> Div {
        let palette = p();
        let open = self.zone_menu.as_ref().map(|menu| menu.target.clone());
        let chip = |id: SharedString,
                    text: String,
                    target: ZoneTarget,
                    tooltip: String,
                    max_width: f32| {
            let selected = open.as_ref() == Some(&target);
            let selector = id.clone();

            tip(div().id(id), tooltip)
                .debug_selector(move || selector.to_string())
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .cursor_pointer()
                .h(px(20.0))
                .px(px(2.0))
                .flex()
                .items_center()
                .flex_shrink_0()
                // A long label ("GMT+5:30", a renamed zone) never pushes the row wider than its
                // column, so five extra zones fit the gutter at the minimum window size.
                .max_w(px(max_width))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .rounded(px(RADIUS_MD))
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(if selected {
                    palette.foreground
                } else {
                    palette.muted
                }))
                .when(selected, |element| element.bg(rgb(palette.menu_hover)))
                .hover(|style| style.bg(rgb(palette.hover)))
                .child(text)
                .on_click(context.listener(move |app, _, _, context| {
                    if app.zone_menu.as_ref().map(|menu| &menu.target) == Some(&target) {
                        app.zone_menu = None;
                        context.notify();
                    } else {
                        app.open_zone_menu(target.clone(), context);
                    }
                }))
        };
        let extras = self.snapshot.extra_zones();
        let can_add = extras.len() < MAX_EXTRA_ZONES;

        div()
            .w(px(self.gutter_width()))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(1.0))
            .pr(px(2.0))
            .child(chip(
                "zone-chip-primary".into(),
                timeline::gmt_label(offset_seconds),
                ZoneTarget::Primary,
                "Time zone".into(),
                f32::MAX,
            ))
            .children(extras.iter().enumerate().map(|(index, extra)| {
                chip(
                    SharedString::from(format!("zone-chip-{index}")),
                    extra.label.clone(),
                    ZoneTarget::Extra(extra.zone_id.clone()),
                    extra.zone_id.replace('_', " "),
                    ZONE_COLUMN - 2.0,
                )
            }))
            .when(can_add, |element| {
                element.child(
                    tip(div().id("add-time-zone"), "Add time zone")
                        .debug_selector(|| "add-time-zone".into())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, context| {
                            context.stop_propagation()
                        })
                        .cursor_pointer()
                        .size(px(16.0))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_MD))
                        .hover(|style| style.bg(rgb(palette.hover)))
                        .child(icon("icons/plus.svg", 11.0, palette.muted))
                        .on_click(context.listener(|app, _, window, context| {
                            app.open_zone_menu(ZoneTarget::Primary, context);
                            app.set_zone_mode(ZoneMode::Add, String::new(), window, context);
                        })),
                )
            })
    }

    /// The dropdown under a chip. `top` is its distance from the content column's top.
    pub(super) fn zone_menu_view(
        &self,
        top: f32,
        context: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = self.zone_menu.as_ref()?;
        let palette = p();
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let separator = || div().h(px(1.0)).my(px(4.0)).bg(rgb(palette.border));
        let value_row =
            |id: &'static str, label: &'static str, value: String, icon_path: &'static str| {
                menu_item(id, label, None, None)
                    .debug_selector(move || id.into())
                    .child(
                        div()
                            .max_w(px(110.0))
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(rgb(palette.muted))
                            .child(value),
                    )
                    .child(icon(icon_path, 14.0, palette.muted))
            };
        // The swap of the primary zone needs a stored choice the service does not have yet.
        let swap_row = |id: &'static str, label: &'static str, icon_path: &'static str| {
            disabled_because(
                menu_item(id, label, None, None)
                    .debug_selector(move || id.into())
                    .child(icon(icon_path, 14.0, palette.muted)),
                "Not available yet: the primary zone follows Windows",
            )
        };
        let mut card = menu()
            .id("zone-menu")
            .debug_selector(|| "zone-menu".into())
            .absolute()
            .top(px(top))
            .left(px(8.0))
            .w(px(ZONE_MENU_WIDTH))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            });

        match (&state.target, state.mode) {
            (ZoneTarget::Primary, ZoneMode::Menu) => {
                card = card
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .text_size(px(12.0))
                            .text_color(rgb(palette.muted))
                            .child(format!(
                                "{} follows Windows",
                                default_zone_label(self.timezone.name())
                            )),
                    )
                    .child(separator())
                    .child(
                        value_row("zone-add", "Add time zone", String::new(), "icons/plus.svg")
                            .on_click(context.listener(|app, _, window, context| {
                                app.set_zone_mode(ZoneMode::Add, String::new(), window, context)
                            })),
                    )
                    .child(swap_row(
                        "zone-secondary",
                        "Make time zone secondary",
                        "icons/arrow-right.svg",
                    ));
                if self.snapshot.extra_zones().len() >= MAX_EXTRA_ZONES {
                    card = card.child(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .text_size(px(11.0))
                            .text_color(rgb(palette.muted))
                            .child("Remove a time zone before adding another."),
                    );
                }
            }
            (ZoneTarget::Extra(zone_id), ZoneMode::Menu) => {
                let label = self
                    .snapshot
                    .extra_zones()
                    .iter()
                    .find(|extra| &extra.zone_id == zone_id)
                    .map(|extra| extra.label.clone())
                    .unwrap_or_default();
                let (change_id, rename_id, remove_id) =
                    (zone_id.clone(), zone_id.clone(), zone_id.clone());
                card = card
                    .child(
                        value_row(
                            "zone-change",
                            "Change time zone",
                            default_zone_label(zone_id),
                            "icons/globe.svg",
                        )
                        .on_click(context.listener(
                            move |app, _, window, context| {
                                let _ = &change_id;
                                app.set_zone_mode(ZoneMode::Change, String::new(), window, context)
                            },
                        )),
                    )
                    .child(
                        value_row("zone-rename", "Rename", label.clone(), "icons/pencil.svg")
                            .on_click(context.listener(move |app, _, window, context| {
                                let _ = &rename_id;
                                app.set_zone_mode(ZoneMode::Rename, label.clone(), window, context)
                            })),
                    )
                    .child(swap_row(
                        "zone-primary",
                        "Make time zone primary",
                        "icons/arrow-right.svg",
                    ))
                    .child(separator())
                    .child(
                        menu_item("zone-remove", "Remove time zone from list", None, None)
                            .debug_selector(|| "zone-remove".into())
                            .text_color(rgb(palette.destructive))
                            .on_click(context.listener(move |app, _, _, context| {
                                if let Err(reason) = app.handle.remove_extra_zone(&remove_id) {
                                    app.write_notice = Some(reason);
                                }
                                app.zone_menu = None;
                                context.notify();
                            })),
                    );
            }
            (ZoneTarget::Extra(zone_id), ZoneMode::Rename) => {
                if let Some(input) = &state.input {
                    let zone_id = zone_id.clone();
                    card = card
                        .child(
                            div()
                                .px(px(10.0))
                                .pt(px(6.0))
                                .text_size(px(11.0))
                                .text_color(rgb(palette.muted))
                                .child("Name shown in the gutter. Empty restores the city name."),
                        )
                        .child(
                            div()
                                .m(px(6.0))
                                .h(px(CONTROL_HEIGHT + 4.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .rounded(px(RADIUS_MD))
                                .bg(rgb(palette.surface))
                                .border_1()
                                .border_color(rgb(palette.border))
                                .child(Input::new(input).appearance(false)),
                        )
                        .child(div().flex().justify_end().px(px(6.0)).pb(px(4.0)).child(
                            crate::widgets::primary_button("zone-rename-save", "Save").on_click(
                                context.listener(move |app, _, window, context| {
                                    let text = app.zone_input_text(context);
                                    app.rename_zone(&zone_id, &text);
                                    app.zone_menu = None;
                                    app.focus.focus(window, context);
                                    context.notify();
                                }),
                            ),
                        ));
                }
            }
            (_, ZoneMode::Change | ZoneMode::Add) | (ZoneTarget::Primary, ZoneMode::Rename) => {
                let query = self.zone_input_text(context);
                let listed = self.listed_zone_ids();
                let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
                let results = matching_zones(&query, &listed, ZONE_RESULTS);
                if let Some(input) = &state.input {
                    card = card.child(
                        div()
                            .m(px(6.0))
                            .h(px(CONTROL_HEIGHT + 4.0))
                            .px(px(10.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .bg(rgb(palette.surface))
                            .border_1()
                            .border_color(rgb(palette.border))
                            .child(icon("icons/search.svg", 14.0, palette.muted))
                            .child(div().flex_1().child(Input::new(input).appearance(false))),
                    );
                }
                let empty = results.is_empty();
                card = card
                    .children(results.into_iter().map(|zone| {
                        let shift = zone_shift_minutes(zone, self.timezone, today);
                        let zone_id = zone.name().to_owned();
                        let offset = Utc::now().with_timezone(&zone);
                        menu_item(
                            SharedString::from(format!("zone-result-{}", zone.name())),
                            default_zone_label(zone.name()),
                            None,
                            None,
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.5))
                                .text_color(rgb(palette.muted))
                                .child(format!(
                                    "{} · {}",
                                    timeline::gmt_label(
                                        chrono::Offset::fix(offset.offset()).local_minus_utc()
                                    ),
                                    relative_text(shift)
                                )),
                        )
                        .on_click(context.listener(
                            move |app, _, window, context| {
                                app.pick_zone(zone_id.clone());
                                app.focus.focus(window, context);
                                context.notify();
                            },
                        ))
                    }))
                    .when(empty, |element| {
                        element.child(
                            div()
                                .h(px(30.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .text_color(rgb(palette.muted))
                                .child("No time zone matches"),
                        )
                    })
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .text_size(px(11.0))
                            .text_color(rgb(palette.muted))
                            .child("Shown in the left column of day and week views"),
                    );
            }
        }

        Some(card)
    }
}

#[cfg(test)]
mod tests {
    use super::{matching_zones, relative_text, shifted_hour_label, zone_shift_minutes};
    use crate::app::preferences::ClockFormat;
    use chrono::NaiveDate;
    use chrono_tz::Tz;
    use core::prelude::v1::test;

    #[test]
    fn a_zone_is_ahead_or_behind_the_primary_zone() {
        let december = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let jakarta: Tz = "Asia/Jakarta".parse().unwrap();
        let tokyo: Tz = "Asia/Tokyo".parse().unwrap();
        let new_york: Tz = "America/New_York".parse().unwrap();
        let kolkata: Tz = "Asia/Kolkata".parse().unwrap();

        assert_eq!(zone_shift_minutes(tokyo, jakarta, december), 120);
        assert_eq!(zone_shift_minutes(new_york, jakarta, december), -12 * 60);
        assert_eq!(zone_shift_minutes(kolkata, jakarta, december), -90);
        assert_eq!(zone_shift_minutes(jakarta, jakarta, december), 0);
    }

    #[test]
    fn gutter_hours_shift_wrap_and_keep_half_hours() {
        let twelve = ClockFormat::Hours12;
        let twenty_four = ClockFormat::Hours24;

        assert_eq!(shifted_hour_label(twelve, 10, 120), "12 PM");
        assert_eq!(shifted_hour_label(twelve, 23, 120), "1 AM");
        assert_eq!(shifted_hour_label(twenty_four, 1, -120), "23:00");
        assert_eq!(shifted_hour_label(twelve, 9, -90), "7:30 AM");
        assert_eq!(shifted_hour_label(twenty_four, 9, -90), "07:30");
    }

    #[test]
    fn the_difference_reads_as_hours_ahead_or_behind() {
        assert_eq!(relative_text(120), "2 h ahead");
        assert_eq!(relative_text(-420), "7 h behind");
        assert_eq!(relative_text(330), "5 h 30 min ahead");
        assert_eq!(relative_text(0), "Same time");
    }

    #[test]
    fn the_search_finds_cities_skips_listed_zones_and_puts_prefix_matches_first() {
        let found = matching_zones("tok", &[], 5);
        assert_eq!(found.first().map(|zone| zone.name()), Some("Asia/Tokyo"));
        let found = matching_zones("new york", &[], 5);
        assert_eq!(found[0].name(), "America/New_York");
        let found = matching_zones("new york", &["America/New_York"], 5);
        assert!(found.iter().all(|zone| zone.name() != "America/New_York"));
        assert!(matching_zones("zzzz", &[], 5).is_empty());
        assert_eq!(matching_zones("", &[], 3).len(), 3);
    }
}
