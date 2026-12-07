use super::*;
use crate::widgets::{disabled_because, icon, menu_item, primary_button};

impl Shell {
    pub(super) fn show_details(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        // A plain click shows the clicked event: an open editor (of another event) and the
        // floating layers give way to it.
        self.close_calendar_layers();
        self.calendar_menu = None;
        self.editor = None;
        self.event_anchor.set(None);
        self.selected = Some(event);
        context.notify();
    }

    /// Calendar name and account email for a view key, for the details popover and the editor.
    pub(super) fn calendar_parts(&self, calendar_key: &str) -> (String, String) {
        self.snapshot
            .accounts
            .iter()
            .find_map(|account| {
                account
                    .calendars
                    .iter()
                    .find(|calendar| calendar.key == calendar_key)
                    .map(|calendar| (calendar.summary.clone(), account.email.clone()))
            })
            .unwrap_or_default()
    }

    pub(super) fn details(&self, context: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected.as_ref().unwrap();
        // Show the placement while saving, not the version the popover was opened with.
        let current = self.events();
        let event = current
            .iter()
            .find(|event| event.event_id == selected.event_id)
            .unwrap_or(selected);
        let start = event.start.with_timezone(&self.timezone);
        let end = event.end.with_timezone(&self.timezone);
        let clock = self.preferences.clock;
        let gmt = timeline::gmt_label(chrono::Offset::fix(start.offset()).local_minus_utc());
        // The date on the first line; the times and the zone under it, as in the canvas.
        let (when, when_detail) = if event.all_day {
            let last_day = end.date_naive() - Duration::days(1);
            if last_day > start.date_naive() {
                (
                    format!(
                        "{} – {}",
                        start.format("%a %b %-d"),
                        last_day.format("%a %b %-d")
                    ),
                    Some("All day".to_owned()),
                )
            } else {
                (
                    start.format("%A, %B %-d").to_string(),
                    Some("All day".to_owned()),
                )
            }
        } else if start.date_naive() == end.date_naive() {
            (
                start.format("%A, %B %-d").to_string(),
                Some(format!("{} · {gmt}", clock.range(&start, &end))),
            )
        } else {
            (
                format!(
                    "{} {} – {} {}",
                    start.format("%a %b %-d"),
                    clock.compact(&start),
                    end.format("%a %b %-d"),
                    clock.compact(&end)
                ),
                Some(gmt),
            )
        };
        // An icon column and the value (with an optional small line), as in the canvas popover.
        let row = |icon_path: &'static str, value: String, detail: Option<String>| {
            div()
                .flex()
                .gap(px(12.0))
                .text_size(px(13.0))
                .line_height(px(18.0))
                .child(
                    div()
                        .mt(px(1.0))
                        .child(crate::widgets::icon(icon_path, 16.0, p().muted)),
                )
                .child(div().flex_1().min_w_0().child(value).when_some(
                    detail,
                    |element, detail| {
                        element.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(rgb(p().muted))
                                .child(detail),
                        )
                    },
                ))
        };

        let saving = self.is_saving(&event.event_id);
        let writable = self.can_write(event);
        let (edit, edit_icon, delete) = (event.clone(), event.clone(), event.clone());
        let (add_location, add_description) = (event.clone(), event.clone());
        let (calendar_name, calendar_email) = self.calendar_parts(&event.calendar_id);
        let palette = p();
        // An empty field of a writable event reads as an invitation that opens the editor.
        let add_row = |id: &'static str,
                       icon_path: &'static str,
                       label: &'static str,
                       target: CalendarEvent| {
            row(icon_path, label.to_owned(), None)
                .id(id)
                .cursor_pointer()
                .on_click(context.listener(move |app, _, window, context| {
                    app.open_editor(target.clone(), false, window, context)
                }))
        };

        popover(
            div()
                .child(
                    div()
                        .h(px(6.0))
                        .bg(rgb(crate::theme::tone(event.color))),
                )
                .child(
                    div()
                        .px(px(16.0))
                        .pt(px(14.0))
                        .pb(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(17.0))
                                        .line_height(px(22.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(event.title.clone()),
                                )
                                .when(writable && !saving, |element| {
                                    element.child(
                                        nav_button("edit-event-icon", "icons/pencil.svg", 16.0)
                                            .on_click(context.listener(
                                                move |app, _, window, context| {
                                                    app.open_editor(
                                                        edit_icon.clone(),
                                                        false,
                                                        window,
                                                        context,
                                                    )
                                                },
                                            )),
                                    )
                                })
                                .child(nav_button("close-editor", "icons/x.svg", 16.0).on_click(
                                    context.listener(|app, _, window, context| {
                                        app.selected = None;
                                        app.focus.focus(window, context);
                                        context.notify();
                                    }),
                                )),
                        )
                        .child(row("icons/clock.svg", when, when_detail))
                        .when(!event.all_day && event.revision >= 0, |element| {
                            let (text, follows) = self.event_reminder_summary(event);

                            element.child(
                                row(
                                    "icons/bell.svg",
                                    text,
                                    follows.then(|| "Follows the calendar's defaults".to_owned()),
                                )
                                .id("event-reminders"),
                            )
                        })
                        .when(!event.location.is_empty(), |element| {
                            element.child(row("icons/map-pin.svg", event.location.clone(), None))
                        })
                        .when(event.location.is_empty() && writable, |element| {
                            element.child(add_row(
                                "add-location",
                                "icons/map-pin.svg",
                                "Add location",
                                add_location,
                            ))
                        })
                        .when(!event.description.is_empty(), |element| {
                            element.child(row(
                                "icons/text-align-start.svg",
                                event.description.clone(),
                                None,
                            ))
                        })
                        .when(event.description.is_empty() && writable, |element| {
                            element.child(add_row(
                                "add-description",
                                "icons/text-align-start.svg",
                                "Add description",
                                add_description,
                            ))
                        })
                        .child(
                            div()
                                .flex()
                                .gap(px(12.0))
                                .text_size(px(13.0))
                                .line_height(px(18.0))
                                .child(
                                    div()
                                        .mt(px(3.0))
                                        .mx(px(2.0))
                                        .size(px(12.0))
                                        .flex_shrink_0()
                                        .rounded(px(4.0))
                                        .bg(rgb(crate::theme::tone(event.color))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(calendar_email)
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(rgb(palette.muted))
                                                .child(calendar_name),
                                        ),
                                ),
                        )
                        .when(
                            self.snapshot.recurring.contains(&event.event_id),
                            |element| element.child(note(RECURRING_NOTE, palette.muted)),
                        )
                        .when(!writable, |element| {
                            element.child(
                                div()
                                    .id("event-read-only")
                                    .debug_selector(|| "event-read-only".into())
                                    .child(crate::widgets::banner_with(
                                        crate::widgets::Tone::Info,
                                        "icons/info.svg",
                                        brief_sync::WriteError::ReadOnly.to_string(),
                                    )),
                            )
                        })
                        .when(saving, |element| {
                            element.child(note(
                                if self
                                    .writes
                                    .iter()
                                    .any(|write| write.unknown && write.event_key == event.event_id)
                                {
                                    "This change may have been saved. Waiting for Google to confirm."
                                } else {
                                    "Saving…"
                                },
                                palette.muted,
                            ))
                        })
                        .when(writable && !saving, |element| {
                            element.child(
                                div()
                                    .mt(px(2.0))
                                    .flex()
                                    .gap_2()
                                    .child(primary_button("edit-event", "Edit").on_click(
                                        context.listener(move |app, _, window, context| {
                                            app.open_editor(edit.clone(), false, window, context)
                                        }),
                                    ))
                                    .child(
                                        crate::widgets::button("delete-event", "Delete")
                                            .text_color(rgb(palette.destructive))
                                            .font_weight(FontWeight::MEDIUM)
                                            .on_click(context.listener(
                                                move |app, _, _, context| {
                                                    app.request_delete(delete.clone(), context)
                                                },
                                            )),
                                    ),
                            )
                        }),
                ),
        )
    }
}

