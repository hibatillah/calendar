//! The Working hours settings page and the marker bars it draws beside each week-grid column.

use super::preferences::WorkingDay;
use super::*;
use crate::widgets::{
    field_shell, ghost_button, icon, muted_text, primary_button, setting_group, setting_row, switch,
};
use gpui_kit::component::input::{Input, InputState};

/// Display name and element identifier of each weekday, indexed by days from Monday.
const DAYS: [(&str, &str); 7] = [
    ("Monday", "working-day-monday"),
    ("Tuesday", "working-day-tuesday"),
    ("Wednesday", "working-day-wednesday"),
    ("Thursday", "working-day-thursday"),
    ("Friday", "working-day-friday"),
    ("Saturday", "working-day-saturday"),
    ("Sunday", "working-day-sunday"),
];

pub(super) struct DayForm {
    pub(super) enabled: bool,
    pub(super) start: Entity<InputState>,
    pub(super) end: Entity<InputState>,
}

/// The unsaved page state; it exists only while the page is open.
pub(super) struct WorkingForm {
    pub(super) marker: bool,
    pub(super) days: Vec<DayForm>,
    /// The result of the last Save: `Ok` when stored, otherwise why not.
    pub(super) status: Option<Result<(), String>>,
}

fn clock(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

impl Shell {
    pub(super) fn new_working_form(
        &self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> WorkingForm {
        let hours = self.preferences.working_hours;
        let mut input = |placeholder: &'static str, minute: u32| {
            context.new(|context| {
                let mut state = InputState::new(window, context).placeholder(placeholder);
                state.set_value(clock(minute), window, context);
                state
            })
        };
        WorkingForm {
            marker: hours.enabled,
            days: hours
                .days
                .iter()
                .map(|day| DayForm {
                    enabled: day.enabled,
                    start: input("09:00", day.start_minute),
                    end: input("17:00", day.end_minute),
                })
                .collect(),
            status: None,
        }
    }

    /// Validates the page, then stores and applies it; a failure changes nothing.
    pub(super) fn save_working_hours(&mut self, context: &mut Context<Self>) {
        let Some(form) = &self.working_form else {
            return;
        };
        let text = |input: &Entity<InputState>| input.read(context).value().to_string();
        let mut hours = self.preferences.working_hours;
        hours.enabled = form.marker;
        let mut result = Ok(());
        for (index, day) in form.days.iter().enumerate() {
            match WorkingDay::parse(day.enabled, &text(&day.start), &text(&day.end)) {
                Ok(parsed) => hours.days[index] = parsed,
                Err(reason) if day.enabled => {
                    result = Err(format!("{}: {reason}", DAYS[index].0));
                    break;
                }
                // A day that is off keeps its stored hours when its fields hold nonsense.
                Err(_) => hours.days[index].enabled = false,
            }
        }
        if result.is_ok() {
            self.preferences.working_hours = hours;
            self.preferences.save();
        }
        if let Some(form) = &mut self.working_form {
            form.status = Some(result);
        }
        context.notify();
    }

    /// Minute range of `date` to mark as working time.
    pub(super) fn working_range(&self, date: NaiveDate) -> Option<(u32, u32)> {
        self.preferences.working_hours.working_range(date.weekday())
    }

    /// A 4 px bar at the left edge of each of the eight columns over its working hours.
    /// Columns map to dates, so the first weekday never matters for the weekday of a column.
    pub(super) fn working_marker_layer(
        &self,
        first_date: NaiveDate,
        day_width: f32,
        horizontal_offset: f32,
    ) -> Div {
        let minute_height = HOUR / 60.0;
        let mut layer = div()
            .absolute()
            .left(px(GUTTER))
            .top_0()
            .w(px(day_width * 7.0))
            .h_full()
            .overflow_hidden();
        for column in 0..8 {
            let date = first_date + Duration::days(column);
            if let Some((from, to)) = self.working_range(date) {
                layer = layer.child(
                    div()
                        .absolute()
                        .left(px(column as f32 * day_width - horizontal_offset + 5.0))
                        .top(px(from as f32 * minute_height))
                        .w(px(4.0))
                        .h(px((to - from) as f32 * minute_height))
                        .rounded(px(2.0))
                        .bg(rgb(working_marker_color())),
                );
            }
        }
        layer
    }

    pub(super) fn working_hours_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .mb(px(14.0))
            .child(
                ghost_button("working-back", "General").on_click(context.listener(
                    |app, _, window, context| {
                        app.select_settings_section("general", window, context)
                    },
                )),
            )
            .child(div().text_color(rgb(p().muted)).child("/"))
            .child(
                div()
                    .ml(px(6.0))
                    .text_size(px(17.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Working hours"),
            );
        let Some(form) = &self.working_form else {
            return content.child(header);
        };
        let marker = form.marker;
        let first_day = if self.preferences.sunday_first { 6 } else { 0 };
        let toggle = |id: &'static str, on: bool| {
            div()
                .id(id)
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .child(switch(on))
        };
        let rows = (0..7).map(|offset| {
            let index = (first_day + offset) % 7;
            let day = &form.days[index];
            let enabled = day.enabled;
            let summary = match WorkingDay::parse(
                enabled,
                day.start.read(context).value().as_ref(),
                day.end.read(context).value().as_ref(),
            ) {
                Ok(parsed) if enabled => {
                    let minutes = parsed.end_minute - parsed.start_minute;
                    if minutes % 60 == 0 {
                        format!("{} hours", minutes / 60)
                    } else {
                        format!("{} h {:02} min", minutes / 60, minutes % 60)
                    }
                }
                Ok(_) => "Day off".to_owned(),
                Err(_) if enabled => "Check the times".to_owned(),
                Err(_) => "Day off".to_owned(),
            };

            setting_row(
                DAYS[index].0,
                summary,
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(!enabled, |element| element.opacity(0.5))
                            .child(field_shell(
                                SharedString::from(format!("working-start-{index}")),
                                day.start.read(context).focus_handle(context),
                                Input::new(&day.start).appearance(false),
                                84.0,
                            ))
                            .child(icon("icons/arrow-right.svg", 14.0, p().muted))
                            .child(field_shell(
                                SharedString::from(format!("working-end-{index}")),
                                day.end.read(context).focus_handle(context),
                                Input::new(&day.end).appearance(false),
                                84.0,
                            )),
                    )
                    .child(toggle(DAYS[index].1, enabled).on_click(context.listener(
                        move |app, _, _, context| {
                            if let Some(day) = app
                                .working_form
                                .as_mut()
                                .and_then(|form| form.days.get_mut(index))
                            {
                                day.enabled = !day.enabled;
                            }
                            context.notify();
                        },
                    ))),
            )
        });
        content
            .child(header)
            .child(setting_group(
                "Working hours marker",
                None,
                [setting_row(
                    "Mark working hours",
                    "Mark your working hours in the week view",
                    toggle("working-marker", marker).on_click(context.listener(
                        |app, _, _, context| {
                            if let Some(form) = &mut app.working_form {
                                form.marker = !form.marker;
                            }
                            context.notify();
                        },
                    )),
                )],
            ))
            .child(setting_group("Weekly schedule", None, rows))
            .child(muted_text(
                "The same schedule repeats every week. It only marks the calendar; it does not affect notifications or invitations.",
            ))
            .when_some(form.status.clone(), |element, status| {
                element.child(div().mt_3().child(match status {
                    Ok(()) => note("Saved.", p().muted),
                    Err(reason) => note(reason, p().destructive),
                }))
            })
            .child(
                div().mt_3().child(
                    primary_button("save-working-hours", "Save")
                        .w(px(80.0))
                        .on_click(
                            context.listener(|app, _, _, context| app.save_working_hours(context)),
                        ),
                ),
            )
    }
}
