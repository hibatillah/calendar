//! What the event sheet keeps beyond the title, time, place and notes: guests, a video call, links,
//! the zone, a repeat, availability, visibility, the calendar, who is told and which events of a
//! series a save changes, and the pickers that edit them. The service checks every limit again;
//! what it refuses comes back as a message in the sheet.

use super::event_sheet::{EventSheet, text_of};
use super::form_time::{date_text, parse_date, parse_time, time_text};
use super::sheet_pick::{
    self, CustomRepeat, PRESETS, TimeOption, compose_description, guest_problem, is_link,
    parse_guest_emails, shift_month, split_description, time_options,
};
use super::*;
use crate::service::snapshot::split_calendar_key;
use brief_calendar::recurrence::{Repeat, RepeatPreset};
use brief_model::{
    Attendee, Availability, EditScope, MeetChange, SendUpdates, Visibility, default_zone_label,
};
use brief_sync::{EventExtras, MoveRequest};
use chrono::NaiveDate;
use chrono_tz::Tz;
use gpui_kit::component::input::{InputEvent, InputState};

/// The floating list or card beside the sheet that edits one field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picker {
    Date { end: bool },
    Time { end: bool },
    Zone,
    Repeat,
    CustomRepeat,
    Conference,
    Calendar,
    Availability,
    Visibility,
    Reminders,
    Menu,
}

pub(super) struct PickerState {
    pub kind: Picker,
    /// Window y of the row that opened it; the card lines up with it.
    pub y: f32,
    /// The highlighted row of a list.
    pub index: usize,
    /// The arrow keys moved the highlight, so Enter picks it instead of saving.
    pub navigated: bool,
    /// The month of the date picker.
    pub month: NaiveDate,
    /// The zone search, the pasted link or the custom repeat's last day.
    pub input: Option<Entity<InputState>>,
    pub scroll: ScrollHandle,
    pub custom: CustomRepeat,
    pub error: Option<String>,
}

/// What a row of a picker does.
#[derive(Clone, Debug)]
pub(super) enum PickerAction {
    Time { end: bool, minutes: u32 },
    Zone(String),
    Preset(RepeatPreset),
    AddMeet,
    PasteLink,
    Calendar(String),
    Availability(Availability),
    Visibility(Visibility),
    Reminder(u32),
    Duplicate,
    Delete,
    None,
}

pub(super) struct PickerRow {
    pub id: String,
    pub label: String,
    /// The muted text at the right.
    pub detail: Option<String>,
    pub checked: bool,
    /// A group heading (an account) or a separator (empty label); not clickable.
    pub heading: bool,
    pub destructive: bool,
    /// Why the row does nothing, when it is drawn off.
    pub off: Option<&'static str>,
    pub action: PickerAction,
}

impl PickerRow {
    fn new(id: impl Into<String>, label: impl Into<String>, action: PickerAction) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            checked: false,
            heading: false,
            destructive: false,
            off: None,
            action,
        }
    }
}

/// The sheet's state beyond its text fields.
pub(super) struct SheetExtras {
    /// The zone the times are read in; the event's own zone is rewritten only when it changes.
    pub zone: Tz,
    pub zone_opened: Tz,
    pub guests: Vec<Attendee>,
    pub guests_opened: Vec<Attendee>,
    pub guest_input: Entity<InputState>,
    pub guest_error: Option<String>,
    /// Why the guest list cannot be edited, when it cannot.
    pub guests_locked: Option<&'static str>,
    pub links: Vec<String>,
    /// The field for a new link while one is being added.
    pub link_input: Option<Entity<InputState>>,
    pub link_error: Option<String>,
    pub meet: Option<MeetChange>,
    pub availability: Availability,
    pub availability_opened: Availability,
    pub visibility: Visibility,
    pub visibility_opened: Visibility,
    /// The repeat chosen in this sheet; `None` leaves it as it is.
    pub repeat: Option<Repeat>,
    pub scope: EditScope,
    /// What the user answered to "Send invitations?".
    pub send: Option<SendUpdates>,
    pub send_prompt: bool,
    /// The calendar changed together with other fields: the move follows the saved update.
    pub move_after: bool,
    pub picker: Option<PickerState>,
}

