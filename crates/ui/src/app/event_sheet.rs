//! The event sheet: the one card for a new event and for an existing one. It keeps its draft in the
//! running process until Google accepts it. A field reads as plain data until the pointer is over
//! it (1 px border) and shows a lighter fill and the caret once it is focused.

use super::form_time::{date_text, parse_date, parse_time, time_text};
use super::sheet_extras::{self, Picker, SheetExtras, description_parts, saved_description};
use super::*;
use crate::service::snapshot::CalendarView;
use crate::service::snapshot::split_calendar_key;
use crate::widgets::{icon, primary_button, tip};
use brief_calendar::resolve_local;
use brief_model::{Availability, Visibility};
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use writes::Action;

/// Length of a new event.
const NEW_EVENT_MINUTES: i64 = 30;

pub(super) struct EventSheet {
    /// The event as read; for a create, the draft (its `event_id` is replaced on every attempt).
    pub base: CalendarEvent,
    pub create: bool,
    pub(super) calendar_key: String,
    pub(super) all_day: bool,
    /// The event ends on another day than it starts, so the end date is shown and read.
    pub(super) multi_day: bool,
    pub(super) title: Entity<InputState>,
    pub(super) date: Entity<InputState>,
    pub(super) start: Entity<InputState>,
    pub(super) end: Entity<InputState>,
    pub(super) end_date: Entity<InputState>,
    pub(super) location: Entity<InputState>,
    pub(super) description: Entity<TextareaState>,
    /// Guests, the call, links, the repeat and the other fields with their own pickers.
    pub(super) extras: SheetExtras,
    /// Why the last attempt did not finish, or the saving state.
    pub status: Option<String>,
    /// The operation this form is waiting for; the form cannot be saved again meanwhile.
    pub in_flight: Option<String>,
    pub(super) reminders: super::reminders::ReminderForm,
    /// The reminders as opened, to tell whether they changed.
    reminders_opened: Option<Vec<u32>>,
    /// The scroll position of the body between the header and the footer.
    pub(super) body_scroll: ScrollHandle,
    /// Window y of the location row from the last frame; its suggestion card lines up with it.
    pub(super) location_y: std::rc::Rc<std::cell::Cell<f32>>,
    /// The highlighted suggestion of the location card, once the arrow keys moved it.
    pub(super) location_index: usize,
    pub(super) location_navigated: bool,
    /// The wrapped line count of the description for the text it was measured at.
    description_lines: std::cell::RefCell<(String, usize)>,
}

pub(super) fn text_of(input: &Entity<InputState>, context: &App) -> String {
    input.read(context).value().to_string()
}