/// Width and height of the event menu in the canvas.
const EVENT_MENU_WIDTH: f32 = 232.0;
const EVENT_MENU_HEIGHT: f32 = 270.0;

pub(super) struct EventMenu {
    pub(super) event: CalendarEvent,
    position: Point<Pixels>,
}

/// Left and top of a menu `size` opened at `position` inside `viewport`: at the pointer, moved
/// back inside the window with an 8 px margin when it would overflow.
pub(super) fn menu_origin(
    position: (f32, f32),
    size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let clamp = |at: f32, length: f32, limit: f32| at.min(limit - length - 8.0).max(8.0);

    (
        clamp(position.0, size.0, viewport.0),
        clamp(position.1, size.1, viewport.1),
    )
}

impl Shell {
    pub(super) fn open_event_menu(
        &mut self,
        event: CalendarEvent,
        position: Point<Pixels>,
        context: &mut Context<Self>,
    ) {
        // The editor is drawn only while an event is selected: leaving it open but unselected
        // would hide a form with unsaved text, so a right click waits until it is closed.
        if self.editor.is_some() {
            return;
        }
        self.gesture = None;
        self.selected = None;
        self.event_menu = Some(EventMenu { event, position });
        context.notify();
    }

    /// The keys the open event menu shows: Ctrl+D duplicates, Delete deletes. True when used.
    pub(super) fn event_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &self.event_menu else {
            return false;
        };
        let target = menu.event.clone();
        let keystroke = &event.keystroke;
        if keystroke.key == "d" && keystroke.modifiers.control {
            self.event_menu = None;
            if self.writable_calendars().next().is_some() {
                self.duplicate_event(target, window, context);
            }
        } else if keystroke.key == "delete" && !keystroke.modifiers.modified() {
            self.event_menu = None;
            if self.can_write(&target) {
                self.request_delete(target, context);
            }
        } else {
            return false;
        }
        context.notify();

