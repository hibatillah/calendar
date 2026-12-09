//! The multi-row parts of the event sheet: guests, the video call, links and the scope of a save
//! that touches a repeating series.

use super::sheet_extras::{Picker, guest_suggestions};
use super::*;
use crate::widgets::{icon, tip};
use brief_model::{EditScope, MeetChange, ResponseStatus};

/// A 28 px row field of the sheet: plain data at rest, a border under the pointer.
fn plain_row(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .mx(px(8.0))
        .my(px(2.0))
        .h(px(28.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(crate::theme::RADIUS_MD))
        .border_1()
        .border_color(transparent_black())
        .hover(|style| style.border_color(rgb(p().border)))
}

fn glyph(path: &'static str) -> Div {
    div()
        .w(px(16.0))
        .flex_shrink_0()
        .flex()
        .justify_center()
        .child(icon(path, 14.0, p().muted))
}

/// A small icon button with a tooltip at the end of a row.
fn row_button(id: SharedString, path: &'static str, tooltip: &'static str) -> Stateful<Div> {
    tip(
        div()
            .id(id)
            .size(px(22.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(crate::theme::RADIUS_MD))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(p().hover)))
            .child(icon(path, 13.0, p().muted)),
        tooltip,
    )
}

impl Shell {
    /// Suggested values under a field: one 26 px row each, the muted name after the value.
    pub(super) fn suggestion_list(
        &self,
        id: &'static str,
        items: Vec<(String, Option<String>)>,
        pick: fn(&mut Shell, String, &mut Window, &mut Context<Shell>),
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();

        div()
            .id(id)
            .debug_selector(move || id.into())
            .mx(px(8.0))
            .pl(px(28.0))
            .flex()
            .flex_col()
            .children(items.into_iter().enumerate().map(|(index, (value, name))| {
                let chosen = value.clone();

                div()
                    .id(SharedString::from(format!("{id}-{index}")))
                    .h(px(26.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(crate::theme::RADIUS_MD))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .child(div().min_w_0().truncate().child(value))
                    .children(name.map(|name| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(palette.muted))
                            .child(name)
                    }))
                    .on_click(context.listener(move |app, _, window, context| {
                        pick(app, chosen.clone(), window, context)
                    }))
            }))
    }

    /// A place from the suggestions goes into the location field.
    pub(super) fn use_location(
        &mut self,
        text: String,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        if let Some(sheet) = &self.sheet {
            sheet.location.clone().update(context, |state, context| {
                state.set_value(text, window, context)
            });
        }
        context.notify();
    }

    /// The guest field, the guests as rows and the suggestions under the field.
    pub(super) fn guests_block(
        &self,
        sheet: &EventSheet,
        window: &Window,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let extras = &sheet.extras;
        let locked = extras.guests_locked;
        let typed = extras.guest_input.read(context).value().to_string();
        let focused = extras
            .guest_input
            .read(context)
            .focus_handle(context)
            .is_focused(window);
        let choices = if focused && locked.is_none() {
            guest_suggestions(self, sheet, &typed)
        } else {
            Vec::new()
        };

        div()
            .id("sheet-guests")
            .debug_selector(|| "sheet-guests".into())
            .flex()
            .flex_col()
            .child(
                div()
                    .mx(px(8.0))
                    .my(px(2.0))
                    .flex()
                    .items_center()
                    .child(match locked {
                        None => super::event_sheet::guest_field(&extras.guest_input, context)
                            .into_any_element(),
                        Some(reason) => tip(
                            plain_row("sheet-guests-locked")
                                .flex_1()
                                .cursor_default()
                                .child(glyph("icons/user.svg"))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_color(rgb(palette.muted))
                                        .child("Participants"),
                                ),
                            reason,
                        )
                        .into_any_element(),
                    }),
            )
            .when_some(extras.guest_error.clone(), |element, message| {
                element.child(
                    div()
                        .id("guest-error")
                        .debug_selector(|| "guest-error".into())
                        .pl(px(42.0))
                        .pr(px(10.0))
                        .text_size(px(11.5))
                        .text_color(rgb(palette.destructive))
                        .child(message),
                )
            })
            .children((!choices.is_empty()).then(|| {
                self.suggestion_list(
                    "guest-suggestions",
                    choices,
                    |app, email, window, context| {
                        app.add_suggested_guest(email, None, window, context)
                    },
                    context,
                )
            }))
            .children(extras.guests.iter().map(|guest| {
                let email = guest.email.clone();
                let removable = !guest.organizer && locked.is_none();
                let status = match guest.response {
                    ResponseStatus::Accepted => palette.success,
                    ResponseStatus::Declined => palette.destructive,
                    _ => palette.muted,
                };
                let group = SharedString::from(format!("guest-row-{}", guest.email));

                div()
                    .id(SharedString::from(format!("guest-{}", guest.email)))
                    .group(group.clone())
                    .mx(px(8.0))
                    .pl(px(34.0))
                    .pr(px(6.0))
                    .h(px(26.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(crate::theme::RADIUS_MD))
                    .hover(|style| style.bg(rgb(p().hover)))
                    .child(
                        div()
                            .size(px(6.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(status)),
                    )
                    .child(
                        div().flex_1().min_w_0().truncate().child(
                            guest
                                .display_name
                                .clone()
                                .unwrap_or_else(|| guest.email.clone()),
                        ),
                    )
                    .when(guest.organizer, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .text_color(rgb(palette.muted))
                                .child("Organizer"),
                        )
                    })
                    .when(removable, |row| {
                        row.child(
                            row_button(
                                SharedString::from(format!("guest-remove-{email}")),
                                "icons/x.svg",
                                "Remove guest",
                            )
                            .invisible()
                            .group_hover(group, |style| style.visible())
                            .on_click(context.listener(
                                move |app, _, _, context| app.remove_guest(&email, context),
                            )),
                        )
                    })
            }))
            .when(
                self.snapshot
                    .event_details(&sheet.base.event_id)
                    .attendees_omitted,
                |element| {
                    element.child(
                        div()
                            .pl(px(42.0))
                            .text_size(px(11.5))
                            .text_color(rgb(palette.muted))
                            .child("The full guest list is not available here."),
                    )
                },
            )
    }

    /// The video call: a pill that opens the choices, or the call itself with Copy and Join.
    pub(super) fn conference_block(
        &self,
        sheet: &EventSheet,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let details = self.snapshot.event_details(&sheet.base.event_id);
        let read_only = !(sheet.create || self.can_write(&sheet.base));
        let call = match sheet.extras.meet {
            Some(MeetChange::Remove) => None,
            _ => details.meet_link.clone(),
        };
        let adding = sheet.extras.meet == Some(MeetChange::Add);
        let removing = sheet.extras.meet == Some(MeetChange::Remove);
        let call_row = |id: &'static str,
                        name: String,
                        link: Option<String>,
                        note: Option<&'static str>,
                        removable: bool| {
            let copied = link.clone();
            let joined = link.clone();
            plain_row(id)
                .debug_selector(move || id.into())
                .child(glyph("icons/video.svg"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(name)
                        .children(note.map(|note| {
                            div()
                                .text_color(rgb(palette.muted))
                                .text_size(px(11.0))
                                .child(note)
                        })),
                )
                .when_some(copied, |row, link| {
                    row.child(
                        row_button(
                            SharedString::from(format!("{id}-copy")),
                            "icons/copy.svg",
                            "Copy link",
                        )
                        .on_click(context.listener(
                            move |_, _, _, context| {
                                context.write_to_clipboard(ClipboardItem::new_string(link.clone()))
                            },
                        )),
                    )
                })
                .when_some(joined, |row, link| {
                    row.child(
                        row_button(
                            SharedString::from(format!("{id}-join")),
                            "icons/external-link.svg",
                            "Join the call",
                        )
                        .on_click(
                            context.listener(move |_, _, _, context| context.open_url(&link)),
                        ),
                    )
                })
                .when(removable && !read_only, |row| {
                    row.child(
                        row_button(
                            SharedString::from(format!("{id}-remove")),
                            "icons/x.svg",
                            "Remove the call",
                        )
                        .on_click(context.listener(|app, _, _, context| app.remove_meet(context))),
                    )
                })
        };

        div()
            .id("sheet-conferencing-block")
            .flex()
            .flex_col()
            .when_some(call, |element, link| {
                element.child(call_row(
                    "sheet-meet",
                    "Google Meet".into(),
                    Some(link),
                    None,
                    true,
                ))
            })
            .when(adding, |element| {
                element.child(call_row(
                    "sheet-meet-new",
                    "Google Meet".into(),
                    None,
                    Some("Added when you save"),
                    true,
                ))
            })
            .when(details.meet_pending && !adding, |element| {
                element.child(call_row(
                    "sheet-meet-pending",
                    "Google Meet".into(),
                    None,
                    Some("Google is creating the link"),
                    false,
                ))
            })
            .when(removing, |element| {
                element.child(
                    plain_row("sheet-meet-removed")
                        .child(glyph("icons/video.svg"))
                        .child(
                            div()
                                .text_color(rgb(palette.muted))
                                .child("The call is removed when you save"),
                        ),
                )
            })
            .when_some(details.other_conference.clone(), |element, conference| {
                element.child(call_row(
                    "sheet-conference",
                    conference.name,
                    Some(conference.link),
                    None,
                    false,
                ))
            })
            .when(
                details.meet_link.is_none()
                    && !adding
                    && !details.meet_pending
                    && details.other_conference.is_none()
                    || removing,
                |element| {
                    element.child(
                        div().mx(px(8.0)).my(px(2.0)).flex().child(
                            plain_row("sheet-conferencing")
                                .debug_selector(|| "sheet-conferencing".into())
                                .group("sheet-conferencing")
                                .flex_1()
                                .mx(px(0.0))
                                .my(px(0.0))
                                .when(!read_only, |row| row.cursor_pointer())
                                .child(glyph("icons/video.svg"))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_color(rgb(palette.muted))
                                        .child("Conferencing"),
                                )
                                .child(
                                    div()
                                        .invisible()
                                        .group_hover("sheet-conferencing", |style| style.visible())
                                        .child(icon("icons/chevron-down.svg", 12.0, palette.muted)),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    context.listener(
                                        move |app, event: &MouseDownEvent, window, context| {
                                            if !read_only {
                                                app.toggle_picker(
                                                    Picker::Conference,
                                                    f32::from(event.position.y) - 16.0,
                                                    window,
                                                    context,
                                                )
                                            }
                                        },
                                    ),
                                ),
                        ),
                    )
                },
            )
    }

    /// The links listed under the location and the row that adds one.
    pub(super) fn links_block(
        &self,
        sheet: &EventSheet,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let read_only = !(sheet.create || self.can_write(&sheet.base));
        let extras = &sheet.extras;

        div()
            .id("sheet-links-block")
            .flex()
            .flex_col()
            .children(extras.links.iter().enumerate().map(|(index, link)| {
                let group = SharedString::from(format!("link-row-{index}"));
                let (opened, label) = (link.clone(), link.clone());

                plain_row(SharedString::from(format!("sheet-link-{index}")))
                    .group(group.clone())
                    .child(glyph("icons/link.svg"))
                    .child(
                        div()
                            .id(SharedString::from(format!("sheet-link-open-{index}")))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .child(label)
                            .on_click(
                                context.listener(move |_, _, _, context| context.open_url(&opened)),
                            ),
                    )
                    .when(!read_only, |row| {
                        row.child(
                            row_button(
                                SharedString::from(format!("sheet-link-remove-{index}")),
                                "icons/x.svg",
                                "Remove link",
                            )
                            .invisible()
                            .group_hover(group, |style| style.visible())
                            .on_click(context.listener(
                                move |app, _, _, context| app.remove_link(index, context),
                            )),
                        )
                    })
            }))
            .child(match extras.link_input.clone() {
                Some(input) => div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mx(px(8.0))
                            .my(px(2.0))
                            .flex()
                            .child(super::event_sheet::link_field(&input, context)),
                    )
                    .when_some(extras.link_error.clone(), |element, message| {
                        element.child(
                            div()
                                .id("link-error")
                                .pl(px(42.0))
                                .text_size(px(11.5))
                                .text_color(rgb(palette.destructive))
                                .child(message),
                        )
                    })
                    .into_any_element(),
                None => plain_row("sheet-links")
                    .debug_selector(|| "sheet-links".into())
                    .when(!read_only, |row| row.cursor_pointer())
                    .child(glyph("icons/link.svg"))
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(palette.muted))
                            .child("Add links"),
                    )
                    .on_click(context.listener(move |app, _, window, context| {
                        if !read_only {
                            app.open_link_input(window, context)
                        }
                    }))
                    .into_any_element(),
            })
    }

    /// For an occurrence of a repeating event: which events a save changes, said before it is
    /// made.
    pub(super) fn scope_block(
        &self,
        sheet: &EventSheet,
        context: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if sheet.create
            || !self.snapshot.recurring.contains(&sheet.base.event_id)
            || !self.can_write(&sheet.base)
        {
            return None;
        }
        let palette = p();
        let scope = sheet.extras.scope;
        let row = |id: &'static str, label: &'static str, value: EditScope| {
            crate::widgets::menu_item(id, label, Some(scope == value), None)
                .debug_selector(move || id.into())
                .on_click(context.listener(move |app, _, _, context| {
                    if let Some(sheet) = &mut app.sheet {
                        sheet.extras.scope = value;
                    }
                    context.notify();
                }))
        };

        Some(
            div()
                .id("sheet-scope")
                .debug_selector(|| "sheet-scope".into())
                .mx(px(8.0))
                .mt(px(6.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(10.0))
                        .pb(px(2.0))
                        .text_size(px(11.0))
                        .text_color(rgb(palette.muted))
                        .child("This event repeats. Changes apply to:"),
                )
                .child(row("scope-this", "This event", EditScope::ThisEvent))
                .child(row(
                    "scope-series",
                    "All events in the series",
                    EditScope::AllInSeries,
                )),
        )
    }
}