impl SheetExtras {
    pub(super) fn new(
        shell: &Shell,
        event: &CalendarEvent,
        create: bool,
        links: Vec<String>,
        window: &mut Window,
        context: &mut Context<Shell>,
    ) -> Self {
        let details = shell.snapshot.event_details(&event.event_id);
        let guests_locked = if create {
            None
        } else if details.attendees_omitted {
            Some("Brief could not read the whole guest list of this event.")
        } else if !details.attendees.is_empty() && !details.organizer_is_self {
            Some("Only the organizer can change the guests.")
        } else {
            None
        };
        let guest_input = context
            .new(|context| InputState::new(window, context).placeholder("Add guests by email"));
        context
            .subscribe_in(
                &guest_input,
                window,
                |app, _, event: &InputEvent, window, context| match event {
                    InputEvent::PressEnter { .. } => app.commit_guest_input(window, context),
                    InputEvent::Change => app.guest_text_changed(window, context),
                    _ => (),
                },
            )
            .detach();

        Self {
            zone: shell.timezone,
            zone_opened: shell.timezone,
            guests: details.attendees.clone(),
            guests_opened: details.attendees,
            guest_input,
            guest_error: None,
            guests_locked,
            links,
            link_input: None,
            link_error: None,
            meet: None,
            availability: details.availability,
            availability_opened: details.availability,
            visibility: details.visibility,
            visibility_opened: details.visibility,
            repeat: None,
            scope: EditScope::ThisEvent,
            send: None,
            send_prompt: false,
            move_after: false,
            picker: None,
        }
    }

    /// The guests other than the organizer and the reader's own entry: the people an invitation
    /// goes to.
    pub(super) fn invited(&self) -> impl Iterator<Item = &Attendee> {
        self.guests
            .iter()
            .filter(|guest| !guest.organizer && !guest.is_self)
    }
}

/// "GMT+07:00 \u{2014} Jakarta" for the zone row.
pub(super) fn zone_label(zone: Tz) -> String {
    let offset = chrono::Offset::fix(Utc::now().with_timezone(&zone).offset()).local_minus_utc();

    format!(
        "{} \u{2014} {}",
        sheet_pick::gmt_long(offset),
        default_zone_label(zone.name())
    )
}

/// The description text and links of an event, for the fields that show them.
pub(super) fn description_parts(event: &CalendarEvent) -> (String, Vec<String>) {
    split_description(&event.description)
}

impl Shell {
    // ---- pickers ----

    pub(super) fn picker_open(&self) -> bool {
        self.sheet
            .as_ref()
            .is_some_and(|sheet| sheet.extras.picker.is_some())
    }

    pub(super) fn close_picker(&mut self, context: &mut Context<Self>) {
        if let Some(sheet) = &mut self.sheet {
            sheet.extras.picker = None;
        }
        context.notify();
    }

    /// Opens the picker for a field, or closes it when it is already open. `y` is the window
    /// position of the row.
    pub(super) fn toggle_picker(
        &mut self,
        kind: Picker,
        y: f32,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let Some(sheet) = &self.sheet else {
            return;
        };
        if sheet
            .extras
            .picker
            .as_ref()
            .is_some_and(|open| open.kind == kind)
        {
            return self.close_picker(context);
        }
        let year = Utc::now().with_timezone(&self.timezone).year();
        let current_date = |input: &Entity<InputState>| {
            parse_date(&text_of(input, context), year).unwrap_or(self.date)
        };
        let month = match kind {
            Picker::Date { end: true } => shift_month(current_date(&sheet.end_date), 0),
            _ => shift_month(current_date(&sheet.date), 0),
        };
        let start_date = current_date(&sheet.date);
        let custom = match (&sheet.extras.repeat, self.series_repeat_of(sheet)) {
            (Some(repeat), _) => CustomRepeat::from_repeat(repeat, start_date),
            (None, Some(repeat)) => CustomRepeat::from_repeat(&repeat, start_date),
            (None, None) => CustomRepeat::starting(start_date),
        };
        let input = match kind {
            Picker::Zone => Some(("Search city or time zone", true)),
            Picker::Conference => Some(("Paste a meeting link", false)),
            Picker::CustomRepeat => Some(("Last day, such as 2026-12-31", false)),
            _ => None,
        }
        .map(|(placeholder, search)| {
            let input =
                context.new(|context| InputState::new(window, context).placeholder(placeholder));
            context
                .subscribe_in(
                    &input,
                    window,
                    move |app, _, event: &InputEvent, window, context| match event {
                        InputEvent::Change => {
                            if search
                                && let Some(picker) = app
                                    .sheet
                                    .as_mut()
                                    .and_then(|sheet| sheet.extras.picker.as_mut())
                            {
                                picker.index = 0;
                            }
                            context.notify();
                        }
                        InputEvent::PressEnter { .. } => app.picker_input_enter(window, context),
                        _ => (),
                    },
                )
                .detach();
            input
        });
        if let Some(input) = &input {
            input.focus_handle(context).focus(window, context);
        }
        let mut state = PickerState {
            kind,
            y,
            index: 0,
            navigated: false,
            month,
            input,
            scroll: ScrollHandle::new(),
            custom,
            error: None,
        };
        // The list starts on the value the field holds now.
        if let Picker::Time { end } = kind {
            let clock = self.preferences.clock;
            let typed = text_of(if end { &sheet.end } else { &sheet.start }, context);
            let minutes = parse_time(&typed);
            let options = self.time_rows(end, context, clock);
            state.index = options
                .iter()
                .position(|option| Some(option.minutes) == minutes)
                .unwrap_or_else(|| {
                    options
                        .iter()
                        .position(|option| Some(option.minutes) >= minutes)
                        .unwrap_or(0)
                });
            state.scroll.scroll_to_item(state.index.saturating_sub(2));
        }
        if let Some(sheet) = &mut self.sheet {
            sheet.extras.picker = Some(state);
        }
        context.notify();
    }

