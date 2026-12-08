//! The create and edit form. It keeps its draft in the running process until Google accepts it.

use super::form_time::{date_text, parse_date, parse_time, time_text};
use super::*;
use crate::service::snapshot::CalendarView;
use crate::widgets::{disabled_because, icon, primary_button};
use brief_calendar::resolve_local;
use gpui_kit::component::input::InputState;
use writes::Action;

/// Length of a new event.
const NEW_EVENT_MINUTES: i64 = 30;

pub(super) struct Editor {
    /// The event as read; for a create, the draft (its `event_id` is replaced on every attempt).
    pub base: CalendarEvent,
    pub create: bool,
    pub(super) calendar_key: String,
    all_day: bool,
    /// The event ends on another day than it starts, so the end date is shown and read.
    multi_day: bool,
    /// The calendar list under the calendar row is open.
    calendar_open: bool,
    pub(super) title: Entity<InputState>,
    date: Entity<InputState>,
    start: Entity<InputState>,
    end: Entity<InputState>,
    end_date: Entity<InputState>,
    location: Entity<InputState>,
    description: Entity<InputState>,
    /// Why the last attempt did not finish, or the saving state.
    pub status: Option<String>,
    /// The operation this form is waiting for; the form cannot be saved again meanwhile.
    pub in_flight: Option<String>,
    pub(super) reminders: super::reminders::ReminderForm,
}

fn text_of(input: &Entity<InputState>, context: &App) -> String {
    input.read(context).value().to_string()
}

impl Shell {
    /// A new event in the first writable calendar, or why there is none.
    pub(super) fn draft(
        &self,
        date: NaiveDate,
        minute: u32,
        minutes: i64,
    ) -> Result<CalendarEvent, String> {
        let Some(calendar) = self
            .writable_calendars()
            .find(|calendar| self.snapshot.calendar_extras(&calendar.key).is_default)
            .or_else(|| self.writable_calendars().next())
        else {
            return Err(
                "Connect a Google account with calendar editing access in Settings to create events."
                    .into(),
            );
        };
        let start = resolve_local(date, minute, self.timezone)?;

        Ok(CalendarEvent {
            event_id: uuid::Uuid::new_v4().to_string(),
            calendar_id: calendar.key.clone(),
            title: String::new(),
            start,
            end: start + Duration::minutes(minutes),
            timezone: self.timezone.name().into(),
            all_day: false,
            description: String::new(),
            location: String::new(),
            color: calendar.color,
            revision: -1,
            read_only: false,
        })
    }

    /// Where New event starts: the next half-hour today while today is shown, else 9:00 on the
    /// first shown day.
    pub(super) fn new_event_slot(&self) -> (NaiveDate, u32) {
        let now = Utc::now().with_timezone(&self.timezone);
        let today = now.date_naive();
        if self.date_visible(today) {
            let minute = ((now.hour() * 60 + now.minute()) / 30 + 1) * 30;

            (today, minute.min(24 * 60 - NEW_EVENT_MINUTES as u32))
        } else {
            (self.first_displayed_date(), 9 * 60)
        }
    }

    /// The New button: a 30 minute draft at the next half-hour, shown on the grid.
    pub(super) fn new_event(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let (date, minute) = self.new_event_slot();
        match self.draft(date, minute, NEW_EVENT_MINUTES) {
            Ok(draft) => self.show_draft(draft, window, context),
            Err(reason) => {
                self.write_notice = Some(reason);
                context.notify();
            }
        }
    }

    /// Opens a new draft with its block in view: the day is brought into the shown dates and the
    /// grid scrolls to the block, so the form can sit beside it.
    pub(super) fn show_draft(
        &mut self,
        draft: CalendarEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let start = draft.start.with_timezone(&self.timezone);
        if !self.date_visible(start.date_naive()) {
            self.select_date(start.date_naive());
        }
        if self.view != GridView::Month {
            self.reveal_minute(start.hour() * 60 + start.minute());
        }
        self.open_editor(draft, true, window, context);
    }

