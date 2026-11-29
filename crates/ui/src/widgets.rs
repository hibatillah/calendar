//! Small shared elements drawn from the Monochrome palette: buttons, chips, switches, banners.
//!
//! Every interactive element stops the mouse press from reaching a drag region behind it, so a
//! click on a button never starts a window move.

use crate::theme::p;
use gpui_kit::{prelude::*, *};

pub fn icon(path: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(path)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}

fn interactive(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .cursor_pointer()
}

/// 30 px square icon button, muted at rest.
pub fn icon_button(id: impl Into<ElementId>, path: &'static str) -> Stateful<Div> {
    interactive(id)
        .size(px(30.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(icon(path, 16.0, p().muted))
}

/// Outlined button with an optional leading icon.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(30.0))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(p().border))
        .bg(rgb(p().surface))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().foreground))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(label.into())
}

/// Text-only button without a border.
pub fn ghost_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(30.0))
        .px_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(8.0))
        .text_size(px(13.0))
        .text_color(rgb(p().muted))
        .hover(|style| style.bg(rgb(p().hover)).text_color(rgb(p().foreground)))
        .child(label.into())
}

pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(30.0))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .rounded(px(10.0))
        .bg(rgb(p().accent))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().accent_foreground))
        .hover(|style| style.opacity(0.9))
        .child(label.into())
}

pub fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(30.0))
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(10.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().destructive))
        .hover(|style| style.bg(rgb(p().destructive).opacity(0.1)))
        .child(label.into())
}

/// A button that cannot be pressed: muted, no hover.
pub fn disabled(element: Stateful<Div>) -> Stateful<Div> {
    element.opacity(0.4).cursor_default().hover(|style| style)
}

/// Checkbox in the calendar or account colour; filled when `checked`.
pub fn checkbox(color: u32, checked: bool) -> Div {
    div()
        .size(px(14.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .border_2()
        .border_color(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |element| {
            element
                .bg(rgb(color))
                .child(icon("icons/check.svg", 10.0, p().background))
        })
}

/// The visual of an on/off switch; wrap it in a clickable element.
pub fn switch(on: bool) -> Div {
    div()
        .w(px(36.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(if on { p().accent } else { p().sidebar_accent }))
        .border_1()
        .border_color(rgb(if on { p().accent } else { p().border }))
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(if on { 18.0 } else { 2.0 }))
                .size(px(14.0))
                .rounded_full()
                .bg(rgb(if on { p().accent_foreground } else { p().muted })),
        )
        .relative()
}

pub fn chip(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(20.0))
        .px_2()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(6.0))
        .bg(rgb(p().sidebar_accent))
        .text_size(px(11.0))
        .text_color(rgb(p().muted))
        .child(text.into())
}

pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(18.0))
        .px_1()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(4.0))
        .border_1()
        .border_color(rgb(p().border))
        .text_size(px(10.5))
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// A rounded tile with one letter: sender icons, account marks and avatars.
pub fn tile(color: u32, letter: impl Into<SharedString>, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded(px(size * 0.28))
        .bg(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(size * 0.45))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(0xffffff))
        .child(letter.into())
}

pub fn avatar(color: u32, letters: impl Into<SharedString>, size: f32) -> Div {
    tile(color, letters, size).rounded_full()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warning,
    Danger,
}

/// A full-width notice with an icon, text and optional trailing actions.
pub fn banner(tone: Tone, icon_path: &'static str, text: impl Into<SharedString>) -> Div {
    let palette = p();
    let (background, foreground): (Hsla, u32) = match tone {
        Tone::Info => (rgb(palette.sidebar_accent).into(), palette.muted),
        Tone::Warning => (rgb(0xF6B93B).opacity(0.14).into(), 0xb7791f),
        Tone::Danger => (
            rgb(palette.destructive).opacity(0.1).into(),
            palette.destructive,
        ),
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .rounded(px(10.0))
        .bg(background)
        .text_size(px(13.0))
        .text_color(rgb(palette.foreground))
        .child(icon(icon_path, 15.0, foreground))
        .child(div().flex_1().min_w_0().child(text.into()))
}

pub fn card() -> Div {
    div()
        .rounded(px(14.0))
        .border_1()
        .border_color(rgb(p().border))
        .bg(rgb(p().surface))
}

pub fn rule() -> Div {
    div()
        .h(px(1.0))
        .w_full()
        .flex_shrink_0()
        .bg(rgb(p().divider))
}

pub fn muted_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.0))
        .text_color(rgb(p().muted))
        .child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(20.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().foreground))
        .child(text.into())
}

/// Eyebrow label above a group of rows.
pub fn eyebrow(text: impl Into<SharedString>) -> Div {
    div()
        .mt_4()
        .mb_1()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Title and description on the left, the control on the right.
pub fn setting_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_6()
        .py_3()
        .border_b_1()
        .border_color(rgb(p().divider))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .child(muted_text(description)),
        )
        .child(control)
}

/// Segmented choice: the selected option sits on the background, the rest on a tinted track.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    interactive(id)
        .h(px(26.0))
        .px_3()
        .flex()
        .items_center()
        .rounded(px(8.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .when(selected, |element| {
            element
                .bg(rgb(p().background))
                .text_color(rgb(p().foreground))
                .shadow_sm()
        })
        .when(!selected, |element| element.text_color(rgb(p().muted)))
        .child(label.into())
}

/// Track that holds [`segment`]s.
pub fn segmented() -> Div {
    div()
        .flex()
        .gap_1()
        .p(px(2.0))
        .rounded(px(10.0))
        .bg(rgb(p().sidebar_accent))
}

/// Keeps a scrolled overlay's wheel and presses away from the content below it.
pub fn isolate(element: Stateful<Div>) -> Stateful<Div> {
    element
        .occlude()
        .on_scroll(|_, _, context| context.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
}
