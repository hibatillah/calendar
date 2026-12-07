//! The confirmation before deleting an occurrence of a repeating event. Brief can change one
//! occurrence only, so the other scopes of the design are listed but off, with the reason.

use super::*;
use crate::theme::RADIUS_XL;
use crate::widgets::{danger_button, disabled_because, ghost_button, icon, menu};

const CONFIRM_WIDTH: f32 = 420.0;

impl Shell {
    /// Delete asks first when the event repeats; a single event is deleted at once.
    pub(super) fn request_delete(&mut self, event: CalendarEvent, context: &mut Context<Self>) {
        if self.snapshot.recurring.contains(&event.event_id) {
            self.event_menu = None;
            self.delete_confirm = Some(event);
            context.notify();
        } else {
            self.delete_event(event, context);
        }
    }

    pub(super) fn delete_confirm_view(&self, context: &mut Context<Self>) -> Option<Stateful<Div>> {
        let event = self.delete_confirm.as_ref()?;
        let palette = p();
        let title = if event.title.trim().is_empty() {
            "(No title)".to_owned()
        } else {
            event.title.clone()
        };
        let target = event.clone();
        let option = |id: &'static str, label: &'static str, on: bool| {
            let row = div()
                .id(id)
                .h(px(32.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .rounded(px(crate::theme::RADIUS_MD))
                .text_size(px(13.0))
                .child(
                    div()
                        .size(px(14.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(if on { palette.primary } else { palette.border }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(on, |dot| {
                            dot.child(div().size(px(8.0)).rounded_full().bg(rgb(palette.primary)))
                        }),
                )
                .child(label);
            if on {
                row.bg(rgb(palette.menu_hover))
            } else {
                disabled_because(row, "Brief can delete one occurrence only")
            }
        };
        let card = menu()
            .id("delete-confirm")
            .debug_selector(|| "delete-confirm".into())
            .w(px(CONFIRM_WIDTH))
            .p(px(16.0))
            .gap(px(8.0))
            .rounded(px(RADIUS_XL))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon("icons/trash.svg", 16.0, palette.destructive))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("Delete “{title}”?")),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(palette.muted))
                    .child("This event repeats. Choose what to delete."),
            )
            .child(
                div()
                    .py(px(4.0))
                    .child(option("delete-scope-one", "This event", true))
                    .child(option(
                        "delete-scope-following",
                        "This and following events",
                        false,
                    ))
                    .child(option("delete-scope-all", "All events", false)),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        ghost_button("delete-cancel", "Cancel").on_click(context.listener(
                            |app, _, window, context| app.close_delete_confirm(window, context),
                        )),
                    )
                    .child(danger_button("delete-confirm-yes", "Delete").on_click(
                        context.listener(move |app, _, window, context| {
                            app.delete_confirm = None;
                            app.focus.focus(window, context);
                            app.delete_event(target.clone(), context);
                        }),
                    )),
            );

        Some(Self::centered_dialog(
            "delete-confirm-layer",
            card,
            context,
            |app, window, context| app.close_delete_confirm(window, context),
        ))
    }

    pub(super) fn close_delete_confirm(
        &mut self,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.delete_confirm = None;
        self.focus.focus(window, context);
        context.notify();
    }
}