    fn time_rows(
        &self,
        end: bool,
        context: &App,
        clock: preferences::ClockFormat,
    ) -> Vec<TimeOption> {
        let Some(sheet) = &self.sheet else {
            return Vec::new();
        };
        // Lengths only while the end is on the start's day.
        let same_day = !(sheet.multi_day || sheet.all_day);
        let start = parse_time(&text_of(&sheet.start, context));

        time_options(clock, if end && same_day { start } else { None })
    }

    /// The repeat of the series this occurrence belongs to, when Google has been read.
    pub(super) fn series_repeat_of(&self, sheet: &EventSheet) -> Option<Repeat> {
        self.snapshot
            .series_repeat(&sheet.base.event_id)
            .and_then(|series| series.recurrence.repeat.clone())
    }

    /// The rows of a list picker.
    pub(super) fn picker_rows(&self, picker: &PickerState, context: &App) -> Vec<PickerRow> {
        let Some(sheet) = &self.sheet else {
            return Vec::new();
        };
        let clock = self.preferences.clock;
        match picker.kind {
            Picker::Time { end } => self
                .time_rows(end, context, clock)
                .into_iter()
                .map(|option| {
                    let mut row = PickerRow::new(
                        format!("time-{}", option.minutes),
                        option.label,
                        PickerAction::Time {
                            end,
                            minutes: option.minutes,
                        },
                    );
                    row.detail = option.duration;
                    row
                })
                .collect(),
            Picker::Zone => {
                let query = picker
                    .input
                    .as_ref()
                    .map(|input| text_of(input, context))
                    .unwrap_or_default();
                let now = Utc::now();
                super::zones::matching_zones(&query, &[], usize::MAX)
                    .into_iter()
                    .map(|zone| {
                        let offset = chrono::Offset::fix(now.with_timezone(&zone).offset())
                            .local_minus_utc();
                        let mut row = PickerRow::new(
                            format!("zone-{}", zone.name()),
                            format!(
                                "{} \u{2014} {}",
                                sheet_pick::gmt_long(offset),
                                default_zone_label(zone.name())
                            ),
                            PickerAction::Zone(zone.name().to_owned()),
                        );
                        row.checked = zone == sheet.extras.zone;
                        row
                    })
                    .collect()
            }
            Picker::Repeat => {
                let year = Utc::now().with_timezone(&self.timezone).year();
                let date = parse_date(&text_of(&sheet.date, context), year).unwrap_or(self.date);
                let current = sheet
                    .extras
                    .repeat
                    .clone()
                    .or_else(|| self.series_repeat_of(sheet));
                let chosen = current.as_ref().map(|repeat| repeat.preset(date));
                let mut rows = vec![PickerRow {
                    checked: current.is_none(),
                    off: if self.sheet_is_series_occurrence(sheet) {
                        Some("A repeat cannot be removed here")
                    } else {
                        None
                    },
                    ..PickerRow::new("repeat-none", "Does not repeat", PickerAction::None)
                }];
                rows.extend(PRESETS.iter().map(|preset| {
                    let mut row = PickerRow::new(
                        format!("repeat-{preset:?}"),
                        sheet_pick::preset_label(*preset, date),
                        PickerAction::Preset(*preset),
                    );
                    row.checked = chosen == Some(*preset);
                    row
                }));
                rows
            }
            Picker::Conference => {
                let details = self.snapshot.event_details(&sheet.base.event_id);
                let has_call = details.meet_link.is_some() || details.meet_pending;
                let mut meet =
                    PickerRow::new("conf-meet", "Add Google Meet", PickerAction::AddMeet);
                meet.off = (has_call || sheet.extras.meet == Some(MeetChange::Add))
                    .then_some("This event already has a call");
                vec![
                    meet,
                    PickerRow::new("conf-link", "Paste a link\u{2026}", PickerAction::PasteLink),
                ]
            }
            Picker::Calendar => self.calendar_rows(sheet),
            Picker::Availability => [Availability::Busy, Availability::Free]
                .into_iter()
                .map(|value| {
                    let mut row = PickerRow::new(
                        format!("availability-{value:?}"),
                        if value == Availability::Busy {
                            "Busy"
                        } else {
                            "Free"
                        },
                        PickerAction::Availability(value),
                    );
                    row.checked = value == sheet.extras.availability;
                    row
                })
                .collect(),
            Picker::Visibility => [Visibility::Default, Visibility::Public, Visibility::Private]
                .into_iter()
                .map(|value| {
                    let label = match value {
                        Visibility::Default => "Default visibility",
                        Visibility::Public => "Public",
                        Visibility::Private => "Private",
                    };
                    let mut row = PickerRow::new(
                        format!("visibility-{value:?}"),
                        label,
                        PickerAction::Visibility(value),
                    );
                    row.checked = value == sheet.extras.visibility;
                    row
                })
                .collect(),
            Picker::Reminders => {
                let shown = self.form_reminder_minutes(&sheet.reminders, &sheet.calendar_key);
                let full = self.form_reminder_room(sheet) == 0;

                super::reminders::REMINDER_PRESETS
                    .into_iter()
                    .map(|minutes| {
                        let added = shown.contains(&minutes);
                        let mut row = PickerRow::new(
                            format!("reminder-preset-{minutes}"),
                            super::reminders::reminder_label(minutes),
                            PickerAction::Reminder(minutes),
                        );
                        row.checked = added;
                        row.off = if added {
                            Some("Already added")
                        } else if full {
                            Some("An event can have at most 5 reminders")
                        } else {
                            None
                        };
                        row
                    })
                    .collect()
            }
            Picker::Menu => {
                let draft = sheet.create;
                let off = |mut row: PickerRow, reason: &'static str| {
                    row.off = Some(reason);
                    row
                };
                let mut delete = PickerRow::new("menu-delete", "Delete", PickerAction::Delete);
                delete.destructive = true;
                delete.detail = Some("Del".into());
                let mut duplicate =
                    PickerRow::new("menu-duplicate", "Duplicate", PickerAction::Duplicate);
                duplicate.detail = Some("Ctrl D".into());
                let mut cut = PickerRow::new("menu-cut", "Cut", PickerAction::None);
                cut.detail = Some("Ctrl X".into());
                let mut copy = PickerRow::new("menu-copy", "Copy", PickerAction::None);
                copy.detail = Some("Ctrl C".into());
                let separator = PickerRow {
                    heading: true,
                    ..PickerRow::new("menu-separator", "", PickerAction::None)
                };
                vec![
                    off(cut, "Copy and Cut are not available yet"),
                    off(copy, "Copy and Cut are not available yet"),
                    if draft || !self.can_write(&sheet.base) {
                        off(duplicate, "Save the event first")
                    } else {
                        duplicate
                    },
                    separator,
                    if draft || !self.can_write(&sheet.base) {
                        off(delete, "Save the event first")
                    } else {
                        delete
                    },
                ]
            }
            Picker::Date { .. } | Picker::CustomRepeat => Vec::new(),
        }
    }

    fn sheet_is_series_occurrence(&self, sheet: &EventSheet) -> bool {
        !sheet.create && self.snapshot.recurring.contains(&sheet.base.event_id)
    }

    /// The calendars grouped by account, the chosen one checked. An existing event can only move
    /// inside its account.
    fn calendar_rows(&self, sheet: &EventSheet) -> Vec<PickerRow> {
        let home = split_calendar_key(&sheet.base.calendar_id).map(|(account, _)| account);
        let mut rows = Vec::new();
        for account in &self.snapshot.accounts {
            let calendars: Vec<_> = account
                .calendars
                .iter()
                .filter(|calendar| self.writable_calendars().any(|w| w.key == calendar.key))
                .collect();
            if calendars.is_empty() {
                continue;
            }
            rows.push(PickerRow {
                heading: true,
                ..PickerRow::new(
                    format!("account-{}", account.account_id),
                    account.email.clone(),
                    PickerAction::None,
                )
            });
            for calendar in calendars {
                let mut row = PickerRow::new(
                    format!("pick-{}", calendar.key),
                    calendar.summary.clone(),
                    PickerAction::Calendar(calendar.key.clone()),
                );
                row.checked = calendar.key == sheet.calendar_key;
                if !sheet.create && Some(account.account_id.as_str()) != home {
                    row.off = Some("An event cannot move to another account");
                } else if !sheet.create && self.snapshot.recurring.contains(&sheet.base.event_id) {
                    row.off = Some("An occurrence of a repeating event cannot move");
                }
                rows.push(row);
            }
        }

        rows
    }

    /// Up and down move the highlight of the open list; true when the key was used.
    pub(super) fn picker_key(&mut self, event: &KeyDownEvent, context: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "up" | "down") {
            return false;
        }
        let Some(sheet) = &self.sheet else {
            return false;
        };
        let Some(picker) = &sheet.extras.picker else {
            return false;
        };
        let rows = self.picker_rows(picker, context);
        if rows.is_empty() {
            return false;
        }
        let selectable: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.heading)
            .map(|(index, _)| index)
            .collect();
        let position = selectable
            .iter()
            .position(|index| *index >= picker.index)
            .unwrap_or(0);
        let next = if key == "down" {
            (position + usize::from(picker.navigated)).min(selectable.len() - 1)
        } else {
            position.saturating_sub(1)
        };
        let target = selectable[next];
        if let Some(picker) = self
            .sheet
            .as_mut()
            .and_then(|sheet| sheet.extras.picker.as_mut())
        {
            picker.index = target;
            picker.navigated = true;
            picker.scroll.scroll_to_item(target.saturating_sub(2));
        }
        context.notify();

        true
    }

    /// Enter after the arrows picked a row: true when it did, so Enter does not also save.
    pub(super) fn picker_enter(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        let navigated = self
            .sheet
            .as_ref()
            .and_then(|sheet| sheet.extras.picker.as_ref())
            .is_some_and(|picker| picker.navigated);
        if navigated {
            self.pick_highlighted(window, context);
        }

        navigated
    }

    pub(super) fn pick_highlighted(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(picker) = self
            .sheet
            .as_ref()
            .and_then(|sheet| sheet.extras.picker.as_ref())
        else {
            return;
        };
        let rows = self.picker_rows(picker, context);
        if let Some(row) = rows
            .get(picker.index)
            .filter(|row| !row.heading && row.off.is_none())
        {
            let action = row.action.clone();
            self.pick(action, window, context);
        }
    }

    /// Enter in a picker's own field: the first zone, a pasted link or the custom repeat.
    fn picker_input_enter(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(kind) = self
            .sheet
            .as_ref()
            .and_then(|sheet| sheet.extras.picker.as_ref())
            .map(|picker| picker.kind)
        else {
            return;
        };
        match kind {
            Picker::Zone => self.pick_highlighted(window, context),
            Picker::Conference => self.paste_conference_link(window, context),
            Picker::CustomRepeat => self.apply_custom_repeat(context),
            _ => (),
        }
    }

    fn picker_error(&mut self, message: String, context: &mut Context<Self>) {
        if let Some(picker) = self
            .sheet
            .as_mut()
            .and_then(|sheet| sheet.extras.picker.as_mut())
        {
            picker.error = Some(message);
        }
        context.notify();
    }

    /// A row was chosen.
    pub(super) fn pick(
        &mut self,
        action: PickerAction,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let year = Utc::now().with_timezone(&self.timezone).year();
        match action {
            PickerAction::Time { end, minutes } => self.set_time(end, minutes, window, context),
            PickerAction::Zone(id) => {
                if let (Some(sheet), Ok(zone)) = (&mut self.sheet, id.parse::<Tz>()) {
                    sheet.extras.zone = zone;
                }
            }
            PickerAction::Preset(RepeatPreset::Custom) => {
                if let Some(picker) = self
                    .sheet
                    .as_mut()
                    .and_then(|sheet| sheet.extras.picker.as_mut())
                {
                    picker.kind = Picker::CustomRepeat;
                    picker.error = None;
                    picker.index = 0;
                }
                return context.notify();
            }
            PickerAction::Preset(preset) => {
                let Some(date) = self.sheet.as_ref().map(|sheet| {
                    parse_date(&text_of(&sheet.date, context), year).unwrap_or(self.date)
                }) else {
                    return;
                };
                self.set_repeat(Repeat::from_preset(preset, date));
            }
            PickerAction::AddMeet => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.extras.meet = Some(MeetChange::Add);
                }
            }
            PickerAction::PasteLink => {
                if let Some(input) = self
                    .sheet
                    .as_ref()
                    .and_then(|sheet| sheet.extras.picker.as_ref())
                    .and_then(|picker| picker.input.clone())
                {
                    input.focus_handle(context).focus(window, context);
                }
                return context.notify();
            }
            PickerAction::Calendar(key) => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.calendar_key = key;
                }
            }
            PickerAction::Availability(value) => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.extras.availability = value;
                }
            }
            PickerAction::Visibility(value) => {
                if let Some(sheet) = &mut self.sheet {
                    sheet.extras.visibility = value;
                }
            }
            PickerAction::Reminder(minutes) => self.add_form_reminder(minutes, context),
            PickerAction::Duplicate => {
                let event = self.sheet.as_ref().map(|sheet| sheet.base.clone());
                self.close_picker(context);
                if let Some(event) = event {
                    self.duplicate_event(event, window, context);
                }
                return;
            }
            PickerAction::Delete => {
                let event = self.sheet.as_ref().map(|sheet| sheet.base.clone());
                self.close_picker(context);
                if let Some(event) = event {
                    self.request_delete(event, context);
                }
                return;
            }
            PickerAction::None => {}
        }
        self.close_picker(context);
    }

    /// The chosen repeat; on an occurrence it applies to the series, which the sheet then says.
    fn set_repeat(&mut self, repeat: Repeat) {
        let occurrence = self
            .sheet
            .as_ref()
            .is_some_and(|sheet| self.sheet_is_series_occurrence(sheet));
        if let Some(sheet) = &mut self.sheet {
            sheet.extras.repeat = Some(repeat);
            if occurrence {
                sheet.extras.scope = EditScope::AllInSeries;
            }
        }
    }

    pub(super) fn apply_custom_repeat(&mut self, context: &mut Context<Self>) {
        let year = Utc::now().with_timezone(&self.timezone).year();
        let Some(sheet) = &self.sheet else {
            return;
        };
        let Some(picker) = &sheet.extras.picker else {
            return;
        };
        let date = parse_date(&text_of(&sheet.date, context), year).unwrap_or(self.date);
        let until = picker
            .input
            .as_ref()
            .and_then(|input| parse_date(&text_of(input, context), year));
        match picker.custom.to_repeat(date, until) {
            Ok(repeat) => {
                self.set_repeat(repeat);
                self.close_picker(context);
            }
            Err(message) => self.picker_error(message, context),
        }
    }

    /// Changes the custom builder under the open picker.
    pub(super) fn edit_custom_repeat(
        &mut self,
        change: impl FnOnce(&mut CustomRepeat),
        context: &mut Context<Self>,
    ) {
        if let Some(picker) = self
            .sheet
            .as_mut()
            .and_then(|sheet| sheet.extras.picker.as_mut())
        {
            change(&mut picker.custom);
            picker.error = None;
        }
        context.notify();
    }

    pub(super) fn toggle_custom_weekday(
        &mut self,
        day: chrono::Weekday,
        context: &mut Context<Self>,
    ) {
        self.edit_custom_repeat(
            |custom| {
                if let Some(at) = custom.weekdays.iter().position(|listed| *listed == day) {
                    if custom.weekdays.len() > 1 {
                        custom.weekdays.remove(at);
                    }
                } else {
                    custom.weekdays.push(day);
                }
            },
            context,
        );
    }

    /// The repeat row's text: what the sheet will save, else the series' rule, else none.
    pub(super) fn repeat_text(&self, sheet: &EventSheet, context: &App) -> String {
        let year = Utc::now().with_timezone(&self.timezone).year();
        let date = parse_date(&text_of(&sheet.date, context), year).unwrap_or(self.date);

        match sheet
            .extras
            .repeat
            .clone()
            .or_else(|| self.series_repeat_of(sheet))
        {
            Some(repeat) => match repeat.preset(date) {
                RepeatPreset::Custom => repeat.label(),
                preset => sheet_pick::preset_label(preset, date),
            },
            None => "Does not repeat".to_owned(),
        }
    }

    pub(super) fn move_picker_month(&mut self, months: i32, context: &mut Context<Self>) {
        if let Some(picker) = self
            .sheet
            .as_mut()
            .and_then(|sheet| sheet.extras.picker.as_mut())
        {
            picker.month = shift_month(picker.month, months);
        }
        context.notify();
    }

    /// A day of the mini month: the date field (and, for a span, its end) follows.
    pub(super) fn pick_date(
        &mut self,
        end: bool,
        date: NaiveDate,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let year = Utc::now().with_timezone(&self.timezone).year();
        let Some(sheet) = &self.sheet else {
            return;
        };
        let spans = sheet.multi_day || sheet.all_day;
        let start = parse_date(&text_of(&sheet.date, context), year);
        let finish = parse_date(&text_of(&sheet.end_date, context), year);
        let (date_input, end_input) = (sheet.date.clone(), sheet.end_date.clone());
        let set = |input: &Entity<InputState>,
                   day: NaiveDate,
                   window: &mut Window,
                   context: &mut Context<Self>| {
            input.update(context, |state, context| {
                state.set_value(date_text(day, year), window, context)
            });
        };
        if end {
            set(&end_input, date, window, context);
        } else {
            set(&date_input, date, window, context);
            // The end keeps its distance from the start while it is shown.
            if spans && let (Some(start), Some(finish)) = (start, finish) {
                set(&end_input, date + (finish - start), window, context);
            }
        }
        self.close_picker(context);
    }

    /// A time of the list. Moving the start keeps the length of a same-day event.
    fn set_time(
        &mut self,
        end: bool,
        minutes: u32,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let clock = self.preferences.clock;
        let Some(sheet) = &self.sheet else {
            return;
        };
        let (start_input, end_input) = (sheet.start.clone(), sheet.end.clone());
        let length = match (
            parse_time(&text_of(&sheet.start, context)),
            parse_time(&text_of(&sheet.end, context)),
        ) {
            (Some(start), Some(finish)) if finish > start && !sheet.multi_day => {
                Some(finish - start)
            }
            _ => None,
        };
        let target = if end { &end_input } else { &start_input };
        target.update(context, |state, context| {
            state.set_value(time_text(clock, minutes), window, context)
        });
        if !end && let Some(length) = length {
            let shifted = (minutes + length).min(24 * 60 - 1);
            end_input.update(context, |state, context| {
                state.set_value(time_text(clock, shifted), window, context)
            });
        }
    }

    // ---- guests ----

    /// The typed addresses become guests; a problem stays under the field with the text.
    pub(super) fn commit_guest_input(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        if sheet.extras.guests_locked.is_some() {
            return;
        }
        let text = text_of(&sheet.extras.guest_input, context);
        let mut problem = None;
        for typed in parse_guest_emails(&text) {
            let listed: Vec<&str> = sheet
                .extras
                .guests
                .iter()
                .map(|guest| guest.email.as_str())
                .collect();
            if let Some(reason) = guest_problem(&typed, &listed, sheet.extras.guests.len()) {
                problem = Some(reason);
                break;
            }
            sheet.extras.guests.push(plain_guest(typed, None));
        }
        sheet.extras.guest_error = problem.clone();
        if problem.is_none() {
            sheet.extras.guest_input.update(context, |state, context| {
                state.set_value("", window, context)
            });
        }
        context.notify();
    }

    /// A comma, semicolon or space ends an address.
    fn guest_text_changed(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        sheet.extras.guest_error = None;
        let text = text_of(&sheet.extras.guest_input, context);
        if text.ends_with([',', ';', ' ']) && !text.trim().is_empty() {
            self.commit_guest_input(window, context);
        } else {
            context.notify();
        }
    }

    pub(super) fn add_suggested_guest(
        &mut self,
        email: String,
        name: Option<String>,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        let listed: Vec<&str> = sheet
            .extras
            .guests
            .iter()
            .map(|guest| guest.email.as_str())
            .collect();
        match guest_problem(&email, &listed, sheet.extras.guests.len()) {
            Some(reason) => sheet.extras.guest_error = Some(reason),
            None => {
                sheet.extras.guests.push(plain_guest(email, name));
                sheet.extras.guest_error = None;
                sheet.extras.guest_input.update(context, |state, context| {
                    state.set_value("", window, context)
                });
            }
        }
        context.notify();
    }

    pub(super) fn remove_guest(&mut self, email: &str, context: &mut Context<Self>) {
        if let Some(sheet) = &mut self.sheet
            && sheet.extras.guests_locked.is_none()
        {
            sheet
                .extras
                .guests
                .retain(|guest| guest.organizer || !guest.email.eq_ignore_ascii_case(email));
            sheet.extras.guest_error = None;
        }
        context.notify();
    }

    // ---- links and the call ----

    pub(super) fn open_link_input(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let input =
            context.new(|context| InputState::new(window, context).placeholder("Paste a link"));
        context
            .subscribe_in(&input, window, |app, _, event: &InputEvent, _, context| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    app.commit_link(context);
                }
            })
            .detach();
        input.focus_handle(context).focus(window, context);
        if let Some(sheet) = &mut self.sheet {
            sheet.extras.link_input = Some(input);
            sheet.extras.link_error = None;
        }
        context.notify();
    }

    pub(super) fn commit_link(&mut self, context: &mut Context<Self>) {
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        let Some(input) = sheet.extras.link_input.clone() else {
            return;
        };
        let text = text_of(&input, context).trim().to_owned();
        if text.is_empty() {
            sheet.extras.link_input = None;
        } else if !is_link(&text) {
            sheet.extras.link_error =
                Some("Paste a link that starts with http:// or https://.".into());
        } else {
            if !sheet.extras.links.contains(&text) {
                sheet.extras.links.push(text);
            }
            sheet.extras.link_input = None;
            sheet.extras.link_error = None;
        }
        context.notify();
    }

    pub(super) fn remove_link(&mut self, index: usize, context: &mut Context<Self>) {
        if let Some(sheet) = &mut self.sheet
            && index < sheet.extras.links.len()
        {
            sheet.extras.links.remove(index);
        }
        context.notify();
    }

    /// A pasted meeting link goes into the location, where Google shows it.
    fn paste_conference_link(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let Some(sheet) = &self.sheet else {
            return;
        };
        let Some(input) = sheet
            .extras
            .picker
            .as_ref()
            .and_then(|picker| picker.input.clone())
        else {
            return;
        };
        let text = text_of(&input, context).trim().to_owned();
        if !is_link(&text) {
            return self.picker_error(
                "Paste a link that starts with http:// or https://.".into(),
                context,
            );
        }
        sheet.location.clone().update(context, |state, context| {
            state.set_value(text, window, context)
        });
        self.close_picker(context);
    }

    /// Takes the pending Meet back, or asks to remove the one the event has.
    pub(super) fn remove_meet(&mut self, context: &mut Context<Self>) {
        let has_call = self.sheet.as_ref().is_some_and(|sheet| {
            self.snapshot
                .event_details(&sheet.base.event_id)
                .meet_link
                .is_some()
        });
        if let Some(sheet) = &mut self.sheet {
            sheet.extras.meet = match (sheet.extras.meet, has_call) {
                (Some(MeetChange::Add), _) => None,
                (_, true) => Some(MeetChange::Remove),
                _ => None,
            };
        }
        context.notify();
    }

    // ---- saving ----

    /// Everything the save carries beyond the plain fields.
    pub(super) fn event_extras(
        &self,
        sheet: &EventSheet,
        reminders: Option<brief_model::EventReminders>,
    ) -> EventExtras {
        let extras = &sheet.extras;

        EventExtras {
            reminders,
            attendees: (extras.guests != extras.guests_opened).then(|| extras.guests.clone()),
            repeat: extras.repeat.clone(),
            meet: extras.meet,
            availability: (extras.availability != extras.availability_opened)
                .then_some(extras.availability),
            visibility: (extras.visibility != extras.visibility_opened)
                .then_some(extras.visibility),
            send_updates: extras.send,
            scope: extras.scope,
        }
    }

    /// Whether this save would tell guests something, so the sheet asks first.
    pub(super) fn needs_send_prompt(&self, sheet: &EventSheet, fields_changed: bool) -> bool {
        let extras = &sheet.extras;

        extras.invited().next().is_some()
            && (sheet.create
                || fields_changed
                || extras.guests != extras.guests_opened
                || extras.meet.is_some()
                || extras.repeat.is_some())
    }

    /// The move to another calendar of the same account, for an existing event.
    pub(super) fn move_request(
        &self,
        sheet: &EventSheet,
        operation_id: String,
    ) -> Option<MoveRequest> {
        let (account_id, calendar_id, event_id) =
            super::writes::split_owned(&sheet.base.event_id).ok()?;
        let (_, destination) = split_calendar_key(&sheet.calendar_key)?;

        Some(MoveRequest {
            account_id,
            calendar_id,
            destination_calendar_id: destination.to_owned(),
            operation_id,
            event_id,
            expected_revision: sheet.base.revision,
            send_updates: sheet.extras.send.unwrap_or(SendUpdates::None),
        })
    }
}