    /// Scrolls the grid vertically so the half hour at `minute` is on screen.
    fn reveal_minute(&self, minute: u32) {
        let view_height = f32::from(self.scroll.bounds().size.height);
        if view_height <= 0.0 {
            return;
        }
        let minute_height = self.hour_height() / 60.0;
        let top = minute as f32 * minute_height;
        let bottom = top + NEW_EVENT_MINUTES as f32 * minute_height;
        let offset = self.scroll.offset();
        let scrolled = -f32::from(offset.y);
        if top >= scrolled && bottom <= scrolled + view_height {
            return;
        }
        let farthest = f32::from(self.scroll.max_offset().y);
        let target = (top - view_height / 3.0).clamp(0.0, farthest.abs());
        self.scroll.set_offset(point(offset.x, px(-target)));
    }

    pub(super) fn open_editor(
        &mut self,
        event: CalendarEvent,
        create: bool,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.close_calendar_layers();
        self.calendar_menu = None;
        self.event_anchor.set(None);
        self.form_drag = None;
        self.form_height.set(0.0);
        let clock = self.preferences.clock;
        let year = Utc::now().with_timezone(&self.timezone).year();
        let start = event.start.with_timezone(&self.timezone);
        let last = if event.all_day {
            event.end.with_timezone(&self.timezone) - Duration::days(1)
        } else {
            event.end.with_timezone(&self.timezone)
        };
        let input = |placeholder: SharedString,
                     value: String,
                     window: &mut Window,
                     context: &mut Context<Self>| {
            context.new(|context| {
                let mut state = InputState::new(window, context).placeholder(placeholder);
                state.set_value(value, window, context);
                state
            })
        };
        self.editor = Some(Editor {
            create,
            calendar_key: event.calendar_id.clone(),
            all_day: event.all_day,
            multi_day: start.date_naive() != last.date_naive(),
            calendar_open: false,
            title: input("Event title".into(), event.title.clone(), window, context),
            date: input(
                "Tue Dec 8".into(),
                date_text(start.date_naive(), year),
                window,
                context,
            ),
            start: input(
                time_text(clock, 9 * 60).into(),
                time_text(clock, start.hour() * 60 + start.minute()),
                window,
                context,
            ),
            end: input(
                time_text(clock, 10 * 60).into(),
                time_text(clock, last.hour() * 60 + last.minute()),
                window,
                context,
            ),
            end_date: input(
                "Tue Dec 8".into(),
                date_text(last.date_naive(), year),
                window,
                context,
            ),
            location: input(
                "Add location".into(),
                event.location.clone(),
                window,
                context,
            ),
            description: input(
                "Add description".into(),
                event.description.clone(),
                window,
                context,
            ),
            status: None,
            in_flight: None,
            reminders: super::reminders::ReminderForm::for_event(
                &self.snapshot.event_reminders(&event.event_id),
            ),
            base: event.clone(),
        });
        self.selected = Some(event);
        context.notify();
    }

    pub(super) fn close_editor(&mut self) {
        self.editor = None;
        self.selected = None;
        self.form_drag = None;
    }

    pub(super) fn delete_event(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        let event_id = event.event_id.clone();
        match self.submit(Action::Delete(event), context) {
            Ok(_) => {
                self.multi_selected.retain(|id| *id != event_id);
                self.close_editor()
            }
            Err(reason) => self.write_notice = Some(reason),
        }
        context.notify();
    }

    /// The start and end dates typed in the form. The end date is read only for an event that
    /// spans days or is all-day; otherwise the event ends on its start date.
    fn form_dates(&self, editor: &Editor, context: &App) -> Result<(NaiveDate, NaiveDate), String> {
        let year = Utc::now().with_timezone(&self.timezone).year();
        let date = parse_date(&text_of(&editor.date, context), year)
            .ok_or("Use a date like Tue Dec 8 or YYYY-MM-DD.")?;
        let end_date = if editor.multi_day || editor.all_day {
            parse_date(&text_of(&editor.end_date, context), year)
                .ok_or("Use a date like Tue Dec 8 or YYYY-MM-DD for the end date.")?
        } else {
            date
        };

        Ok((date, end_date))
    }

