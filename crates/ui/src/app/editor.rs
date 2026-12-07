//! The create and edit form. It keeps its draft in the running process until Google accepts it.

use super::*;
use crate::service::snapshot::CalendarView;
use crate::widgets::{disabled_because, flat_field, primary_button};
use brief_calendar::resolve_local;
use gpui_kit::component::input::InputState;
use writes::Action;

pub(super) struct Editor {
    /// The event as read; for a create, the draft (its `event_id` is replaced on every attempt).
    pub base: CalendarEvent,
    pub create: bool,
    pub(super) calendar_key: String,
    all_day: bool,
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

    /// The New button: the next full hour today.
    pub(super) fn new_event(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let now = Utc::now().with_timezone(&self.timezone);
        let minute = ((now.hour() + 1) * 60).min(22 * 60);
        match self.draft(now.date_naive(), minute, 60) {
            Ok(draft) => self.open_editor(draft, true, window, context),
            Err(reason) => {
                self.write_notice = Some(reason);
                context.notify();
            }
        }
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
        let start = event.start.with_timezone(&self.timezone);
        let last = if event.all_day {
            event.end.with_timezone(&self.timezone) - Duration::days(1)
        } else {
            event.end.with_timezone(&self.timezone)
        };
        let input = |placeholder: &'static str,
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
            title: input("Event title", event.title.clone(), window, context),
            date: input(
                "YYYY-MM-DD",
                start.format("%Y-%m-%d").to_string(),
                window,
                context,
            ),
            start: input("09:00", start.format("%H:%M").to_string(), window, context),
            end: input("10:00", last.format("%H:%M").to_string(), window, context),
            end_date: input(
                "YYYY-MM-DD",
                last.format("%Y-%m-%d").to_string(),
                window,
                context,
            ),
            location: input("Add location", event.location.clone(), window, context),
            description: input(
                "Add description",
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

    fn form_event(&self, editor: &Editor, context: &App) -> Result<CalendarEvent, String> {
        let text = |input: &Entity<InputState>| input.read(context).value().to_string();
        let date: NaiveDate = text(&editor.date)
            .trim()
            .parse()
            .map_err(|_| "Use YYYY-MM-DD for the date.")?;
        let end_date: NaiveDate = text(&editor.end_date)
            .trim()
            .parse()
            .map_err(|_| "Use YYYY-MM-DD for the end date.")?;
        let minutes = |value: String| -> Result<u32, String> {
            let time = chrono::NaiveTime::parse_from_str(value.trim(), "%H:%M")
                .map_err(|_| "Use HH:MM for the time.")?;
            Ok(time.hour() * 60 + time.minute())
        };
        let mut event = editor.base.clone();
        if editor.all_day {
            // The form shows the last day; Google wants the exclusive end.
            event.start = resolve_local(date, 0, self.timezone)?;
            event.end = resolve_local(end_date.max(date) + Duration::days(1), 0, self.timezone)?;
        } else {
            event.start = resolve_local(date, minutes(text(&editor.start))?, self.timezone)?;
            event.end = resolve_local(end_date, minutes(text(&editor.end))?, self.timezone)?;
        }
        event.all_day = editor.all_day;
        event.title = text(&editor.title).trim().to_owned();
        event.location = text(&editor.location);
        event.description = text(&editor.description);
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
        let text = |input: &Entity<InputState>| input.read(context).value().to_string();
        let moment = |date: &Entity<InputState>, time: &Entity<InputState>| {
            let date: NaiveDate = text(date).trim().parse().ok()?;
            let time = chrono::NaiveTime::parse_from_str(text(time).trim(), "%H:%M").ok()?;

            Some(date.and_time(time))
        };
        let minutes = (moment(&editor.end_date, &editor.end)?
            - moment(&editor.date, &editor.start)?)
        .num_minutes();

        (minutes > 0).then(|| super::upcoming::duration_text(minutes))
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
        let unavailable = |id: &'static str, label: String| {
            disabled_because(
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .rounded(px(crate::theme::RADIUS_SM))
                    .text_size(px(12.5))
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
                .child(flat_field(id, state, false, context))
        };
        let row = || {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .min_h(px(30.0))
                .pl(px(14.0))
                .pr(px(10.0))
        };
        let glyph = |path: &'static str| {
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .child(crate::widgets::icon(path, 14.0, palette.muted))
        };
        let separator = || {
            div()
                .h(px(1.0))
                .mx(px(8.0))
                .my(px(4.0))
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
        let calendar_rows = if editor.create {
            calendars.len() as f32
        } else {
            0.0
        };
        let wanted = 400.0 + 32.0 * reminder_rows + 28.0 * calendar_rows;
        let height = wanted.min(viewport.1 - form_place::TOP_INSET - 12.0);
        let card = (form_place::FORM_WIDTH, height);
        let (left, top) = self.form_position(card, viewport);
        self.form_origin.set((left, top));
        let dragging = self.form_drag.is_some();

        div()
            .id("event-popover")
            .debug_selector(|| "event-popover".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(card.0))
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
                    .text_size(px(12.5))
                    .when(dragging, |card| {
                        // While the header is held the pointer is followed everywhere: the card
                        // itself hides the window's own handlers from the pointer.
                        let this = context.entity();
                        card.child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, window, _| {
                                    let moving = this.clone();
                                    window.on_mouse_event(
                                        move |event: &MouseMoveEvent, phase, _, context| {
                                            if phase == DispatchPhase::Capture {
                                                moving.update(context, |app, context| {
                                                    app.drag_form(event.position, context)
                                                });
                                            }
                                        },
                                    );
                                    let dropping = this.clone();
                                    window.on_mouse_event(
                                        move |event: &MouseUpEvent, phase, window, context| {
                                            if phase == DispatchPhase::Capture {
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
                    })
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
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(palette.muted))
                                    .child(if editor.create {
                                        "New event"
                                    } else {
                                        "Edit event"
                                    }),
                            )
                            .child(nav_button("close-editor", "icons/x.svg", 15.0).on_click(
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
                            .px(px(8.0))
                            .pb(px(6.0))
                            .child(flat_field("editor-title", &editor.title, true, context)),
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
                                            .child(chip("editor-start", &editor.start, 62.0))
                                            .child(div().text_color(rgb(palette.muted)).child("→"))
                                            .child(chip("editor-end", &editor.end, 62.0))
                                            .when_some(duration.clone(), |element, duration| {
                                                element.child(
                                                    div()
                                                        .id("editor-duration")
                                                        .debug_selector(|| "editor-duration".into())
                                                        .text_size(px(12.0))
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
                                    .child(glyph("icons/calendar.svg"))
                                    .child(chip("editor-date", &editor.date, 92.0))
                                    .child(div().text_color(rgb(palette.muted)).child("→"))
                                    .child(chip("editor-end-date", &editor.end_date, 92.0)),
                            )
                            .child(
                                row()
                                    .pl(px(36.0))
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .id("all-day")
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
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
                                            .on_click(context.listener(|app, _, _, context| {
                                                if let Some(editor) = &mut app.editor {
                                                    editor.all_day = !editor.all_day;
                                                }
                                                context.notify();
                                            })),
                                    )
                                    .child(unavailable(
                                        "editor-zone",
                                        format!(
                                            "{} · {}",
                                            timeline::gmt_label(
                                                chrono::Offset::fix(
                                                    Utc::now()
                                                        .with_timezone(&self.timezone)
                                                        .offset()
                                                )
                                                .local_minus_utc()
                                            ),
                                            self.timezone
                                                .name()
                                                .rsplit('/')
                                                .next()
                                                .unwrap_or_default()
                                                .replace('_', " ")
                                        ),
                                    ))
                                    .child(unavailable("editor-repeat", "Repeat".into())),
                            )
                            .child(separator())
                            .child(row().child(glyph("icons/map-pin.svg")).child(
                                div().flex_1().child(flat_field(
                                    "editor-location",
                                    &editor.location,
                                    false,
                                    context,
                                )),
                            ))
                            .child(row().child(glyph("icons/text-align-start.svg")).child(
                                div().flex_1().child(flat_field(
                                    "editor-notes",
                                    &editor.description,
                                    false,
                                    context,
                                )),
                            ))
                            .child(separator())
                            .child(
                                row()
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
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(calendar_email),
                                    )
                                    .when(!editor.create, |element| {
                                        element.child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(rgb(palette.muted))
                                                .child(calendar_name),
                                        )
                                    }),
                            )
                            .when(editor.create, |element| {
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
                            .px(px(12.0))
                            .py(px(8.0))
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
}

/// The canvas' `.btn`: the raised fill, a hairline border and a semibold label.
fn footer_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label)
        .bg(rgb(p().hover))
        .border_color(rgb(p().border))
        .font_weight(FontWeight::MEDIUM)
}
