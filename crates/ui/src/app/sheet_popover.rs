//! The floating cards of the event sheet's pickers. A card sits beside the sheet (outside it when
//! there is room), lined up with the row that opened it, and closes on a click outside, on Esc
//! and when something is chosen.

use super::sheet_extras::{Picker, PickerRow, PickerState};
use super::sheet_pick::{CustomRepeat, End, Unit, month_cells};
use super::*;
use crate::theme::{CONTROL_HEIGHT, RADIUS_MD};
use crate::widgets::{disabled_because, icon, menu, menu_item};
use chrono::Weekday;
use gpui_kit::component::input::Input;

/// Width of the location suggestions card.
const LOCATION_CARD_WIDTH: f32 = 260.0;

/// Card width and the tallest it grows, by picker.
fn card_size(kind: Picker) -> (f32, f32) {
    match kind {
        Picker::Date { .. } => (236.0, 280.0),
        Picker::Time { .. } => (150.0, 252.0),
        Picker::Zone => (300.0, 320.0),
        Picker::Repeat => (252.0, 300.0),
        Picker::CustomRepeat => (272.0, 420.0),
        Picker::Conference => (240.0, 200.0),
        Picker::Calendar => (260.0, 380.0),
        Picker::Availability => (150.0, 90.0),
        Picker::Visibility => (200.0, 130.0),
        Picker::Reminders => (210.0, 230.0),
        Picker::Menu => (210.0, 170.0),
    }
}

/// Where a card goes: left of the sheet when there is room, else right of it, else over its
/// edge; its top follows the row, kept inside the window.
pub(super) fn card_origin(
    sheet_left: f32,
    row_y: f32,
    card: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let sheet_right = sheet_left + form_place::FORM_WIDTH;
    let left = if sheet_left - card.0 - 8.0 >= 8.0 {
        sheet_left - card.0 - 8.0
    } else if sheet_right + 8.0 + card.0 <= viewport.0 - 8.0 {
        sheet_right + 8.0
    } else {
        (sheet_right - card.0 - 8.0).max(8.0)
    };
    let top = row_y
        .min(viewport.1 - card.1 - 8.0)
        .max(form_place::TOP_INSET);

    (left, top)
}

