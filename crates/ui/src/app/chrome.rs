//! Window chrome: the 50 px top bar and the window controls.
//!
//! Drag rules: every empty part of the header moves the window; every interactive
//! element stops the press so a click never starts a move. The window controls are 28 px buttons
//! centred in the header; on Windows their hit area is the full header height (the last one also
//! covers the margin to the window edge) so the top-right corner always closes the window.

use super::modules::{AppHeader, PrimaryAction};
use super::*;
use crate::theme::{
    CONTROL_HEIGHT, HEADER_HEIGHT, RADIUS_LG, RADIUS_MD, WINDOW_CLOSE, WINDOW_CLOSE_GLYPH,
};
use crate::widgets::{icon, kbd_on_primary, tip};

/// Window size under which the primary action shows only its icon.
const COMPACT_WIDTH: f32 = 1100.0;
/// Gap between the window controls and the window edge.
const CONTROLS_EDGE: f32 = 10.0;

/// The header's title block: 16 px semibold title and a small meta on one baseline.
pub(super) fn title_block(title: String, meta: Option<String>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(8.0))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(16.0))
                .font_weight(FontWeight::MEDIUM)
                .debug_selector(|| "header-title".into())
                .child(title),
        )
        .when_some(meta, |element, meta| {
            element.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(11.5))
                    .text_color(rgb(p().muted))
                    .child(meta),
            )
        })
}

/// The large title row under the Calendar's top bar: 22 px semibold title, 12 px muted meta.
pub(super) fn title_row(title: String, meta: Option<String>) -> Div {
    div()
        .h(px(crate::theme::TITLE_ROW_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_baseline()
        .gap(px(10.0))
        .px(px(20.0))
        .pt(px(8.0))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(22.0))
                .line_height(px(30.0))
                .font_weight(FontWeight::SEMIBOLD)
                .debug_selector(|| "header-title".into())
                .child(title),
        )
        .when_some(meta, |element, meta| {
            element.child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(12.0))
                    .text_color(rgb(p().muted))
                    .child(meta),
            )
        })
}

/// Hover fill and glyph colour of a window control: Close is red with a white glyph in both
/// themes, the others a neutral fill with the foreground glyph.
fn control_hover(close: bool, palette: &crate::theme::Palette) -> (u32, u32) {
    if close {
        (WINDOW_CLOSE, WINDOW_CLOSE_GLYPH)
    } else {
        (palette.hover, palette.foreground)
    }
}

/// Makes the element a window drag area. On Windows GPUI has no `start_window_move`, so the
/// native caption hit test (`WindowControlArea::Drag`) does it; elsewhere a press starts the move.
/// Interactive children occlude, so only the empty parts drag.
pub(super) fn movable<E: InteractiveElement>(element: E) -> E {
    #[cfg(target_os = "windows")]
    let element = element.window_control_area(WindowControlArea::Drag);
    #[cfg(not(target_os = "windows"))]
    let element =
        element.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move());

    element
}

