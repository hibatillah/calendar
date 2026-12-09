//! The Working hours settings page and the marker bars it draws beside each week-grid column.

use super::preferences::WorkingDay;
use super::*;
use crate::theme::{CONTROL_HEIGHT, RADIUS_LG};
use crate::widgets::{icon, setting_group, setting_row, switch};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, Size};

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

/// Which time field of a day was edited.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Start,
    End,
}

/// The unsaved page state; it exists only while the page is open.
pub(super) struct WorkingForm {
    pub(super) marker: bool,
    pub(super) days: Vec<DayForm>,
    /// The result of the last save: `Ok` when stored, otherwise why not (shown under the schedule).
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
        let mut days = Vec::with_capacity(hours.days.len());
        for (index, day) in hours.days.iter().enumerate() {
            let mut input = |placeholder: &'static str, minute: u32, edge: Edge| {
                let input = context.new(|context| {
                    let mut state = InputState::new(window, context).placeholder(placeholder);
                    state.set_value(clock(minute), window, context);
                    state
                });
                // Leaving a field saves the day; a time that does not read goes back.
                context
                    .subscribe_in(
                        &input,
                        window,
                        move |_, _, event: &InputEvent, window, context| {
                            // Focus has moved on by the time the deferred call runs, so a hop
                            // from the start to the end of the same day is not a departure.
                            if matches!(event, InputEvent::Blur) {
                                context.defer_in(window, move |app, window, context| {
                                    app.blur_working_day(index, edge, window, context)
                                });
                            }
                        },
                    )
                    .detach();
                input
            };
            days.push(DayForm {
                enabled: day.enabled,
                start: input("09:00", day.start_minute, Edge::Start),
                end: input("17:00", day.end_minute, Edge::End),
            });
        }

        WorkingForm {
            marker: hours.enabled,
            days,
            status: None,
        }
    }

    /// A time field of day `index` lost the focus. While the other field of the pair has it the
    /// day is not checked yet. Otherwise the pair is saved when it reads; when it does not, the
    /// field that was edited goes back to the stored time (both when the pair still does not read)
    /// and the page says why.
    pub(super) fn blur_working_day(
        &mut self,
        index: usize,
        edge: Edge,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let Some(day) = self
            .working_form
            .as_ref()
            .and_then(|form| form.days.get(index))
        else {
            return;
        };
        let (start, end, enabled) = (day.start.clone(), day.end.clone(), day.enabled);
        if start.focus_handle(context).is_focused(window)
            || end.focus_handle(context).is_focused(window)
        {
            return;
        }
        let text =
            |input: &Entity<InputState>, context: &App| input.read(context).value().to_string();
        let Err(reason) = WorkingDay::parse(enabled, &text(&start, context), &text(&end, context))
        else {
            return self.save_working_hours(context);
        };
        let stored = self.preferences.working_hours.days[index];
        let (edited, edited_minute, other, other_minute) = match edge {
            Edge::Start => (&start, stored.start_minute, &end, stored.end_minute),
            Edge::End => (&end, stored.end_minute, &start, stored.start_minute),
        };
        let revert = |input: &Entity<InputState>,
                      minute: u32,
                      window: &mut Window,
                      context: &mut Context<Self>| {
            input.update(context, |state, context| {
                state.set_value(clock(minute), window, context)
            });
        };
        revert(edited, edited_minute, window, context);
        if WorkingDay::parse(enabled, &text(&start, context), &text(&end, context)).is_err() {
            revert(other, other_minute, window, context);
        }
        if let Some(form) = &mut self.working_form {
            form.status = Some(Err(format!("{}: {reason}", DAYS[index].0)));
        }
        context.notify();
    }

    /// Stores the page's pending edits when there is a form (before it is dropped).
    pub(super) fn commit_working_hours(&mut self, context: &mut Context<Self>) {
        if self.working_form.is_some() {
            self.save_working_hours(context);
        }
    }

    /// Stores and applies the page from a validated copy: a day whose fields do not read keeps its
    /// stored hours (and takes only its switch), so one bad field never blocks another change.
    /// The first such day is named in the status.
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
                Err(reason) => {
                    hours.days[index].enabled = day.enabled;
                    if day.enabled && result.is_ok() {
                        result = Err(format!("{}: {reason}", DAYS[index].0));
                    }
                }
            }
        }
        if hours != self.preferences.working_hours {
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

    pub(super) fn working_hours_section(
        &self,
        content: Stateful<Div>,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(form) = &self.working_form else {
            return content;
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
                            .child(time_field(
                                SharedString::from(format!("working-start-{index}")),
                                &day.start,
                                context,
                            ))
                            .child(icon("icons/arrow-right.svg", 14.0, p().muted))
                            .child(time_field(
                                SharedString::from(format!("working-end-{index}")),
                                &day.end,
                                context,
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
                            app.save_working_hours(context);
                        },
                    ))),
            )
        });
        content
            .child(setting_group(
                "Marker",
                None,
                [setting_row(
                    "Mark working hours",
                    "Mark your working hours in the week view",
                    toggle("working-marker", marker).on_click(context.listener(
                        |app, _, _, context| {
                            if let Some(form) = &mut app.working_form {
                                form.marker = !form.marker;
                            }
                            app.save_working_hours(context);
                        },
                    )),
                )],
            ))
            .child(setting_group("Weekly schedule", None, rows))
            .when_some(form.status.clone().and_then(Result::err), |element, reason| {
                element.child(
                    div()
                        .id("working-hours-error")
                        .debug_selector(|| "working-hours-error".into())
                        .mb(px(16.0))
                        .child(note(reason, p().destructive)),
                )
            })
            .child(crate::widgets::settings_alert(
                "working-hours-alert",
                "Weekly schedule",
                "The same schedule repeats every week and is saved as you change it. It only marks the calendar; it does not affect notifications or invitations.",
            ))
    }
}

/// A time field of the schedule: 28 px like the other settings controls, 13 px text.
fn time_field(id: SharedString, input: &Entity<InputState>, context: &App) -> Stateful<Div> {
    let palette = p();

    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .track_focus(&input.read(context).focus_handle(context))
        .w(px(72.0))
        .h(px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .text_size(px(13.0))
        .focus(|style| style.border_color(rgb(palette.accent)))
        // A custom input size draws its text at 0.875 of the size and pads it 8 px.
        .child(
            div().w_full().child(
                Input::new(input)
                    .appearance(false)
                    .with_size(Size::Size(px(13.0 / 0.875))),
            ),
        )
}
