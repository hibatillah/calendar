use super::*;

/// Event blocks mix their account colour at about 36 % into the background.
pub(super) fn event_surface(color: u32) -> u32 {
    crate::theme::mix(color, p().background, 0.36)
}

pub(super) use crate::widgets::{button, icon_button};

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
        .pl(px(26.0))
        .pr_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(8.0))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(p().hover)))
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
                .text_size(px(9.0))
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
        .top(px(70.0))
        .right(px(20.0))
        .bottom(px(20.0))
        .w(px(370.0))
        .occlude()
        .overflow_y_scroll()
        .on_scroll(|_, _, context| context.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .child(
            div()
                .w_full()
                .p_4()
                .rounded_xl()
                .bg(rgb(p().popover))
                .border_1()
                .border_color(rgb(p().border))
                .shadow_lg()
                .child(content),
        )
}
