//! The reminders of an event in the form: "10 minutes before" rows, the preset list of the
//! reminders picker (`Picker::Reminders`), and what Google allows (5 popups).
//!
//! An event either follows its calendar's defaults or lists its own reminders. The form keeps
//! `None` until the user changes something, so saving an untouched form never turns defaults into
//! an own list.

use super::*;
use crate::theme::RADIUS_MD;
use crate::widgets::{icon, tip};
use brief_model::{EventReminders, FALLBACK_POPUP_MINUTES, MAX_REMINDER_OVERRIDES};

/// The menu's presets, in minutes before the start.
pub(super) const REMINDER_PRESETS: [u32; 6] = [0, 5, 10, 30, 60, 1440];

fn plural(count: u32, unit: &str) -> String {
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// "At start of event", "10 minutes before", "1 hour before", "2 days before".
pub(super) fn reminder_label(minutes: u32) -> String {
    if minutes == 0 {
        return "At start of event".into();
    }
    let amount = if minutes.is_multiple_of(10_080) {
        plural(minutes / 10_080, "week")
    } else if minutes.is_multiple_of(1_440) {
        plural(minutes / 1_440, "day")
    } else if minutes.is_multiple_of(60) {
        plural(minutes / 60, "hour")
    } else if minutes > 60 {
        format!(
            "{} {}",
            plural(minutes / 60, "hour"),
            plural(minutes % 60, "minute")
        )
    } else {
        plural(minutes, "minute")
    };

    format!("{amount} before")
}

/// The bright part and the muted part of a reminder: ("1 hour", "before"); "At start of event"
/// has no tail.
pub(super) fn reminder_parts(minutes: u32) -> (String, String) {
    let label = reminder_label(minutes);
    match label.strip_suffix(" before") {
        Some(amount) => (amount.to_owned(), "before".to_owned()),
        None => (label, String::new()),
    }
}

/// `minutes` added to a list, longest first and without repeats.
pub(super) fn with_lead(mut minutes: Vec<u32>, added: u32) -> Vec<u32> {
    if !minutes.contains(&added) {
        minutes.push(added);
    }
    minutes.sort_unstable_by(|first, second| second.cmp(first));

    minutes
}

/// The reminders of the form: a list of its own or `None` while it follows the calendar.
pub(super) struct ReminderForm {
    pub own: Option<Vec<u32>>,
    pub error: Option<String>,
}

impl ReminderForm {
    /// For an existing event: its own list when it has one; a new or default-following event is
    /// left untouched.
    pub(super) fn for_event(reminders: &EventReminders) -> Self {
        Self {
            own: match reminders {
                EventReminders::Custom(_) => Some(reminders.popup_minutes()),
                EventReminders::UseCalendarDefaults => None,
            },
            error: None,
        }
    }
}

impl Shell {
    /// What the form shows now: its own list, else the calendar's default popups.
    pub(super) fn form_reminder_minutes(
        &self,
        form: &ReminderForm,
        calendar_key: &str,
    ) -> Vec<u32> {
        match &form.own {
            Some(own) => own.clone(),
            None => self
                .snapshot
                .calendar_default_reminders(calendar_key)
                .map_or_else(
                    || vec![FALLBACK_POPUP_MINUTES],
                    |defaults| EventReminders::Custom(defaults.to_vec()).popup_minutes(),
                ),
        }
    }

    /// The reminders to send with a save: `None` (leave them) while the form follows the calendar.
    pub(super) fn reminders_to_send(
        &self,
        form: &ReminderForm,
        base: &CalendarEvent,
        create: bool,
        calendar_key: &str,
    ) -> Result<Option<EventReminders>, String> {
        let Some(own) = &form.own else {
            return Ok(None);
        };
        let defaults = self
            .snapshot
            .calendar_default_reminders(calendar_key)
            .unwrap_or_default();
        let current = if create {
            EventReminders::UseCalendarDefaults
        } else {
            self.snapshot.event_reminders(&base.event_id)
        };
        let reminders = current.with_popup_minutes(own, defaults);
        reminders.validate()?;

        Ok(Some(reminders))
    }

    /// How many reminders the form can still add: the limit counts the email reminders that Brief
    /// does not show but keeps (`with_popup_minutes`), as Google does.
    pub(super) fn form_reminder_room(&self, editor: &EventSheet) -> usize {
        let defaults = self
            .snapshot
            .calendar_default_reminders(&editor.calendar_key)
            .unwrap_or_default();
        let current = if editor.create {
            EventReminders::UseCalendarDefaults
        } else {
            self.snapshot.event_reminders(&editor.base.event_id)
        };
        let hidden = match current.with_popup_minutes(&[], defaults) {
            EventReminders::Custom(emails) => emails.len(),
            EventReminders::UseCalendarDefaults => 0,
        };
        let shown = self
            .form_reminder_minutes(&editor.reminders, &editor.calendar_key)
            .len();

        MAX_REMINDER_OVERRIDES.saturating_sub(hidden + shown)
    }

    pub(super) fn add_form_reminder(&mut self, minutes: u32, context: &mut Context<Self>) {
        let Some(editor) = &self.sheet else {
            return;
        };
        let shown = self.form_reminder_minutes(&editor.reminders, &editor.calendar_key);
        let adds = !shown.contains(&minutes);
        let room = self.form_reminder_room(editor);
        let list = with_lead(shown, minutes);
        let editor = self.sheet.as_mut().unwrap();
        if adds && room == 0 {
            editor.reminders.error = Some(format!(
                "An event can have at most {MAX_REMINDER_OVERRIDES} reminders."
            ));
        } else {
            editor.reminders.own = Some(list);
            editor.reminders.error = None;
        }
        context.notify();
    }

    pub(super) fn remove_form_reminder(&mut self, minutes: u32, context: &mut Context<Self>) {
        let Some(editor) = &self.sheet else {
            return;
        };
        let mut list = self.form_reminder_minutes(&editor.reminders, &editor.calendar_key);
        list.retain(|existing| *existing != minutes);
        let editor = self.sheet.as_mut().unwrap();
        editor.reminders.own = Some(list);
        editor.reminders.error = None;
        context.notify();
    }

    /// The reminder rows of the form under its "Reminders" row: one per popup; new ones come from
    /// the picker that row opens.
    pub(super) fn reminders_editor(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let editor = self.sheet.as_ref().unwrap();
        let form = &editor.reminders;
        let shown = self.form_reminder_minutes(form, &editor.calendar_key);
        let follows = form.own.is_none();
        let row_height = 28.0;

        div()
            .id("editor-reminders")
            .debug_selector(|| "editor-reminders".into())
            .flex()
            .flex_col()
            .children(shown.iter().map(|minutes| {
                let minutes = *minutes;
                let (amount, tail) = reminder_parts(minutes);
                let group = SharedString::from(format!("reminder-row-{minutes}"));

                div()
                    .id(SharedString::from(format!("reminder-{minutes}")))
                    .debug_selector(move || format!("reminder-{minutes}"))
                    .group(group.clone())
                    .mx(px(8.0))
                    .my(px(2.0))
                    .h(px(28.0))
                    .pl(px(34.0))
                    .pr(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(transparent_black())
                    .hover(|style| style.border_color(rgb(palette.border)))
                    .child(
                        div().flex_1().child(
                            div()
                                .flex()
                                .gap(px(4.0))
                                .child(div().text_color(rgb(palette.foreground)).child(amount))
                                .when(!tail.is_empty(), |element| {
                                    element.child(div().text_color(rgb(palette.muted)).child(tail))
                                }),
                        ),
                    )
                    .child(
                        tip(
                            div()
                                .id(SharedString::from(format!("reminder-remove-{minutes}")))
                                .size(px(20.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(RADIUS_MD))
                                .cursor_pointer()
                                .invisible()
                                .group_hover(group, |style| style.visible())
                                .hover(|style| style.bg(rgb(palette.hover)))
                                .child(icon("icons/x.svg", 12.0, palette.muted)),
                            "Remove reminder",
                        )
                        .on_click(context.listener(
                            move |app, _, _, context| app.remove_form_reminder(minutes, context),
                        )),
                    )
            }))
            .when(shown.is_empty(), |element| {
                element.child(
                    div()
                        .h(px(row_height))
                        .pl(px(42.0))
                        .flex()
                        .items_center()
                        .text_color(rgb(palette.muted))
                        .child("No reminders"),
                )
            })
            .when(follows, |element| {
                element.child(
                    div()
                        .id("reminders-follow-defaults")
                        .debug_selector(|| "reminders-follow-defaults".into())
                        .pr(px(10.0))
                        .pl(px(42.0))
                        .text_size(px(11.0))
                        .text_color(rgb(palette.muted))
                        .child("Follows the calendar's defaults"),
                )
            })
            .when_some(form.error.clone(), |element, reason| {
                element.child(
                    div()
                        .id("reminder-error")
                        .debug_selector(|| "reminder-error".into())
                        .px(px(10.0))
                        .pt(px(4.0))
                        .text_size(px(11.5))
                        .text_color(rgb(palette.destructive))
                        .child(reason),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{reminder_label, with_lead};
    use core::prelude::v1::test;

    #[test]
    fn leads_read_as_the_largest_whole_unit() {
        assert_eq!(reminder_label(0), "At start of event");
        assert_eq!(reminder_label(1), "1 minute before");
        assert_eq!(reminder_label(10), "10 minutes before");
        assert_eq!(reminder_label(60), "1 hour before");
        assert_eq!(reminder_label(90), "1 hour 30 minutes before");
        assert_eq!(reminder_label(120), "2 hours before");
        assert_eq!(reminder_label(1440), "1 day before");
        assert_eq!(reminder_label(10_080), "1 week before");
    }

    #[test]
    fn a_lead_is_added_once_and_the_list_stays_longest_first() {
        assert_eq!(with_lead(vec![10], 60), vec![60, 10]);
        assert_eq!(with_lead(vec![60, 10], 10), vec![60, 10]);
        assert_eq!(with_lead(Vec::new(), 0), vec![0]);
    }
}