    fn form_event(&self, editor: &Editor, context: &App) -> Result<CalendarEvent, String> {
        let (date, end_date) = self.form_dates(editor, context)?;
        let minutes = |input: &Entity<InputState>| {
            parse_time(&text_of(input, context))
                .ok_or("Use a time like 9:30 AM or 09:30.".to_owned())
        };
        let mut event = editor.base.clone();
        if editor.all_day {
            // The form shows the last day; Google wants the exclusive end.
            event.start = resolve_local(date, 0, self.timezone)?;
            event.end = resolve_local(end_date.max(date) + Duration::days(1), 0, self.timezone)?;
        } else {
            event.start = resolve_local(date, minutes(&editor.start)?, self.timezone)?;
            event.end = resolve_local(end_date, minutes(&editor.end)?, self.timezone)?;
        }
        event.all_day = editor.all_day;
        event.title = text_of(&editor.title, context).trim().to_owned();
        event.location = text_of(&editor.location, context);
        event.description = text_of(&editor.description, context);
        if editor.create {
            // Every attempt is a new action: a new draft id, so a retry never reuses an old one.
            event.event_id = uuid::Uuid::new_v4().to_string();
            event.calendar_id = editor.calendar_key.clone();
            if let Some(calendar) = self
                .writable_calendars()
                .find(|c| c.key == event.calendar_id)
            {
                event.color = calendar.color;
            }
        }

        Ok(event)
    }

    pub(super) fn save_editor(&mut self, context: &mut Context<Self>) {
        let Some(editor) = &self.editor else {
            return;
        };
        if editor.in_flight.is_some() {
            return;
        }
        let create = editor.create;
        let result = self
            .form_event(editor, context)
            .and_then(|event| {
                let reminders = self.reminders_to_send(
                    &editor.reminders,
                    &editor.base,
                    create,
                    &event.calendar_id,
                )?;

                Ok((event, reminders))
            })
            .and_then(|(event, reminders)| {
                self.submit_with_reminders(
                    if create {
                        Action::Create(event)
                    } else {
                        Action::Update(event)
                    },
                    reminders,
                    context,
                )
            });
        if let Some(editor) = &mut self.editor {
            match result {
                Ok(operation_id) => {
                    editor.in_flight = Some(operation_id);
                    editor.status = Some("Saving…".into());
                }
                Err(reason) => editor.status = Some(reason),
            }
        }
        context.notify();
    }

    /// "30 min" for the times typed in the form, when they parse and the end is later.
    fn form_duration(&self, editor: &Editor, context: &App) -> Option<String> {
        let (date, end_date) = self.form_dates(editor, context).ok()?;
        let moment = |date: NaiveDate, time: &Entity<InputState>| {
            let minutes = parse_time(&text_of(time, context))?;

            Some(date.and_hms_opt(0, 0, 0)? + Duration::minutes(i64::from(minutes)))
        };
        let minutes = (moment(end_date, &editor.end)? - moment(date, &editor.start)?).num_minutes();

        (minutes > 0).then(|| super::upcoming::duration_text(minutes))
    }

    /// Height used to place the card before it has been measured.
    fn form_height_estimate(reminder_rows: f32, calendar_rows: f32) -> f32 {
        310.0 + 30.0 * (reminder_rows + 1.0) + 28.0 * calendar_rows
    }