fn plain_guest(email: String, display_name: Option<String>) -> Attendee {
    Attendee::invitee(&email, display_name.as_deref())
}

/// The suggestions under the guest field for what is typed, without guests already listed.
pub(super) fn guest_suggestions(
    shell: &Shell,
    sheet: &EventSheet,
    typed: &str,
) -> Vec<(String, Option<String>)> {
    let Some((account_id, _)) = split_calendar_key(&sheet.calendar_key) else {
        return Vec::new();
    };

    shell
        .snapshot
        .attendee_suggestions(account_id, typed, 8)
        .into_iter()
        .filter(|guest| {
            !sheet
                .extras
                .guests
                .iter()
                .any(|listed| listed.email.eq_ignore_ascii_case(&guest.email))
        })
        .take(5)
        .map(|guest| (guest.email.clone(), guest.display_name.clone()))
        .collect()
}

impl Shell {
    /// The places the location card lists: empty unless the field is focused, no list card is open
    /// and the event can be edited.
    pub(super) fn location_places(&self, window: &Window, context: &App) -> Vec<String> {
        let Some(sheet) = &self.sheet else {
            return Vec::new();
        };
        if sheet.extras.picker.is_some()
            || !(sheet.create || self.can_write(&sheet.base))
            || !sheet
                .location
                .read(context)
                .focus_handle(context)
                .is_focused(window)
        {
            return Vec::new();
        }
        let typed = sheet.location.read(context).value().to_string();

        location_suggestions(self, sheet, &typed)
    }