impl Shell {
    /// The strip over a modal scrim (compose): it keeps the window draggable
    /// and the window controls reachable above the dim layer.
    pub(super) fn modal_chrome(&self) -> Div {
        movable(div())
            .debug_selector(|| "modal-chrome".into())
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HEADER_HEIGHT))
            .flex()
            .justify_end()
            .child(self.window_controls())
    }

    /// The 50 px header of the content column: the app's title, controls and primary action, then
    /// the window controls. Empty space drags the window.
    pub(super) fn view_header(
        &self,
        header: AppHeader,
        compact: bool,
        context: &mut Context<Self>,
    ) -> Div {
        let AppHeader {
            leading,
            title,
            meta,
            controls,
            primary,
        } = header;
        let has_leading = leading.is_some();
        let calendar = self.module == Module::Calendar;

        // Calendar: the bar holds only controls (right-aligned, as on the boards) and the title
        // is the large row under it. Other apps keep the title in the bar.
        let bar =
            movable(div())
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(if calendar { 8.0 } else { 6.0 }))
                .pl(px(if has_leading || calendar { 10.0 } else { 16.0 }))
                .when(calendar && self.sidebar_hidden, |element| {
                    element.child(
                        crate::widgets::nav_button("show-sidebar", "icons/panel-left.svg", 15.0)
                            .debug_selector(|| "show-sidebar".into())
                            .on_click(context.listener(|app, _, _, context| {
                                app.set_sidebar_hidden(false, context)
                            })),
                    )
                })
                .when(calendar, |element| element.child(div().flex_1()))
                .children(leading)
                .when(!calendar, |element| {
                    element.child(title_block(title.clone(), meta.clone()))
                })
                .children(controls)
                .when_some(primary, |element, action| {
                    element.child(self.primary_action(action, compact, context))
                })
                .child(self.window_controls());

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(bar)
            .when(calendar, |element| element.child(title_row(title, meta)))
    }

    /// The primary button of the header: icon, label and shortcut, or the icon alone with a tooltip
    /// when the window is narrow.
    fn primary_action(
        &self,
        action: PrimaryAction,
        compact: bool,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = p();
        let PrimaryAction {
            id,
            icon: path,
            label,
            key,
            run,
        } = action;
        let button = div()
            .id(id)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .ml(px(4.0))
            .h(px(CONTROL_HEIGHT))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .rounded(px(RADIUS_LG))
            .bg(rgb(palette.primary))
            .text_size(px(13.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(palette.on_primary))
            .hover(|style| style.opacity(0.9))
            .on_click(context.listener(move |app, _, window, context| run(app, window, context)));

        if compact {
            tip(button, format!("{label} ({key})"))
                .w(px(CONTROL_HEIGHT))
                .child(icon(path, 13.0, palette.on_primary))
        } else {
            button
                .pl(px(9.0))
                .pr(px(6.0))
                .child(icon(path, 13.0, palette.on_primary))
                .child(label)
                .child(kbd_on_primary(key))
        }
    }

    /// Whether the header's primary action shows only its icon in a window this wide.
    pub(super) fn header_is_compact(&self, window: &Window) -> bool {
        f32::from(window.viewport_size().width) < COMPACT_WIDTH
    }

    /// Minimise, maximise and close: 28 px buttons centred in the header. On Windows the caption
    /// hit test handles them natively, which also gives Snap layouts on maximise hover; each hit
    /// area is the full header height and the Close one reaches the window edge.
    pub(super) fn window_controls(&self) -> impl IntoElement {
        let palette = p();
        let control = |id: &'static str, path: &'static str, area: WindowControlArea| {
            let close = area == WindowControlArea::Close;
            let group = SharedString::from(format!("{id}-group"));
            let visual = div()
                .size(px(CONTROL_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_MD))
                .group_hover(group.clone(), move |style| {
                    style.bg(rgb(control_hover(close, &palette).0))
                })
                .child(
                    svg()
                        .path(path)
                        .size(px(12.0))
                        .text_color(rgb(palette.muted))
                        .group_hover(group.clone(), move |style| {
                            style.text_color(rgb(control_hover(close, &palette).1))
                        }),
                );
            let element = div()
                .id(id)
                .group(group)
                .h(px(HEADER_HEIGHT))
                .w(px(CONTROL_HEIGHT + if close { CONTROLS_EDGE } else { 2.0 }))
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(visual);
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
            .h(px(HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .ml(px(6.0))
            .pl(px(8.0))
            .debug_selector(|| "window-controls".into())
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

    /// A dialog is open (Settings is a page, not a dialog): module and search
    /// shortcuts must not act under it.
    pub(super) fn modal_open(&self) -> bool {
        // The Settings page sits above compose and the event editor, so they are not in the way
        // of the shortcuts there.
        self.consent.is_some()
            || self.dialog_open()
            || (!self.settings_open && (self.mail.composing() || self.editor.is_some()))
    }

    /// Leaves the Settings page and returns the keyboard to the window, so shortcuts work after
    /// the page's search field disappears.
    pub(super) fn leave_settings(&mut self, window: &mut Window, context: &mut Context<Self>) {
        // Setup without an account has nowhere else to go.
        if self.settings_open && !self.setup_locked() {
            self.close_settings();
            self.focus.focus(window, context);
            context.notify();
        }
    }

    /// A text field (search, compose, editor) holds the focus, so plain keys are text.
    pub(super) fn text_input_focused(&self, window: &Window, context: &App) -> bool {
        self.focus.contains_focused(window, context) && !self.focus.is_focused(window)
    }

    /// Ctrl+, and Ctrl+K from anywhere in the window. Returns
    /// whether the key was used.
    pub(super) fn shell_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        context: &mut Context<Self>,
    ) -> bool {
        if !event.keystroke.modifiers.control || event.keystroke.modifiers.alt {
            return false;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "\\" if self.module == Module::Calendar => {
                self.set_sidebar_hidden(!self.sidebar_hidden, context)
            }
            "," => self.show_settings(window, context),
            "k" if self.module == Module::Mail && !self.settings_open => {
                self.open_search(window, context)
            }
            _ => return false,
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::control_hover;
    use crate::theme::{WINDOW_CLOSE, WINDOW_CLOSE_GLYPH};
    use core::prelude::v1::test;

    #[test]
    fn close_is_red_with_a_white_glyph_in_both_themes() {
        for dark in [false, true] {
            let palette = if dark {
                crate::theme::Palette::dark()
            } else {
                crate::theme::Palette::light()
            };
            assert_eq!(
                control_hover(true, &palette),
                (WINDOW_CLOSE, WINDOW_CLOSE_GLYPH)
            );
            assert_eq!(
                control_hover(false, &palette),
                (palette.hover, palette.foreground)
            );
        }
    }
}