impl Shell {
    /// The open picker's card over a backdrop that closes it; `None` while none is open.
    pub(super) fn sheet_popover(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let sheet = self.sheet.as_ref()?;
        let picker = sheet.extras.picker.as_ref()?;
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let (width, tallest) = card_size(picker.kind);
        let (sheet_left, _) = self.form_origin.get();
        let (left, top) = card_origin(sheet_left, picker.y, (width, tallest), viewport);
        let body = match picker.kind {
            Picker::Date { end } => self
                .date_card(sheet, picker, end, context)
                .into_any_element(),
            Picker::CustomRepeat => self.custom_repeat_card(picker, context).into_any_element(),
            kind => self
                .list_card(sheet, picker, kind, tallest, context)
                .into_any_element(),
        };

        Some(
            div()
                .id("sheet-picker-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    context.listener(|app, _, _, context| app.close_picker(context)),
                )
                .on_scroll(|_, _, context| context.stop_propagation())
                .child(
                    menu()
                        .id("sheet-picker")
                        .debug_selector(|| "sheet-picker".into())
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .max_h(px(tallest))
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, context| {
                            context.stop_propagation()
                        })
                        .child(body),
                ),
        )
    }

    /// The places under the location field while it is focused: a card outside the sheet, lined
    /// up with the field. There is no backdrop, so typing and clicking the sheet carry on.
    pub(super) fn location_popover(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let sheet = self.sheet.as_ref()?;
        let places = self.location_places(window, context);
        if places.is_empty() {
            return None;
        }
        let highlighted = sheet
            .location_navigated
            .then(|| sheet.location_index.min(places.len() - 1));
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let size = (LOCATION_CARD_WIDTH, 10.0 + 30.0 * places.len() as f32);
        let (sheet_left, _) = self.form_origin.get();
        let (left, top) = card_origin(sheet_left, sheet.location_y.get() - 6.0, size, viewport);

        Some(
            menu()
                .id("location-suggestions")
                .debug_selector(|| "location-suggestions".into())
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(size.0))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .children(places.into_iter().enumerate().map(|(index, place)| {
                    let chosen = place.clone();

                    menu_item(
                        SharedString::from(format!("location-suggestion-{index}")),
                        place,
                        None,
                        None,
                    )
                    .debug_selector(move || format!("location-suggestion-{index}"))
                    .when(highlighted == Some(index), |row| row.bg(rgb(p().hover)))
                    // On the press, not the click: the same press closes the card as "outside
                    // the location field" first, and a click would find it gone.
                    .on_mouse_down(
                        MouseButton::Left,
                        context.listener(move |app, _, window, context| {
                            app.use_location(chosen.clone(), window, context)
                        }),
                    )
                })),
        )
    }

    fn list_card(
        &self,
        sheet: &EventSheet,
        picker: &PickerState,
        kind: Picker,
        tallest: f32,
        context: &mut Context<Self>,
    ) -> Div {
        let palette = p();
        let rows = self.picker_rows(picker, context);
        let checks = matches!(
            kind,
            Picker::Zone
                | Picker::Repeat
                | Picker::Calendar
                | Picker::Availability
                | Picker::Visibility
                | Picker::Reminders
        );
        let scrolling = matches!(
            kind,
            Picker::Time { .. } | Picker::Zone | Picker::Calendar | Picker::Repeat
        );
        let list = div()
            .id("sheet-picker-list")
            .debug_selector(|| "sheet-picker-list".into())
            .flex()
            .flex_col()
            .max_h(px(tallest - 16.0))
            .when(scrolling, |list| {
                list.overflow_y_scroll().track_scroll(&picker.scroll)
            })
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(index, row)| self.picker_row(row, index, picker, checks, context)),
            );

        div()
            .flex()
            .flex_col()
            .when(kind == Picker::Zone, |card| {
                card.children(picker.input.as_ref().map(|input| {
                    div()
                        .m(px(4.0))
                        .h(px(CONTROL_HEIGHT + 2.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(RADIUS_MD))
                        .bg(rgb(palette.surface))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .child(icon("icons/search.svg", 14.0, palette.muted))
                        .child(div().flex_1().child(Input::new(input).appearance(false)))
                }))
            })
            .child(list)
            .when(kind == Picker::Conference, |card| {
                card.children(picker.input.as_ref().map(|input| {
                    div()
                        .m(px(4.0))
                        .h(px(CONTROL_HEIGHT + 2.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_MD))
                        .bg(rgb(palette.surface))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .child(Input::new(input).appearance(false))
                }))
                .when_some(picker.error.clone(), |card, message| {
                    card.child(
                        div()
                            .id("picker-error")
                            .px(px(8.0))
                            .pb(px(4.0))
                            .text_size(px(11.5))
                            .text_color(rgb(palette.destructive))
                            .child(message),
                    )
                })
            })
            .when(kind == Picker::Calendar, |card| {
                card.child(self.event_color_block(sheet, context))
            })
    }

    fn picker_row(
        &self,
        row: PickerRow,
        index: usize,
        picker: &PickerState,
        checks: bool,
        context: &mut Context<Self>,
    ) -> AnyElement {
        let palette = p();
        if row.heading {
            return if row.label.is_empty() {
                div()
                    .h(px(1.0))
                    .my(px(4.0))
                    .bg(rgb(palette.border))
                    .into_any_element()
            } else {
                div()
                    .px(px(10.0))
                    .pt(px(6.0))
                    .pb(px(2.0))
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .truncate()
                    .child(row.label)
                    .into_any_element()
            };
        }
        let highlighted = picker.navigated && picker.index == index;
        let action = row.action.clone();
        let mut element = menu_item(
            SharedString::from(row.id.clone()),
            row.label.clone(),
            checks.then_some(row.checked),
            None,
        )
        .debug_selector({
            let id = row.id.clone();
            move || id.clone()
        })
        .when(highlighted, |element| element.bg(rgb(palette.menu_hover)))
        .when(row.destructive, |element| {
            element.text_color(rgb(palette.destructive))
        })
        .children(row.detail.clone().map(|detail| {
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(rgb(palette.muted))
                .child(detail)
        }))
        .on_click(
            context
                .listener(move |app, _, window, context| app.pick(action.clone(), window, context)),
        );
        if let Some(reason) = row.off {
            element = disabled_because(element, reason);
        }

        element.into_any_element()
    }

    /// The event's own colour: eleven swatches, for a saved event the user may edit.
    fn event_color_block(&self, sheet: &EventSheet, context: &mut Context<Self>) -> Div {
        let palette = p();
        let editable = !sheet.create && self.can_write(&sheet.base) && sheet.base.revision >= 0;
        let chosen = self
            .snapshot
            .event_color_id(&sheet.base.event_id)
            .map(str::to_owned);

        div()
            .px(px(10.0))
            .pt(px(6.0))
            .pb(px(6.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .border_t_1()
            .border_color(rgb(palette.border))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .child(if editable {
                        "Event color"
                    } else {
                        "Event color: save the event first"
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .when(!editable, |row| row.opacity(0.4))
                    .children(super::colors::palette_colors().map(|color| {
                        let event = sheet.base.clone();
                        let id = color.color_id;
                        let swatch = super::colors::swatch(
                            format!("sheet-color-{id}").into(),
                            color,
                            chosen.as_deref() == Some(id),
                            18.0,
                        );
                        if editable {
                            swatch
                                .on_click(context.listener(move |app, _, _, context| {
                                    app.choose_event_color(&event, Some(id), context)
                                }))
                                .into_any_element()
                        } else {
                            swatch.cursor_default().into_any_element()
                        }
                    })),
            )
    }

    /// The mini month: today in the red chip, the chosen day filled, previous and next month.
    fn date_card(
        &self,
        sheet: &EventSheet,
        picker: &PickerState,
        end: bool,
        context: &mut Context<Self>,
    ) -> Div {
        let palette = p();
        let year = Utc::now().with_timezone(&self.timezone).year();
        let input = if end { &sheet.end_date } else { &sheet.date };
        let chosen = super::form_time::parse_date(&input.read(context).value(), year);
        let today = Utc::now().with_timezone(&self.timezone).date_naive();
        let cells = month_cells(picker.month, self.preferences.sunday_first);
        let heads: Vec<&str> = if self.preferences.sunday_first {
            vec!["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
        } else {
            vec!["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
        };

        div()
            .p(px(4.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.0))
                    .px(px(4.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .child(picker.month.format("%B %Y").to_string()),
                    )
                    .child(
                        crate::widgets::nav_button(
                            "picker-prev-month",
                            "icons/chevron-left.svg",
                            14.0,
                        )
                        .on_click(
                            context
                                .listener(|app, _, _, context| app.move_picker_month(-1, context)),
                        ),
                    )
                    .child(
                        crate::widgets::nav_button(
                            "picker-next-month",
                            "icons/chevron-right.svg",
                            14.0,
                        )
                        .on_click(
                            context
                                .listener(|app, _, _, context| app.move_picker_month(1, context)),
                        ),
                    ),
            )
            .child(div().flex().children(heads.into_iter().map(|head| {
                div()
                    .w(px(32.0))
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(rgb(palette.muted))
                    .child(head)
            })))
            .children(cells.chunks(7).map(|week| {
                div().flex().children(week.iter().map(|day| {
                    let day = *day;
                    let in_month = day.month() == picker.month.month();
                    let is_today = day == today;
                    let is_chosen = Some(day) == chosen;

                    div()
                        .id(SharedString::from(format!("picker-day-{day}")))
                        .debug_selector(move || format!("picker-day-{day}"))
                        .w(px(32.0))
                        .h(px(28.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_MD))
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .text_color(rgb(if is_chosen {
                            palette.on_primary
                        } else if is_today {
                            palette.on_today
                        } else if in_month {
                            palette.foreground
                        } else {
                            palette.faint
                        }))
                        .when(is_chosen, |cell| cell.bg(rgb(palette.primary)))
                        .when(is_today && !is_chosen, |cell| cell.bg(rgb(palette.today)))
                        .when(!is_chosen && !is_today, |cell| {
                            cell.hover(|style| style.bg(rgb(palette.menu_hover)))
                        })
                        .child(day.day().to_string())
                        .on_click(context.listener(move |app, _, window, context| {
                            app.pick_date(end, day, window, context)
                        }))
                }))
            }))
    }

    /// The custom repeat builder: every N units, the weekdays or the monthly rule, and the end.
    fn custom_repeat_card(
        &self,
        picker: &PickerState,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let custom: &CustomRepeat = &picker.custom;
        let stepper =
            |id: &'static str,
             value: u32,
             minus: fn(&mut CustomRepeat),
             plus: fn(&mut CustomRepeat),
             context: &mut Context<Self>| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        crate::widgets::nav_button(id, "icons/minus.svg", 13.0).on_click(
                            context.listener(move |app, _, _, context| {
                                app.edit_custom_repeat(minus, context)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .w(px(30.0))
                            .text_align(TextAlign::Center)
                            .child(value.to_string()),
                    )
                    .child(
                        crate::widgets::nav_button(
                            match id {
                                "custom-every-minus" => "custom-every-plus",
                                _ => "custom-count-plus",
                            },
                            "icons/plus.svg",
                            13.0,
                        )
                        .on_click(context.listener(
                            move |app, _, _, context| app.edit_custom_repeat(plus, context),
                        )),
                    )
            };
        let choice = |id: &'static str,
                      label: &'static str,
                      on: bool,
                      apply: fn(&mut CustomRepeat),
                      context: &mut Context<Self>| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(26.0))
                .px(px(8.0))
                .flex()
                .items_center()
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .text_size(px(12.0))
                .when(on, |element| element.bg(rgb(palette.menu_hover)))
                .when(!on, |element| {
                    element
                        .text_color(rgb(palette.muted))
                        .hover(|style| style.bg(rgb(palette.hover)))
                })
                .child(label)
                .on_click(
                    context
                        .listener(move |app, _, _, context| app.edit_custom_repeat(apply, context)),
                )
        };
        let label = |text: &'static str| {
            div()
                .px(px(6.0))
                .pt(px(6.0))
                .pb(px(2.0))
                .text_size(px(11.0))
                .text_color(rgb(palette.muted))
                .child(text)
        };

        div()
            .id("custom-repeat")
            .debug_selector(|| "custom-repeat".into())
            .p(px(4.0))
            .flex()
            .flex_col()
            .child(label("Repeat every"))
            .child(div().px(px(2.0)).child(stepper(
                "custom-every-minus",
                custom.interval,
                |custom| custom.interval = custom.interval.saturating_sub(1).max(1),
                |custom| custom.interval = (custom.interval + 1).min(99),
                context,
            )))
            .child(
                div()
                    .flex()
                    .child(choice(
                        "custom-unit-day",
                        "Day",
                        custom.unit == Unit::Day,
                        |c| c.unit = Unit::Day,
                        context,
                    ))
                    .child(choice(
                        "custom-unit-week",
                        "Week",
                        custom.unit == Unit::Week,
                        |c| c.unit = Unit::Week,
                        context,
                    ))
                    .child(choice(
                        "custom-unit-month",
                        "Month",
                        custom.unit == Unit::Month,
                        |c| c.unit = Unit::Month,
                        context,
                    ))
                    .child(choice(
                        "custom-unit-year",
                        "Year",
                        custom.unit == Unit::Year,
                        |c| c.unit = Unit::Year,
                        context,
                    )),
            )
            .when(custom.unit == Unit::Week, |card| {
                card.child(label("On")).child(
                    div().flex().children(
                        [
                            (Weekday::Mon, "Mo"),
                            (Weekday::Tue, "Tu"),
                            (Weekday::Wed, "We"),
                            (Weekday::Thu, "Th"),
                            (Weekday::Fri, "Fr"),
                            (Weekday::Sat, "Sa"),
                            (Weekday::Sun, "Su"),
                        ]
                        .into_iter()
                        .map(|(day, text)| {
                            let on = custom.weekdays.contains(&day);
                            div()
                                .id(SharedString::from(format!("custom-day-{text}")))
                                .debug_selector(move || format!("custom-day-{text}"))
                                .size(px(30.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .when(on, |cell| {
                                    cell.bg(rgb(palette.primary))
                                        .text_color(rgb(palette.on_primary))
                                })
                                .when(!on, |cell| {
                                    cell.hover(|style| style.bg(rgb(palette.hover)))
                                        .text_color(rgb(palette.muted))
                                })
                                .child(text)
                                .on_click(context.listener(move |app, _, _, context| {
                                    app.edit_custom_repeat(
                                        |custom| {
                                            let _ = custom;
                                        },
                                        context,
                                    );
                                    app.toggle_custom_weekday(day, context)
                                }))
                        }),
                    ),
                )
            })
            .when(custom.unit == Unit::Month, |card| {
                card.child(label("On"))
                    .child(choice(
                        "custom-month-number",
                        "The same day number",
                        custom.by_day_number,
                        |c| c.by_day_number = true,
                        context,
                    ))
                    .child(choice(
                        "custom-month-weekday",
                        "The same weekday of the month",
                        !custom.by_day_number,
                        |c| c.by_day_number = false,
                        context,
                    ))
            })
            .child(label("Ends"))
            .child(
                div()
                    .flex()
                    .child(choice(
                        "custom-end-never",
                        "Never",
                        custom.end == End::Never,
                        |c| c.end = End::Never,
                        context,
                    ))
                    .child(choice(
                        "custom-end-after",
                        "After",
                        custom.end == End::After,
                        |c| c.end = End::After,
                        context,
                    ))
                    .child(choice(
                        "custom-end-on",
                        "On a day",
                        custom.end == End::On,
                        |c| c.end = End::On,
                        context,
                    )),
            )
            .when(custom.end == End::After, |card| {
                card.child(div().px(px(2.0)).child(stepper(
                    "custom-count-minus",
                    custom.count,
                    |custom| custom.count = custom.count.saturating_sub(1).max(1),
                    |custom| custom.count = (custom.count + 1).min(999),
                    context,
                )))
            })
            .when(custom.end == End::On, |card| {
                card.children(picker.input.as_ref().map(|input| {
                    div()
                        .m(px(4.0))
                        .h(px(CONTROL_HEIGHT + 2.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_MD))
                        .bg(rgb(palette.surface))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .child(Input::new(input).appearance(false))
                }))
            })
            .when_some(picker.error.clone(), |card, message| {
                card.child(
                    div()
                        .id("custom-repeat-error")
                        .debug_selector(|| "custom-repeat-error".into())
                        .px(px(6.0))
                        .pt(px(4.0))
                        .text_size(px(11.5))
                        .text_color(rgb(palette.destructive))
                        .child(message),
                )
            })
            .child(div().flex().justify_end().p(px(4.0)).child(
                crate::widgets::primary_button("custom-repeat-done", "Done").on_click(
                    context.listener(|app, _, _, context| app.apply_custom_repeat(context)),
                ),
            ))
    }
}
