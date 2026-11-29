use super::*;

/// Event blocks mix their account colour at about 36 % into the background.
pub(super) fn event_surface(color: u32) -> u32 {
    crate::theme::mix(color, p().background, 0.36)
}

/// Hover fill of an event block: the account colour a little stronger.
pub(super) fn event_hover_surface(color: u32) -> u32 {
    crate::theme::mix(color, p().background, 0.46)
}

/// The 3 x 12 bar in the account colour that leads an event title.
pub(super) fn calendar_pipe(color: u32) -> Div {
    div()
        .w(px(3.0))
        .h(px(12.0))
        .flex_shrink_0()
        .rounded(px(2.0))
        .bg(rgb(color))
}

pub(super) use crate::widgets::{button, nav_button};

/// A calendar row under an account: checkbox in the account colour and the calendar name.
pub(super) fn calendar_toggle(
    identifier: SharedString,
    title: SharedString,
    color: u32,
    visible: bool,
) -> Stateful<Div> {
    div()
        .id(identifier)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .h(px(30.0))
        .pl(px(30.0))
        .pr(px(6.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(p().sidebar_accent)))
        .child(crate::widgets::checkbox(color, visible))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(rgb(if visible { p().foreground } else { p().muted }))
                .child(title),
        )
}

pub(super) fn field(label: &'static str, input: impl IntoElement) -> Div {
    div()
        .mb_3()
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p().muted))
                .mb_1()
                .child(label),
        )
        .child(input)
}

pub(super) fn note(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .mb_3()
        .text_size(px(11.0))
        .text_color(rgb(color))
        .child(text.into())
}

/// The non-modal event overlay: it keeps wheel and pointer events away from the calendar below.
pub(super) fn popover(content: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .id("event-popover")
        .top(px(56.0))
        .right(px(20.0))
        .bottom(px(20.0))
        .w(px(360.0))
        .occlude()
        .overflow_y_scroll()
        .on_scroll(|_, _, context| context.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .rounded(px(14.0))
                .bg(rgb(p().popover))
                .border_1()
                .border_color(rgb(p().border))
                .shadow(crate::widgets::overlay_shadow())
                .child(content),
        )
}