    pub(super) fn editor_view(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let editor = self.editor.as_ref().unwrap();
        let saving = editor.in_flight.is_some();
        let calendars: Vec<&CalendarView> = self.writable_calendars().collect();
        let palette = p();
        let duration = self.form_duration(editor, context);
        // A feature without a Google write path here: drawn as a muted chip, never pressed.
        let unavailable = |id: &'static str, label: &'static str| {
            disabled_because(
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .rounded(px(crate::theme::RADIUS_SM))
                    .text_color(rgb(palette.muted))
                    .child(label),
                "Not available yet",
            )
        };
        // A typed field of the flat style, `width` px wide.
        let chip = |id: &'static str, state: &Entity<InputState>, width: f32| {
            div()
                .w(px(width))
                .flex_shrink_0()
                .child(editor_field(id, state, false, context))
        };
        let row = || {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_h(px(ROW_HEIGHT))
                .pl(px(12.0))
                .pr(px(10.0))
        };
        let glyph = |path: &'static str| {
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(icon(path, 14.0, palette.muted))
        };
        let separator = || {
            div()
                .h(px(1.0))
                .mx(px(8.0))
                .my(px(3.0))
                .bg(rgb(palette.border))
        };
        let (calendar_name, calendar_email) = self.calendar_parts(&editor.calendar_key);
        let event_color = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .find(|calendar| calendar.key == editor.calendar_key)
            .map(|calendar| calendar.color)
            .unwrap_or(editor.base.color);
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let reminder_rows = self
            .form_reminder_minutes(&editor.reminders, &editor.calendar_key)
            .len()
            .max(1) as f32;
        let can_pick = editor.create && calendars.len() > 1;
        let list_rows = if can_pick && editor.calendar_open {
            calendars.len() as f32
        } else {
            0.0
        };
        let estimate = Self::form_height_estimate(reminder_rows, list_rows);
        let limit = (viewport.1 - form_place::TOP_INSET - 12.0).max(200.0);
        let card = self.form_card(estimate.min(limit));
        let (left, top) = self.form_position(card, viewport);
        self.form_origin.set((left, top));
        let dragging = self.form_drag.is_some();
        let measured = self.form_height.clone();
        let this = context.entity();

        div()
            .id("event-popover")
            .debug_selector(|| "event-popover".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(form_place::FORM_WIDTH))
            .max_h(px((viewport.1 - top - 12.0).max(200.0)))
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .w_full()
                    .max_h(px((viewport.1 - top - 12.0).max(200.0)))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(crate::theme::RADIUS_XL))
                    .bg(rgb(palette.popover))
                    .border_1()
                    .border_color(rgb(palette.border))
                    .shadow(crate::widgets::overlay_shadow())
                    .text_size(px(12.0))
                    .child(
                        // Reports the card's height for placement, and follows a header drag
                        // everywhere in the window: the card hides the window's own handlers
                        // from the pointer, and these are in place before any drag starts, so
                        // moves that arrive before the next frame are not lost.
                        canvas(
                            move |bounds, window, _| {
                                let height = f32::from(bounds.size.height);
                                if (measured.get() - height).abs() > 0.5 {
                                    measured.set(height);
                                    window.refresh();
                                }
                            },
                            move |_, _, window, _| {
                                let moving = this.clone();
                                window.on_mouse_event(
                                    move |event: &MouseMoveEvent, phase, window, context| {
                                        if phase == DispatchPhase::Capture
                                            && moving.read(context).form_drag.is_some()
                                        {
                                            moving.update(context, |app, context| {
                                                app.drag_form(event.position, window, context)
                                            });
                                        }
                                    },
                                );
                                let dropping = this.clone();
                                window.on_mouse_event(
                                    move |event: &MouseUpEvent, phase, window, context| {
                                        if phase == DispatchPhase::Capture
                                            && dropping.read(context).form_drag.is_some()
                                        {
                                            dropping.update(context, |app, context| {
                                                app.drop_form(event.position, window, context)
                                            });
                                        }
                                    },
                                );
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(
                        // The header is the drag handle.
                        div()
                            .id("editor-header")
                            .debug_selector(|| "editor-header".into())
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .h(px(36.0))
                            .pl(px(14.0))
                            .pr(px(8.0))
                            .cursor(if dragging {
                                CursorStyle::ClosedHand
                            } else {
                                CursorStyle::OpenHand
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                context.listener(|app, event: &MouseDownEvent, _, context| {
                                    context.stop_propagation();
                                    app.begin_form_drag(event.position, context)
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(palette.foreground))
                                    .child("Event"),
                            )
                            .child(nav_button("close-editor", "icons/x.svg", 14.0).on_click(
                                context.listener(|app, _, window, context| {
                                    app.close_editor();
                                    app.focus.focus(window, context);
                                    context.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .mx(px(10.0))
                            .mb(px(6.0))
                            .rounded(px(crate::theme::RADIUS_MD))
                            .bg(rgb(palette.hover))
                            .child(editor_field("editor-title", &editor.title, true, context)),
                    )
                    .child(
                        div()
                            .id("editor-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(separator())
                            .child(
                                row()
                                    .child(glyph("icons/clock.svg"))
                                    .when(!editor.all_day, |element| {
                                        element
                                            .child(chip("editor-start", &editor.start, 70.0))
                                            .child(div().text_color(rgb(palette.muted)).child("→"))
                                            .child(chip("editor-end", &editor.end, 70.0))
                                            .when_some(duration.clone(), |element, duration| {
                                                element.child(
                                                    div()
                                                        .id("editor-duration")
                                                        .debug_selector(|| "editor-duration".into())
                                                        .text_color(rgb(palette.muted))
                                                        .child(duration),
                                                )
                                            })
                                    })
                                    .when(editor.all_day, |element| {
                                        element.child(
                                            div().text_color(rgb(palette.muted)).child("All day"),
                                        )
                                    }),
                            )
                            .child(
                                row()
                                    .child(div().w(px(16.0)).flex_shrink_0())
                                    .child(chip("editor-date", &editor.date, 100.0))
                                    .when(editor.multi_day || editor.all_day, |element| {
                                        element
                                            .child(div().text_color(rgb(palette.muted)).child("→"))
                                            .child(chip("editor-end-date", &editor.end_date, 100.0))
                                    }),
                            )
                            .child(
                                row()
                                    .pl(px(34.0))
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .id("all-day")
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .flex()
                                            .items_center()
                                            .rounded(px(crate::theme::RADIUS_SM))
                                            .text_color(rgb(if editor.all_day {
                                                palette.foreground
                                            } else {
                                                palette.muted
                                            }))
                                            .when(editor.all_day, |chip| {
                                                chip.bg(rgb(palette.menu_hover))
                                            })
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(palette.hover)))
                                            .on_mouse_down(MouseButton::Left, |_, _, context| {
                                                context.stop_propagation()
                                            })
                                            .child("All-day")
                                            .on_click(context.listener(
                                                |app, _, window, context| {
                                                    app.toggle_all_day(window, context)
                                                },
                                            )),
                                    )
                                    .child(unavailable("editor-zone", "Time zone"))
                                    .child(unavailable("editor-repeat", "Repeat")),
                            )
                            .child(separator())
                            .child(row().child(glyph("icons/map-pin.svg")).child(
                                div().flex_1().child(editor_field(
                                    "editor-location",
                                    &editor.location,
                                    false,
                                    context,
                                )),
                            ))
                            .child(row().child(glyph("icons/text-align-start.svg")).child(
                                div().flex_1().child(editor_field(
                                    "editor-notes",
                                    &editor.description,
                                    false,
                                    context,
                                )),
                            ))
                            .child(separator())
                            .child(
                                row()
                                    .id("editor-calendar")
                                    .debug_selector(|| "editor-calendar".into())
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_center()
                                            .child(super::controls::calendar_tile(
                                                crate::theme::tone(event_color),
                                                true,
                                                false,
                                            )),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(
                                        if calendar_name.is_empty() {
                                            calendar_email.clone()
                                        } else {
                                            calendar_name.clone()
                                        },
                                    ))
                                    .when(!calendar_name.is_empty(), |element| {
                                        element.child(
                                            div()
                                                .max_w(px(110.0))
                                                .truncate()
                                                .text_color(rgb(palette.muted))
                                                .child(calendar_email.clone()),
                                        )
                                    })
                                    .when(can_pick, |element| {
                                        element
                                            .child(icon(
                                                "icons/chevron-down.svg",
                                                12.0,
                                                palette.muted,
                                            ))
                                            .cursor_pointer()
                                            .rounded(px(crate::theme::RADIUS_SM))
                                            .hover(|style| style.bg(rgb(palette.hover)))
                                            .on_mouse_down(MouseButton::Left, |_, _, context| {
                                                context.stop_propagation()
                                            })
                                            .on_click(context.listener(|app, _, _, context| {
                                                if let Some(editor) = &mut app.editor {
                                                    editor.calendar_open = !editor.calendar_open;
                                                }
                                                context.notify();
                                            }))
                                    }),
                            )
                            .when(can_pick && editor.calendar_open, |element| {
                                element.children(calendars.iter().map(|calendar| {
                                    let key = calendar.key.clone();
                                    let chosen = calendar.key == editor.calendar_key;
                                    div().px(px(6.0)).child(
                                        calendar_toggle(
                                            SharedString::from(format!("pick-{key}")),
                                            calendar.summary.clone().into(),
                                            crate::theme::tone(calendar.color),
                                            chosen,
                                            false,
                                            None,
                                        )
                                        .on_click(
                                            context.listener(move |app, _, _, context| {
                                                if let Some(editor) = &mut app.editor {
                                                    editor.calendar_key = key.clone();
                                                    editor.calendar_open = false;
                                                }
                                                context.notify();
                                            }),
                                        ),
                                    )
                                }))
                            })
                            .child(separator())
                            .child(self.reminders_editor(context))
                            .when(
                                self.snapshot.recurring.contains(&editor.base.event_id),
                                |element| {
                                    element.child(
                                        div()
                                            .px(px(14.0))
                                            .pt(px(6.0))
                                            .child(note(RECURRING_NOTE, palette.muted)),
                                    )
                                },
                            )
                            .when_some(editor.status.clone(), |element, status| {
                                element.child(div().px(px(10.0)).pt(px(6.0)).child(if saving {
                                    div()
                                        .px(px(4.0))
                                        .child(note(status, palette.muted))
                                        .into_any_element()
                                } else {
                                    div()
                                        .id("editor-error")
                                        .debug_selector(|| "editor-error".into())
                                        .child(crate::widgets::banner_with(
                                            crate::widgets::Tone::Danger,
                                            "icons/triangle-alert.svg",
                                            status,
                                        ))
                                        .into_any_element()
                                }))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .when(!editor.create, |element| {
                                let event = editor.base.clone();
                                element.child(
                                    footer_button("delete-event", "Delete")
                                        .text_color(rgb(palette.destructive))
                                        .mr_auto()
                                        .on_click(context.listener(move |app, _, _, context| {
                                            app.request_delete(event.clone(), context)
                                        })),
                                )
                            })
                            .child(footer_button("cancel-editor", "Cancel").ml_auto().on_click(
                                context.listener(|app, _, window, context| {
                                    app.close_editor();
                                    app.focus.focus(window, context);
                                    context.notify();
                                }),
                            ))
                            .child(
                                primary_button(
                                    "save-event",
                                    if saving { "Saving…" } else { "Save" },
                                )
                                .when(saving, |element| element.opacity(0.6))
                                .on_click(
                                    context.listener(|app, _, _, context| app.save_editor(context)),
                                ),
                            ),
                    ),
            )
    }

    /// The All-day chip: turning it on makes the event end on the day it starts until the end
    /// date is changed.
    fn toggle_all_day(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.all_day = !editor.all_day;
        if editor.all_day && !editor.multi_day {
            let start = editor.date.read(context).value().to_string();
            editor.end_date.update(context, |state, context| {
                state.set_value(start, window, context)
            });
        }
        context.notify();
    }
}

/// Height of a row of the form.
const ROW_HEIGHT: f32 = 30.0;

/// A flat text field of the form: 12 px, or the 14.5 px title.
fn editor_field(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    title: bool,
    context: &App,
) -> Stateful<Div> {
    use gpui_kit::component::{Sizable, Size};
    let palette = p();
    let text_size = if title { 14.5 } else { 12.0 };
    // A custom input size draws its text at 0.875 of the size and pads it 8 px.
    let input = gpui_kit::component::input::Input::new(state)
        .appearance(false)
        .with_size(Size::Size(px(text_size / 0.875)));

    div()
        .id(id)
        .track_focus(&state.read(context).focus_handle(context))
        .w_full()
        .h(px(if title { 34.0 } else { 26.0 }))
        .px(px(2.0))
        .flex()
        .items_center()
        .rounded(px(crate::theme::RADIUS_MD))
        .border_1()
        .border_color(transparent_black())
        .text_size(px(text_size))
        .when(title, |element| element.font_weight(FontWeight::MEDIUM))
        .hover(|style| style.bg(rgb(palette.hover)))
        .focus(|style| {
            style
                .bg(rgb(palette.hover))
                .border_color(rgb(palette.accent).opacity(0.6))
        })
        .child(div().w_full().child(input))
}

/// The canvas' `.btn`: the raised fill, a hairline border and a medium label.
fn footer_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label)
        .bg(rgb(p().hover))
        .border_color(rgb(p().border))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
}