    /// Closes the location card by taking the focus off its field; true when it was open.
    pub(super) fn close_location_card(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        if self.location_places(window, context).is_empty() {
            return false;
        }
        if let Some(sheet) = &mut self.sheet {
            sheet.location_navigated = false;
            sheet.location_index = 0;
        }
        self.focus.focus(window, context);
        context.notify();

        true
    }

    /// Up and Down move the highlight of the open location card; true when the key was used.
    pub(super) fn location_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        context: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "up" | "down") {
            return false;
        }
        let count = self.location_places(window, context).len();
        let Some(sheet) = self.sheet.as_mut().filter(|_| count > 0) else {
            return false;
        };
        sheet.location_index = match (sheet.location_navigated, key) {
            (false, _) => 0,
            (true, "down") => (sheet.location_index + 1).min(count - 1),
            (true, _) => sheet.location_index.saturating_sub(1),
        };
        sheet.location_navigated = true;
        context.notify();

        true
    }

    /// Enter after the arrows picked the highlighted place: true when it did, so Enter does not
    /// also save.
    pub(super) fn location_enter(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        let places = self.location_places(window, context);
        let Some(sheet) = self.sheet.as_mut() else {
            return false;
        };
        if !sheet.location_navigated || places.is_empty() {
            return false;
        }
        let chosen = places[sheet.location_index.min(places.len() - 1)].clone();
        sheet.location_navigated = false;
        sheet.location_index = 0;
        self.use_location(chosen, window, context);

        true
    }
}

/// The places under the location field for what is typed.
pub(super) fn location_suggestions(shell: &Shell, sheet: &EventSheet, typed: &str) -> Vec<String> {
    let Some((account_id, _)) = split_calendar_key(&sheet.calendar_key) else {
        return Vec::new();
    };

    shell
        .snapshot
        .location_suggestions(account_id, typed, 6)
        .into_iter()
        .map(|place| place.location.clone())
        .filter(|place| !place.eq_ignore_ascii_case(typed.trim()))
        .take(5)
        .collect()
}

/// The description as saved for the text and links of the sheet.
pub(super) fn saved_description(text: &str, links: &[String]) -> String {
    compose_description(text, links)
}