fn area_text(input: &Entity<TextareaState>, context: &App) -> String {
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
            color: self
                .calendar_color_override(&calendar.key)
                .unwrap_or(calendar.color),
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
        self.open_sheet(draft, true, window, context);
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

    pub(super) fn open_sheet(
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
        let reminders = super::reminders::ReminderForm::for_event(
            &self.snapshot.event_reminders(&event.event_id),
        );
        let (notes, links) = description_parts(&event);
        let extras = SheetExtras::new(self, &event, create, links, window, context);
        let description = context.new(|context| {
            let mut state = TextareaState::new(window, context).placeholder("Add description");
            state.set_value(notes, window, context);
            state
        });
        self.sheet = Some(EventSheet {
            create,
            calendar_key: event.calendar_id.clone(),
            all_day: event.all_day,
            multi_day: start.date_naive() != last.date_naive(),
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
            description,
            extras,
            status: None,
            in_flight: None,
            reminders_opened: reminders.own.clone(),
            reminders,
            body_scroll: ScrollHandle::new(),
            location_y: Default::default(),
            location_index: 0,
            location_navigated: false,
            description_lines: Default::default(),
            base: event.clone(),
        });
        self.form_anim = None;
        self.selected = Some(event.clone());
        if let Some(sheet) = &self.sheet {
            let fields = [
                &sheet.title,
                &sheet.date,
                &sheet.start,
                &sheet.end,
                &sheet.end_date,
                &sheet.location,
                &sheet.extras.guest_input,
            ];
            for field in fields {
                // Enter in a field saves when there is something to save.
                context
                    .subscribe_in(
                        field,
                        window,
                        |app, input, event: &InputEvent, window, context| {
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                // The guest field adds its address; the others save.
                                let guests = app
                                    .sheet
                                    .as_ref()
                                    .is_some_and(|sheet| sheet.extras.guest_input == *input);
                                if guests {
                                    return;
                                }
                                let location = app
                                    .sheet
                                    .as_ref()
                                    .is_some_and(|sheet| sheet.location == *input);
                                if location && app.location_enter(window, context) {
                                    return;
                                }
                                if app.picker_enter(window, context) {
                                    return;
                                }
                                app.close_picker(context);
                                app.save_sheet_if_changed(context);
                            }
                        },
                    )
                    .detach();
            }
        }
        // The guests and places of past events for the suggestions under those fields.
        self.handle.load_suggestions();
        if !create
            && self.snapshot.recurring.contains(&event.event_id)
            && self.snapshot.series_repeat(&event.event_id).is_none()
        {
            self.handle.load_series(&event.event_id);
        }
        context.notify();
    }

    pub(super) fn close_sheet(&mut self) {
        self.sheet = None;
        self.selected = None;
        self.form_drag = None;
        self.form_anim = None;
    }

    /// A selected event with no sheet yet (a click on it, the events panel, a launch option) gets
    /// its sheet: the same card as a new event, filled with the event.
    pub(super) fn ensure_sheet(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if self.sheet.is_none()
            && let Some(event) = self.selected.clone()
        {
            self.open_sheet(event, false, window, context);
        }
    }

    /// A plain click on an event shows it in the sheet; an open sheet (of another event) and the
    /// floating layers give way to it.
    pub(super) fn show_details(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        self.close_calendar_layers();
        self.calendar_menu = None;
        self.sheet = None;
        self.event_anchor.set(None);
        self.selected = Some(event);
        context.notify();
    }

    /// Whether the fields differ from the event as opened (an unreadable field counts).
    fn sheet_fields_changed(&self, sheet: &EventSheet, context: &App) -> bool {
        match self.form_event(sheet, context) {
            Ok(event) => {
                event.title != sheet.base.title
                    || event.location != sheet.base.location
                    || event.description != sheet.base.description
                    || event.start != sheet.base.start
                    || event.end != sheet.base.end
                    || event.all_day != sheet.base.all_day
                    || event.timezone != sheet.base.timezone
            }
            Err(_) => true,
        }
    }

    /// Guests, a call, a repeat, availability, visibility or the zone differ from the event as
    /// opened.
    pub(super) fn extras_changed(&self, sheet: &EventSheet) -> bool {
        let extras = &sheet.extras;

        extras.guests != extras.guests_opened
            || extras.meet.is_some()
            || extras.repeat.is_some()
            || extras.availability != extras.availability_opened
            || extras.visibility != extras.visibility_opened
            || extras.zone != extras.zone_opened
    }

    fn sheet_changed(&self, sheet: &EventSheet, context: &App) -> bool {
        self.sheet_fields_changed(sheet, context)
            || self.extras_changed(sheet)
            || sheet.reminders.own != sheet.reminders_opened
            || sheet.calendar_key != sheet.base.calendar_id
    }

    /// Enter in a field: saves a new event, or an existing one that changed.
    fn save_sheet_if_changed(&mut self, context: &mut Context<Self>) {
        let Some(sheet) = &self.sheet else {
            return;
        };
        let writable = self.can_write(&sheet.base) || sheet.create;
        if writable && (sheet.create || self.sheet_changed(sheet, context)) {
            self.save_sheet(context);
        }
    }

    pub(super) fn delete_event(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        let event_id = event.event_id.clone();
        match self.submit(Action::Delete(event), context) {
            Ok(_) => {
                self.multi_selected.retain(|id| *id != event_id);
                self.close_sheet()
            }
            Err(reason) => self.write_notice = Some(reason),
        }
        context.notify();
    }

    /// The start and end dates typed in the form. The end date is read only for an event that
    /// spans days or is all-day; otherwise the event ends on its start date.
    fn form_dates(
        &self,
        editor: &EventSheet,
        context: &App,
    ) -> Result<(NaiveDate, NaiveDate), String> {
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

    fn form_event(&self, editor: &EventSheet, context: &App) -> Result<CalendarEvent, String> {
        let (date, end_date) = self.form_dates(editor, context)?;
        let minutes = |input: &Entity<InputState>| {
            parse_time(&text_of(input, context))
                .ok_or("Use a time like 9:30 AM or 09:30.".to_owned())
        };
        let mut event = editor.base.clone();
        let zone = editor.extras.zone;
        if editor.all_day {
            // The form shows the last day; Google wants the exclusive end.
            event.start = resolve_local(date, 0, zone)?;
            event.end = resolve_local(end_date.max(date) + Duration::days(1), 0, zone)?;
        } else {
            event.start = resolve_local(date, minutes(&editor.start)?, zone)?;
            event.end = resolve_local(end_date, minutes(&editor.end)?, zone)?;
        }
        if zone != editor.extras.zone_opened {
            event.timezone = zone.name().to_owned();
        }
        event.all_day = editor.all_day;
        event.title = text_of(&editor.title, context).trim().to_owned();
        event.location = text_of(&editor.location, context);
        event.description = saved_description(
            &area_text(&editor.description, context),
            &editor.extras.links,
        );
        if editor.create {
            // Every attempt is a new action: a new draft id, so a retry never reuses an old one.
            event.event_id = uuid::Uuid::new_v4().to_string();
            event.calendar_id = editor.calendar_key.clone();
            if let Some(calendar) = self
                .writable_calendars()
                .find(|c| c.key == event.calendar_id)
            {
                event.color = self
                    .calendar_color_override(&calendar.key)
                    .unwrap_or(calendar.color);
            }
        }

        Ok(event)
    }

    pub(super) fn save_sheet(&mut self, context: &mut Context<Self>) {
        let Some(editor) = &self.sheet else {
            return;
        };
        if editor.in_flight.is_some() {
            return;
        }
        let create = editor.create;
        let fields_changed = self.sheet_fields_changed(editor, context);
        // Guests are told only after the user says so.
        if self.needs_send_prompt(editor, fields_changed) && editor.extras.send.is_none() {
            if let Some(editor) = &mut self.sheet {
                editor.extras.send_prompt = true;
            }
            return context.notify();
        }
        let calendar_changed = !create && editor.calendar_key != editor.base.calendar_id;
        let other_changes = create
            || fields_changed
            || self.extras_changed(editor)
            || editor.reminders.own != editor.reminders_opened;
        let result = if calendar_changed && !other_changes {
            self.submit_move(context)
        } else {
            self.form_event(editor, context)
                .and_then(|event| {
                    let reminders = self.reminders_to_send(
                        &editor.reminders,
                        &editor.base,
                        create,
                        &event.calendar_id,
                    )?;
                    let extras = self.event_extras(editor, reminders);

                    Ok((event, extras))
                })
                .and_then(|(event, extras)| {
                    self.submit_with_extras(
                        if create {
                            Action::Create(event)
                        } else {
                            Action::Update(event)
                        },
                        Some(extras),
                        context,
                    )
                })
        };
        if let Some(editor) = &mut self.sheet {
            match result {
                Ok(operation_id) => {
                    editor.in_flight = Some(operation_id);
                    editor.status = Some("Saving\u{2026}".into());
                    editor.extras.move_after = calendar_changed && other_changes;
                    editor.extras.send_prompt = false;
                }
                Err(reason) => {
                    editor.status = Some(reason);
                    editor.extras.send = None;
                    editor.extras.send_prompt = false;
                }
            }
        }
        context.notify();
    }

    /// The answer to "Send invitations?": it is kept for this attempt only.
    fn answer_send_prompt(&mut self, send: brief_model::SendUpdates, context: &mut Context<Self>) {
        if let Some(editor) = &mut self.sheet {
            editor.extras.send = Some(send);
            editor.extras.send_prompt = false;
        }
        self.save_sheet(context);
    }

    /// "3h", "30min" or "1h 30min" for the times typed in the sheet, when they parse and the end
    /// is later.
    fn form_duration(&self, sheet: &EventSheet, context: &App) -> Option<String> {
        let (date, end_date) = self.form_dates(sheet, context).ok()?;
        let moment = |date: NaiveDate, time: &Entity<InputState>| {
            let minutes = parse_time(&text_of(time, context))?;

            Some(date.and_hms_opt(0, 0, 0)? + Duration::minutes(i64::from(minutes)))
        };
        let minutes = (moment(end_date, &sheet.end)? - moment(date, &sheet.start)?).num_minutes();

        (minutes > 0).then(|| short_duration(minutes))
    }

    /// Height used to place the card before it has been measured.
    fn form_height_estimate(reminder_rows: f32, guest_rows: f32) -> f32 {
        620.0 + 32.0 * (reminder_rows + 1.0) + 26.0 * guest_rows
    }

    pub(super) fn sheet_view(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let sheet = self.sheet.as_ref().unwrap();
        let saving = sheet.in_flight.is_some();
        let writable = sheet.create || self.can_write(&sheet.base);
        let changed = !sheet.create && writable && self.sheet_changed(sheet, context);
        let show_footer = writable
            && (sheet.create
                || changed
                || saving
                || sheet.status.is_some()
                || sheet.extras.send_prompt);
        let calendars: Vec<&CalendarView> = self.writable_calendars().collect();
        let send_prompt = sheet.extras.send_prompt;
        let palette = p();
        let duration = self.form_duration(sheet, context);
        // A pill of the sheet: 28 px, plain data at rest, a 1 px border under the pointer and a
        // lighter fill once focused.
        let pill = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(28.0))
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .rounded(px(crate::theme::RADIUS_MD))
                .border_1()
                .border_color(transparent_black())
                .hover(|style| style.border_color(rgb(palette.border)))
        };
        // A row of the sheet: a 28 px line with 2 px above and below, so the pitch is 32 px.
        let row = || div().mx(px(8.0)).my(px(2.0)).flex().items_center();
        let glyph = |path: &'static str| {
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(icon(path, 14.0, palette.muted))
        };
        let separator = || div().h(px(1.0)).my(px(4.0)).bg(rgb(palette.border));
        let (calendar_name, calendar_email) = self.calendar_parts(&sheet.calendar_key);
        let event_color = self
            .calendar_display_color(&sheet.calendar_key)
            .unwrap_or(sheet.base.color);
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let reminder_rows = self
            .form_reminder_minutes(&sheet.reminders, &sheet.calendar_key)
            .len()
            .max(1) as f32;
        let home_account = split_calendar_key(&sheet.base.calendar_id).map(|(account, _)| account);
        let can_pick_calendar = writable
            && if sheet.create {
                calendars.len() > 1
            } else {
                calendars
                    .iter()
                    .filter(|calendar| {
                        split_calendar_key(&calendar.key).map(|(account, _)| account)
                            == home_account
                    })
                    .count()
                    > 1
            };
        let estimate = Self::form_height_estimate(reminder_rows, sheet.extras.guests.len() as f32);
        let zone_text = sheet_extras::zone_label(sheet.extras.zone);
        let repeat_text = self.repeat_text(sheet, context);
        let scope_rows: Vec<Stateful<Div>> = self.scope_block(sheet, context).into_iter().collect();
        // A field row that opens a picker beside the sheet.
        let opener = picker_opener;
        let dropdown_with = |context: &Context<Self>,
                             id: &'static str,
                             lead: Option<AnyElement>,
                             label: String,
                             strong: bool,
                             kind: Picker,
                             enabled: bool| {
            pill(id)
                .group(id)
                .flex_1()
                .min_w_0()
                .when(enabled, |element| element.cursor_pointer())
                .when(!enabled, |element| element.cursor_default())
                .children(lead)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(if strong {
                            palette.foreground
                        } else {
                            palette.muted
                        }))
                        .child(label),
                )
                .when(enabled, |element| {
                    element.child(
                        div()
                            .invisible()
                            .group_hover(id, |style| style.visible())
                            .child(icon("icons/chevron-down.svg", 12.0, palette.muted)),
                    )
                })
                .when(enabled, |element| {
                    element.on_mouse_down(MouseButton::Left, opener(context, kind))
                })
        };
        let dropdown = |context: &Context<Self>,
                        id: &'static str,
                        lead: Option<&'static str>,
                        label: String,
                        kind: Picker| {
            dropdown_with(
                context,
                id,
                lead.map(|path| glyph(path).into_any_element()),
                label,
                false,
                kind,
                writable,
            )
        };

        // The sheet lives inside the time grid: never over the day header, never below the grid.
        let limit = self.zone_area(viewport).0.height().max(120.0);
        let forced = self.forced_form_height(viewport);
        let card = self.form_card(forced.unwrap_or(estimate.min(limit)));
        let (left, top) = self.form_position(card, viewport);
        self.form_origin.set((left, top));
        let dragging = self.form_drag.is_some();
        let measured = self.form_height.clone();
        let this = context.entity();
        // A docked sheet is exactly its zone tall; any other is at most the grid's height, and
        // `beside` moves it up when it is taller than the room below.
        let max_height = forced.unwrap_or(limit);
        let read_only = !writable;

        div()
            .id("event-popover")
            .debug_selector(|| "event-popover".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(form_place::FORM_WIDTH))
            .when_some(forced, |element, height| element.h(px(height)))
            .max_h(px(max_height))
            .occlude()
            .on_scroll(|_, _, context| context.stop_propagation())
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .w_full()
                    .when(forced.is_some(), |element| element.h_full())
                    .max_h(px(max_height))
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
                        // The header band is the drag handle.
                        div()
                            .id("editor-header")
                            .debug_selector(|| "editor-header".into())
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(2.0))
                            .h(px(44.0))
                            .pl(px(16.0))
                            .pr(px(8.0))
                            .bg(rgb(crate::theme::mix(
                                palette.foreground,
                                palette.popover,
                                0.04,
                            )))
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
                            .child(div().flex_1())
                            .child(
                                nav_button("sheet-more", "icons/ellipsis.svg", 16.0)
                                    .debug_selector(|| "sheet-more".into())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        opener(context, Picker::Menu),
                                    ),
                            )
                            .child(nav_button("close-editor", "icons/x.svg", 16.0).on_click(
                                context.listener(|app, _, window, context| {
                                    app.close_sheet();
                                    app.focus.focus(window, context);
                                    context.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("editor-body")
                            .debug_selector(|| "editor-body".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&sheet.body_scroll)
                            .pb(px(6.0))
                            .child(row().mt(px(8.0)).child(sheet_field(
                                "editor-title",
                                &sheet.title,
                                FieldLook::Title,
                                None,
                                read_only,
                                context,
                            )))
                            .child(separator())
                            .child(
                                row()
                                    .gap(px(4.0))
                                    .child(div().w(px(28.0)).pl(px(6.0)).child(icon(
                                        "icons/clock.svg",
                                        14.0,
                                        palette.muted,
                                    )))
                                    .when(!sheet.all_day, |element| {
                                        element
                                            .child(
                                                sheet_field(
                                                    "editor-start",
                                                    &sheet.start,
                                                    FieldLook::Chip(64.0),
                                                    None,
                                                    read_only,
                                                    context,
                                                )
                                                .capture_any_mouse_down(
                                                    opener(context, Picker::Time { end: false }),
                                                ),
                                            )
                                            .child(div().px(px(10.0)).child(icon(
                                                "icons/arrow-right.svg",
                                                13.0,
                                                palette.muted,
                                            )))
                                            .child(
                                                sheet_field(
                                                    "editor-end",
                                                    &sheet.end,
                                                    FieldLook::Chip(64.0),
                                                    None,
                                                    read_only,
                                                    context,
                                                )
                                                .capture_any_mouse_down(
                                                    opener(context, Picker::Time { end: true }),
                                                ),
                                            )
                                            .when_some(duration.clone(), |element, duration| {
                                                element.child(
                                                    div()
                                                        .id("editor-duration")
                                                        .debug_selector(|| "editor-duration".into())
                                                        .pl(px(2.0))
                                                        .text_color(rgb(palette.muted))
                                                        .child(duration),
                                                )
                                            })
                                    })
                                    .when(sheet.all_day, |element| {
                                        element.child(
                                            div()
                                                .text_color(rgb(palette.foreground))
                                                .child("All day"),
                                        )
                                    }),
                            )
                            .child(
                                row()
                                    .gap(px(4.0))
                                    .pl(px(28.0))
                                    .child(
                                        sheet_field(
                                            "editor-date",
                                            &sheet.date,
                                            FieldLook::Chip(104.0),
                                            None,
                                            read_only,
                                            context,
                                        )
                                        .capture_any_mouse_down(opener(context, Picker::Date { end: false })),
                                    )
                                    .when(sheet.multi_day || sheet.all_day, |element| {
                                        element
                                            .child(div().px(px(6.0)).child(icon(
                                                "icons/arrow-right.svg",
                                                13.0,
                                                palette.muted,
                                            )))
                                            .child(
                                                sheet_field(
                                                    "editor-end-date",
                                                    &sheet.end_date,
                                                    FieldLook::Chip(104.0),
                                                    None,
                                                    read_only,
                                                    context,
                                                )
                                                .capture_any_mouse_down(opener(context, Picker::Date { end: true })),
                                            )
                                    }),
                            )
                            .child(
                                row()
                                    .pl(px(28.0))
                                    .child(
                                        pill("all-day")
                                            .flex_1()
                                            .when(!read_only, |chip| chip.cursor_pointer())
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .text_color(rgb(palette.foreground))
                                                    .child("All day"),
                                            )
                                            .child(crate::widgets::switch(sheet.all_day))
                                            .on_click(context.listener(
                                                move |app, _, window, context| {
                                                    if !read_only {
                                                        app.toggle_all_day(window, context)
                                                    }
                                                },
                                            )),
                                    ),
                            )
                            .child(row().child(dropdown(
                                context,
                                "sheet-zone",
                                Some("icons/globe.svg"),
                                zone_text.clone(),
                                Picker::Zone,
                            )))
                            .child(row().child(dropdown(
                                context,
                                "sheet-repeat",
                                Some("icons/repeat.svg"),
                                repeat_text.clone(),
                                Picker::Repeat,
                            )))
                            .child(separator())
                            .child(self.guests_block(sheet, window, context))
                            .child(self.conference_block(sheet, context))
                            .child(
                                row()
                                    .relative()
                                    // A press anywhere else in the app closes the place card; a
                                    // press on the card itself is handled by the card.
                                    .on_mouse_down_out(context.listener(
                                        |app, _, window, context| {
                                            app.close_location_card(window, context);
                                        },
                                    ))
                                    .child(sheet_field(
                                        "editor-location",
                                        &sheet.location,
                                        FieldLook::Row,
                                        Some("icons/map-pin.svg"),
                                        read_only,
                                        context,
                                    ))
                                    .child(report_row_y(sheet.location_y.clone())),
                            )
                            .child(separator())
                            .child(self.links_block(sheet, context))
                            .child(separator())
                            .child(self.description_row(sheet, read_only, window, context))
                            .child(separator())
                            .child(row().child(
                                dropdown_with(
                                    context,
                                    "editor-calendar",
                                    Some(
                                        div()
                                            .w(px(16.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .justify_center()
                                            .child(super::controls::calendar_tile(
                                                crate::theme::tone(event_color),
                                                true,
                                                false,
                                            ))
                                            .into_any_element(),
                                    ),
                                    if calendar_email.is_empty() {
                                        calendar_name.clone()
                                    } else {
                                        calendar_email.clone()
                                    },
                                    true,
                                    Picker::Calendar,
                                    can_pick_calendar,
                                ),
                            ))
                            .child(
                                row()
                                    .pl(px(28.0))
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .child(dropdown_with(
                                                context,
                                                "sheet-busy",
                                                None,
                                                if sheet.extras.availability == Availability::Free {
                                                    "Free".to_owned()
                                                } else {
                                                    "Busy".to_owned()
                                                },
                                                true,
                                                Picker::Availability,
                                                !read_only,
                                            ))
                                            .child(tip(
                                                div()
                                                    .id("sheet-busy-help")
                                                    .size(px(20.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icon(
                                                        "icons/info.svg",
                                                        13.0,
                                                        palette.muted,
                                                    )),
                                                "Busy blocks the time for people who check your availability; Free leaves it open",
                                            )),
                                    )
                                    .child(tip(
                                        dropdown_with(
                                            context,
                                            "sheet-visibility",
                                            None,
                                            match sheet.extras.visibility {
                                                Visibility::Default => "Default visibility",
                                                Visibility::Public => "Public",
                                                Visibility::Private => "Private",
                                            }
                                            .to_owned(),
                                            true,
                                            Picker::Visibility,
                                            !read_only,
                                        ),
                                        "Default visibility follows the calendar's own setting",
                                    )),
                            )
                            .child(row().child(dropdown(
                                context,
                                "sheet-reminders-header",
                                Some("icons/bell.svg"),
                                "Reminders".to_owned(),
                                Picker::Reminders,
                            )))
                            .child(self.reminders_editor(context))
                            .children(scope_rows)
                            .when(read_only, |element| {
                                element.child(
                                    div()
                                        .id("event-read-only")
                                        .debug_selector(|| "event-read-only".into())
                                        .mx(px(8.0))
                                        .mt(px(6.0))
                                        .child(crate::widgets::banner_with(
                                            crate::widgets::Tone::Info,
                                            "icons/info.svg",
                                            brief_sync::WriteError::ReadOnly.to_string(),
                                        )),
                                )
                            })
                            .when_some(sheet.status.clone(), |element, status| {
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
                    .when(show_footer, |element| {
                        element.child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_2()
                                .px(px(10.0))
                                .py(px(6.0))
                                .border_t_1()
                                .border_color(rgb(palette.border))
                                .when(send_prompt, |footer| {
                                    footer
                                        .child(
                                            div()
                                                .id("send-prompt")
                                                .debug_selector(|| "send-prompt".into())
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(rgb(palette.muted))
                                                .child("Send invitations to the guests?"),
                                        )
                                        .child(
                                            footer_button("send-none", "Don't send")
                                                .debug_selector(|| "send-none".into())
                                                .on_click(context.listener(|app, _, _, context| {
                                                    app.answer_send_prompt(
                                                        brief_model::SendUpdates::None,
                                                        context,
                                                    )
                                                })),
                                        )
                                        .child(
                                            primary_button("send-all", "Send")
                                                .debug_selector(|| "send-all".into())
                                                .on_click(context.listener(|app, _, _, context| {
                                                    app.answer_send_prompt(
                                                        brief_model::SendUpdates::All,
                                                        context,
                                                    )
                                                })),
                                        )
                                })
                                .when(!send_prompt, |footer| {
                                    footer
                                        .child(
                                            footer_button("cancel-editor", "Cancel")
                                                .debug_selector(|| "cancel-editor".into())
                                                .ml_auto()
                                                .on_click(context.listener(|app, _, window, context| {
                                                    app.close_sheet();
                                                    app.focus.focus(window, context);
                                                    context.notify();
                                                })),
                                        )
                                        .child(
                                            primary_button(
                                                "save-event",
                                                if saving { "Saving\u{2026}" } else { "Save" },
                                            )
                                            .debug_selector(|| "save-event".into())
                                            .when(saving, |element| element.opacity(0.6))
                                            .on_click(
                                                context.listener(|app, _, _, context| {
                                                    app.save_sheet(context)
                                                }),
                                            ),
                                        )
                                }),
                        )
                    }),
            )
    }

    /// The description: one row like the others while empty and unfocused, growing with its text
    /// (then scrolling past `NOTES_MAX_HEIGHT`) while it is focused or holds text.
    fn description_row(
        &self,
        sheet: &EventSheet,
        read_only: bool,
        window: &Window,
        context: &App,
    ) -> Stateful<Div> {
        use gpui_kit::component::{Sizable, Size};
        let palette = p();
        let handle = sheet.description.focus_handle(context);
        let text = area_text(&sheet.description, context);
        let height = if handle.is_focused(window) || !text.is_empty() {
            let mut measured = sheet.description_lines.borrow_mut();
            if measured.0 != text {
                *measured = (
                    text.clone(),
                    wrapped_line_count(window, &text, NOTES_TEXT_WIDTH),
                );
            }
            description_height(measured.1)
        } else {
            ROW_HEIGHT
        };

        div()
            .id("editor-notes-area")
            .debug_selector(|| "editor-notes".into())
            .track_focus(&handle)
            .mx(px(8.0))
            .my(px(2.0))
            .h(px(height))
            .rounded(px(crate::theme::RADIUS_MD))
            .border_1()
            .border_color(transparent_black())
            .text_size(px(12.0))
            .hover(|style| style.border_color(rgb(palette.border)))
            .focus(|style| {
                style
                    .bg(rgb(palette.hover))
                    .border_color(transparent_black())
            })
            .child(
                Textarea::new(&sheet.description)
                    .appearance(false)
                    .disabled(read_only)
                    // A custom size draws its text at 0.875 of the size, like the other fields.
                    .with_size(Size::Size(px(12.0 / 0.875)))
                    .h_full(),
            )
    }

    /// The two snap zones while the header is held: muted rounded fills over the grid, the one
    /// the card is approaching tinted blue. They never take the pointer.
    pub(super) fn snap_zone_previews(&self, window: &Window) -> Option<impl IntoElement> {
        self.form_drag?;
        let viewport = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let zones = self.snap_zone_rects(viewport);
        let active = self.approaching_zone(window);
        let palette = p();
        let preview = |id: &'static str, zone: form_place::AnchorRect, side: form_place::Side| {
            let lit = active == Some(side);

            div()
                .id(id)
                .debug_selector(move || id.into())
                .absolute()
                .left(px(zone.left))
                .top(px(zone.top))
                .w(px(zone.right - zone.left))
                .h(px(zone.height()))
                .rounded(px(crate::theme::RADIUS_XL))
                .bg(if lit {
                    rgb(palette.accent).opacity(0.18)
                } else {
                    rgb(palette.foreground).opacity(0.06)
                })
                .when(lit, |element| {
                    element
                        .border_1()
                        .border_color(rgb(palette.accent).opacity(0.5))
                })
        };

        Some(
            div()
                .absolute()
                .size_full()
                .child(preview("snap-zone-left", zones.0, form_place::Side::Left))
                .child(preview("snap-zone-right", zones.1, form_place::Side::Right)),
        )
    }

    /// The All-day chip: turning it on makes the event end on the day it starts until the end
    /// date is changed.
    fn toggle_all_day(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        sheet.all_day = !sheet.all_day;
        if sheet.all_day && !sheet.multi_day {
            let start = sheet.date.read(context).value().to_string();
            sheet.end_date.update(context, |state, context| {
                state.set_value(start, window, context)
            });
        }
        context.notify();
    }
}

/// The height of a description of `lines` wrapped lines: a line is 20 px, with 4 px above and
/// below, so one line is a 28 px row; it stops growing at `NOTES_MAX_HEIGHT` and the text scrolls
/// inside (the area keeps the caret in view).
pub(super) fn description_height(lines: usize) -> f32 {
    (lines as f32 * NOTES_LINE_HEIGHT + 8.0).clamp(ROW_HEIGHT, NOTES_MAX_HEIGHT)
}

/// How many lines `text` takes at 12 px in a column `width` wide, shaped with the app font so
/// the wrapping is the text area's own. A new text is measured once; the result is kept.
pub(super) fn wrapped_line_count(window: &Window, text: &str, width: f32) -> usize {
    let font = Font {
        family: crate::fonts::SANS.into(),
        features: FontFeatures::default(),
        fallbacks: None,
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    };
    let run = TextRun {
        len: text.len(),
        font,
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_text(
            SharedString::from(text.to_owned()),
            px(12.0),
            &[run],
            Some(px(width)),
            None,
        )
        .map_or(1, |lines| {
            lines
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>()
                .max(1)
        })
}

/// Height of a one-row field of the sheet.
const ROW_HEIGHT: f32 = 28.0;
/// The text area's line height (gpui-component draws it at 1.25 rem).
const NOTES_LINE_HEIGHT: f32 = 20.0;
/// The width the description's text wraps at: the 284 px sheet less the row margins, the border
/// and the text area's side padding.
const NOTES_TEXT_WIDTH: f32 = 250.0;
const NOTES_MAX_HEIGHT: f32 = 128.0;

/// Reports the window y of the row that holds it, for the card that lines up with the row.
fn report_row_y(cell: std::rc::Rc<std::cell::Cell<f32>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let y = f32::from(bounds.origin.y);
            if (cell.get() - y).abs() > 0.5 {
                cell.set(y);
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// "3h", "30min", "1h 30min".
pub(super) fn short_duration(minutes: i64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes}min"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}min"),
    }
}

/// How a field of the sheet sits in its row.
#[derive(Clone, Copy)]
enum FieldLook {
    /// 13 px title across the row.
    Title,
    /// A fixed-width chip (a time or a date).
    Chip(f32),
    /// 12 px across the row.
    Row,
}

/// A typed field of the sheet. It reads as plain data at rest (no border, no fill), shows a 1 px
/// border while the pointer is over it, and a lighter fill with the caret once it is focused.
fn sheet_field(
    id: &'static str,
    state: &Entity<InputState>,
    look: FieldLook,
    lead: Option<&'static str>,
    read_only: bool,
    context: &App,
) -> Stateful<Div> {
    use gpui_kit::component::{Sizable, Size};
    let palette = p();
    let text_size = if matches!(look, FieldLook::Title) {
        13.0
    } else {
        12.0
    };
    // A custom input size draws its text at 0.875 of the size and pads it 8 px.
    let input = gpui_kit::component::input::Input::new(state)
        .appearance(false)
        .disabled(read_only)
        .with_size(Size::Size(px(text_size / 0.875)));

    div()
        .id(id)
        .debug_selector(move || id.into())
        .track_focus(&state.read(context).focus_handle(context))
        .h(px(28.0))
        .when(matches!(look, FieldLook::Chip(_)), |element| {
            element.flex_shrink_0()
        })
        .when_some(
            match look {
                FieldLook::Chip(width) => Some(width),
                _ => None,
            },
            |element, width| element.w(px(width)),
        )
        .when(!matches!(look, FieldLook::Chip(_)), |element| {
            element.flex_1().min_w_0()
        })
        .flex()
        .items_center()
        .gap(px(8.0))
        .pl(px(if lead.is_some() { 6.0 } else { 0.0 }))
        .rounded(px(crate::theme::RADIUS_MD))
        .border_1()
        .border_color(transparent_black())
        .text_size(px(text_size))
        .when(matches!(look, FieldLook::Title), |element| {
            element.text_color(rgb(palette.foreground))
        })
        .hover(|style| style.border_color(rgb(palette.border)))
        .focus(|style| {
            style
                .bg(rgb(palette.hover))
                .border_color(transparent_black())
        })
        .when_some(lead, |element, path| {
            element.child(
                div()
                    .w(px(16.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .child(icon(path, 14.0, palette.muted)),
            )
        })
        // The input pads its text 8 px; a row with an icon pulls it back so the text lines up with the
        // plain rows (Participants, Conferencing) above it.
        .child(
            div()
                .flex_1()
                .min_w_0()
                // With an icon the text starts 31 px in (border 1, pad 6, icon 16, gap 8), like a
                // pill's; without one a row field starts at the pill's 7 px (border 1 + pad 6).
                .when(lead.is_some(), |element| element.ml(px(-8.0)))
                .when(
                    lead.is_none() && matches!(look, FieldLook::Row),
                    |element| element.ml(px(-2.0)),
                )
                .child(input),
        )
}

/// The canvas' `.btn`: the raised fill, a hairline border and a medium label.
fn footer_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label)
        .bg(rgb(p().hover))
        .border_color(rgb(p().border))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
}

/// The guest field: an icon row like Location.
pub(super) fn guest_field(input: &Entity<InputState>, context: &App) -> Stateful<Div> {
    sheet_field(
        "editor-guests",
        input,
        FieldLook::Row,
        Some("icons/user.svg"),
        false,
        context,
    )
}

/// The field for a new link.
pub(super) fn link_field(input: &Entity<InputState>, context: &App) -> Stateful<Div> {
    sheet_field(
        "editor-link",
        input,
        FieldLook::Row,
        Some("icons/link.svg"),
        false,
        context,
    )
}

/// The mouse-down handler of a field that opens a picker beside the sheet.
fn picker_opener(
    context: &Context<Shell>,
    kind: Picker,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    context.listener(move |app, event: &MouseDownEvent, window, context| {
        app.toggle_picker(kind, f32::from(event.position.y) - 16.0, window, context)
    })
}