        true
    }

    /// A copy of `event` in the editor as a new event; nothing is written until it is saved.
    pub(super) fn duplicate_event(
        &mut self,
        event: CalendarEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        let mut copy = event;
        copy.event_id = uuid::Uuid::new_v4().to_string();
        copy.revision = -1;
        copy.read_only = false;
        if !self
            .writable_calendars()
            .any(|calendar| calendar.key == copy.calendar_id)
        {
            let fallback = self
                .writable_calendars()
                .next()
                .map(|calendar| (calendar.key.clone(), calendar.color));
            match fallback {
                Some((calendar_key, color)) => {
                    copy.calendar_id = calendar_key;
                    copy.color = color;
                }
                None => {
                    self.write_notice = Some(
                        "Connect a Google account with calendar editing access in Settings to create events."
                            .into(),
                    );
                    return context.notify();
                }
            }
        }
        self.open_editor(copy, true, window, context);
    }

    /// The canvas' event menu: colours, Block on calendar, Cut, Copy, Duplicate and Delete. Only
    /// Duplicate and Delete have a Google write path; the rest is drawn and never pressed.
    pub(super) fn event_menu_view(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu = self.event_menu.as_ref().unwrap();
        let palette = p();
        let viewport = window.viewport_size();
        let (left, top) = menu_origin(
            (f32::from(menu.position.x), f32::from(menu.position.y)),
            (EVENT_MENU_WIDTH, EVENT_MENU_HEIGHT),
            (f32::from(viewport.width), f32::from(viewport.height)),
        );
        let writable = self.can_write(&menu.event);
        let can_create = self.writable_calendars().next().is_some();
        let (duplicate, delete) = (menu.event.clone(), menu.event.clone());
        let color_event = menu.event.clone();
        let selected_color = self.snapshot.event_color_id(&menu.event.event_id);
        let separator = || div().h(px(1.0)).my(px(2.0)).bg(rgb(palette.border));
        // A 36 px row with an 18 px icon and the key in semibold muted text.
        let item =
            |id: &'static str, icon_path: &'static str, label: &'static str, key: &'static str| {
                menu_item(id, label, None, None)
                    .relative()
                    .h(px(36.0))
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.muted))
                            .child(key),
                    )
                    .child(
                        icon(icon_path, 18.0, palette.muted)
                            .absolute()
                            .left(px(10.0))
                            .top(px(9.0)),
                    )
                    .pl(px(40.0))
            };
        let off = |row: Stateful<Div>| disabled_because(row, "Copy and Cut are not available yet");

        div()
            .id("event-menu-layer")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                context.listener(|app, _, window, context| app.dismiss_floating(window, context)),
            )
            .on_mouse_down(
                MouseButton::Right,
                context.listener(|app, _, window, context| app.dismiss_floating(window, context)),
            )
            .on_scroll(
                context.listener(|app, _, window, context| app.dismiss_floating(window, context)),
            )
            .child(
                crate::widgets::menu()
                    .id("event-menu")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(EVENT_MENU_WIDTH))
                    .p(px(8.0))
                    .rounded(px(crate::theme::RADIUS_XL))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .on_mouse_down(MouseButton::Right, |_, _, context| {
                        context.stop_propagation()
                    })
                    .child(
                        div()
                            .id("event-menu-colors")
                            .flex()
                            .flex_wrap()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .pt(px(8.0))
                            .pb(px(10.0))
                            .children(brief_model::EVENT_COLORS.iter().map(|color| {
                                let target = color_event.clone();
                                let id: &'static str = color.color_id;
                                let swatch = super::colors::swatch(
                                    format!("event-color-{id}").into(),
                                    color,
                                    selected_color == Some(id),
                                    18.0,
                                );
                                if writable {
                                    swatch.on_click(context.listener(move |app, _, _, context| {
                                        app.event_menu = None;
                                        app.choose_event_color(&target, Some(id), context);
                                    }))
                                } else {
                                    swatch.opacity(0.4)
                                }
                            })),
                    )
                    .when(writable && selected_color.is_some(), |menu| {
                        let target = color_event.clone();

                        menu.child(
                            menu_item(
                                "event-menu-color-reset",
                                "Use the calendar colour",
                                None,
                                None,
                            )
                            .on_click(context.listener(
                                move |app, _, _, context| {
                                    app.event_menu = None;
                                    app.choose_event_color(&target, None, context);
                                },
                            )),
                        )
                    })
                    .child(separator())
                    .child({
                        let row = item(
                            "event-menu-duplicate",
                            "icons/copy-plus.svg",
                            "Duplicate",
                            "Ctrl D",
                        );
                        if can_create {
                            row.on_click(context.listener(move |app, _, window, context| {
                                app.event_menu = None;
                                app.duplicate_event(duplicate.clone(), window, context);
                            }))
                        } else {
                            off(row)
                        }
                    })
                    .child(off(item(
                        "event-menu-cut",
                        "icons/square-dashed.svg",
                        "Cut",
                        "Ctrl X",
                    )))
                    .child(off(item(
                        "event-menu-copy",
                        "icons/copy.svg",
                        "Copy",
                        "Ctrl C",
                    )))
                    .child(separator())
                    .child({
                        let row = menu_item("event-menu-delete", "Delete", None, None)
                            .relative()
                            .h(px(36.0))
                            .pl(px(40.0))
                            .text_color(rgb(palette.destructive))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Del"),
                            )
                            .child(
                                icon("icons/trash.svg", 18.0, palette.destructive)
                                    .absolute()
                                    .left(px(10.0))
                                    .top(px(9.0)),
                            );
                        if writable {
                            row.on_click(context.listener(move |app, _, _, context| {
                                app.event_menu = None;
                                app.request_delete(delete.clone(), context);
                            }))
                        } else {
                            disabled_because(row, "This calendar is read-only")
                        }
                    }),
            )
    }
}

#[cfg(test)]
mod menu_tests {
    use super::menu_origin;
    use core::prelude::v1::test;

    #[test]
    fn the_event_menu_opens_at_the_pointer_and_stays_inside_the_window() {
        assert_eq!(
            menu_origin((100.0, 120.0), (296.0, 255.0), (960.0, 600.0)),
            (100.0, 120.0)
        );
        // Near the right and bottom edges it moves back inside, 8 px from the edge.
        assert_eq!(
            menu_origin((900.0, 500.0), (296.0, 255.0), (960.0, 600.0)),
            (656.0, 337.0)
        );
        // A window smaller than the menu pins it to the top-left margin.
        assert_eq!(
            menu_origin((50.0, 50.0), (296.0, 255.0), (200.0, 200.0)),
            (8.0, 8.0)
        );
    }
}
