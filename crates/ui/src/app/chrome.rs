//! Window chrome: the sidebar's top row (logo button for Settings, Calendar | Mail tabs), the
//! floating window controls and the drag filler between them.

use super::*;
use crate::{brand, theme::SUNLIGHT, widgets::icon};

/// Height of the top row in the sidebar and in the content column.
pub(super) const TOP_ROW: f32 = 48.0;
/// Three controls of 46 px each, kept clear on the right of the content's top row.
pub(super) const CONTROLS_WIDTH: f32 = 138.0;

impl Shell {
    /// The sidebar's top row, built once and shared by both modules.
    pub(super) fn shell_top(&self, context: &mut Context<Self>) -> Div {
        let palette = p();
        let unread = self.mail.unread_total();
        let tab = |id: &'static str, module: Module, path: &'static str, dot: bool| {
            let selected = self.module == module;

            div()
                .id(id)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .cursor_pointer()
                .relative()
                .w(px(36.0))
                .h(px(28.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.0))
                .when(selected, |element| {
                    element.bg(rgb(palette.background)).shadow_sm()
                })
                .child(icon(
                    path,
                    17.0,
                    if selected {
                        palette.foreground
                    } else {
                        palette.muted
                    },
                ))
                .when(dot && !selected, |element| {
                    element.child(
                        div()
                            .absolute()
                            .top(px(3.0))
                            .right(px(6.0))
                            .size(px(7.0))
                            .rounded_full()
                            .bg(rgb(SUNLIGHT))
                            .border_2()
                            .border_color(rgb(palette.sidebar_accent)),
                    )
                })
                .on_click(
                    context.listener(move |app, _, _, context| app.switch_module(module, context)),
                )
        };

        div()
            .h(px(TOP_ROW))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(10.0))
            .pr(px(12.0))
            .child(
                div()
                    .id("settings-logo")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, context| {
                        context.stop_propagation()
                    })
                    .cursor_pointer()
                    .relative()
                    .size(px(30.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.0))
                    .when(self.settings_open, |element| {
                        element.bg(rgb(palette.sidebar_accent))
                    })
                    .hover(|style| style.bg(rgb(palette.sidebar_accent)))
                    .child(
                        div()
                            .relative()
                            .size(px(20.0))
                            .child(
                                svg()
                                    .path(brand::TILE)
                                    .size(px(20.0))
                                    .text_color(rgb(palette.foreground)),
                            )
                            .child(
                                svg()
                                    .path(brand::SUN)
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size(px(20.0))
                                    .text_color(rgb(SUNLIGHT)),
                            ),
                    )
                    .on_click(context.listener(|app, _, window, context| {
                        app.open_settings("general", window, context)
                    })),
            )
            .child(self.drag_filler())
            .child(
                div()
                    .flex()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(10.0))
                    .bg(rgb(palette.sidebar_accent))
                    .child(tab(
                        "tab-calendar",
                        Module::Calendar,
                        "icons/calendar.svg",
                        false,
                    ))
                    .child(tab("tab-mail", Module::Mail, "icons/mail.svg", unread > 0)),
            )
    }

    /// Empty top-row background: dragging it moves the window.
    pub(super) fn drag_filler(&self) -> Div {
        div()
            .flex_1()
            .h_full()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
    }

    /// Minimise, maximise and close, floating over the content's top-right corner. On Windows the
    /// caption hit test handles them natively, which also gives Snap layouts on maximise hover.
    pub(super) fn window_controls(&self) -> impl IntoElement {
        let palette = p();
        let control = |id: &'static str, path: &'static str, area: WindowControlArea| {
            let close = area == WindowControlArea::Close;
            let element = div()
                .id(id)
                .w(px(46.0))
                .h(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(palette.muted))
                .hover(move |style| {
                    if close {
                        style.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
                    } else {
                        style
                            .bg(rgb(palette.hover))
                            .text_color(rgb(palette.foreground))
                    }
                })
                .child(
                    svg()
                        .path(path)
                        .size(px(14.0))
                        .text_color(rgb(palette.muted)),
                );
            #[cfg(target_os = "windows")]
            let element = element.window_control_area(area);
            #[cfg(not(target_os = "windows"))]
            let element = element
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, context| {
                    window.prevent_default();
                    context.stop_propagation();
                })
                .on_click(move |_, window, _| match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => window.remove_window(),
                });

            element
        };

        div()
            .absolute()
            .top_0()
            .right_0()
            .h(px(40.0))
            .flex()
            .occlude()
            .child(control(
                "window-minimize",
                "icons/minus.svg",
                WindowControlArea::Min,
            ))
            .child(control(
                "window-maximize",
                "icons/square.svg",
                WindowControlArea::Max,
            ))
            .child(control(
                "window-close",
                "icons/x.svg",
                WindowControlArea::Close,
            ))
    }

    /// Ctrl+1, Ctrl+2 and Ctrl+, from anywhere in the window. Returns whether the key was used.
    pub(super) fn shell_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        if !event.keystroke.modifiers.control || event.keystroke.modifiers.alt {
            return false;
        }
        match event.keystroke.key.as_str() {
            "1" => self.switch_module(Module::Calendar, context),
            "2" => self.switch_module(Module::Mail, context),
            "," => self.open_settings("general", window, context),
            _ => return false,
        }

        true
    }
}
