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

/// Like [`icon_button`] with the glyph in `color`, for a toggled state such as a starred message.
pub fn icon_button_tinted(
    id: impl Into<ElementId>,
    path: &'static str,
    color: u32,
) -> Stateful<Div> {
    interactive(id)
        .size(px(30.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(icon(path, 16.0, color))
}

/// 28 px square icon button of the shell's top rows: `icon_size` is 14 for arrows, 16 for actions.
pub fn nav_button(id: impl Into<ElementId>, path: &'static str, icon_size: f32) -> Stateful<Div> {
    interactive(id)
        .size(px(28.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(icon(path, icon_size, p().muted))
}

/// Outlined button with an optional leading icon: 32 px, radius 10, semibold label.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(32.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(p().input))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().foreground))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(label.into())
}

/// Text-only button without a border.
pub fn ghost_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(32.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(10.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().muted))
        .hover(|style| style.bg(rgb(p().hover)).text_color(rgb(p().foreground)))
        .child(label.into())
}

pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    primary_button_with(id, label.into())
}

/// Like [`primary_button`] with custom content, for an icon before the label or a trailing key.
pub fn primary_button_with(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    interactive(id)
        .h(px(32.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(10.0))
        .bg(rgb(p().accent))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().accent_foreground))
        .hover(|style| style.opacity(0.9))
        .child(content)
}

/// Destructive action: red label on a 10 % red tint, a little stronger on hover.
pub fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(32.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(10.0))
        .bg(rgb(p().destructive).opacity(0.1))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().destructive))
        .hover(|style| style.bg(rgb(p().destructive).opacity(0.16)))
        .child(label.into())
}

/// A button that cannot be pressed: muted with the arrow cursor. It must not set `hover` again
/// (GPUI asserts one hover style per element); build it without a click handler.
pub fn disabled(element: Stateful<Div>) -> Stateful<Div> {
    // A transparent layer on top takes the pointer, so the control underneath shows no hover
    // feedback and cannot be clicked.
    element
        .relative()
        .opacity(0.4)
        .cursor_default()
        .child(div().absolute().inset_0().cursor_default().occlude())
}

/// Checkbox state: `Mixed` is an account whose calendars are only partly shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Off,
    On,
    Mixed,
}

/// Checkbox in the calendar or account colour; filled when `checked`.
pub fn checkbox(color: u32, checked: bool) -> Div {
    checkbox_state(
        color,
        if checked {
            CheckState::On
        } else {
            CheckState::Off
        },
    )
}

/// 14 px box with a 2 px edge in `color`; filled with a check, or a dash when mixed.
pub fn checkbox_state(color: u32, state: CheckState) -> Div {
    div()
        .size(px(14.0))
        .flex_shrink_0()
        .rounded(px(4.0))
        .border_2()
        .border_color(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .when(state != CheckState::Off, |element| {
            element.bg(rgb(color)).child(icon(
                if state == CheckState::Mixed {
                    "icons/minus.svg"
                } else {
                    "icons/check.svg"
                },
                10.0,
                0xffffff,
            ))
        })
}

/// The visual of an on/off switch (36 x 20, 16 px knob); wrap it in a clickable element.
pub fn switch(on: bool) -> Div {
    div()
        .w(px(36.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(if on { p().accent } else { p().input }))
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(if on { 18.0 } else { 2.0 }))
                .size(px(16.0))
                .rounded_full()
                .shadow_sm()
                .bg(rgb(if on {
                    p().accent_foreground
                } else {
                    p().surface
                })),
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

/// Keycap for shortcut hints: Geist Mono 11, a 2 px bottom edge.
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(4.0))
        .border_1()
        .border_b_2()
        .border_color(rgb(p().border))
        .bg(rgb(p().background))
        .font_family(crate::fonts::MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.0))
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Keycap on an accent button (a shortcut hint inside Send or New message).
pub fn kbd_on_accent(text: impl Into<SharedString>) -> Div {
    let palette = p();
    div()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(4.0))
        .border_1()
        .border_color(rgb(palette.accent_foreground).opacity(0.22))
        .bg(rgb(palette.accent_foreground).opacity(0.18))
        .font_family(crate::fonts::MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.0))
        .text_color(rgb(palette.accent_foreground))
        .child(text.into())
}

/// Accent at 10 % (15 % on dark): the selected row of a list.
pub fn accent_subtle() -> Hsla {
    rgb(p().accent)
        .opacity(if p().dark { 0.15 } else { 0.10 })
        .into()
}

/// Small bordered chip naming an account, with its colour dot.
pub fn account_chip(color: u32, text: impl Into<SharedString>) -> Div {
    div()
        .h(px(18.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(p().border))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().muted))
        .child(div().size(px(6.0)).rounded_full().bg(rgb(color)))
        .child(text.into())
}

/// Centred empty or error state: icon tile, 16 px title and an optional muted line.
pub fn empty_state(
    icon_path: &'static str,
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0))
        .max_w(px(360.0))
        .text_center()
        .child(
            div()
                .size(px(44.0))
                .rounded(px(12.0))
                .bg(rgb(p().hover))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(icon_path, 22.0, p().muted)),
        )
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p().foreground))
                .child(title.into()),
        )
        .when_some(detail, |element, detail| {
            element.child(
                div()
                    .text_size(px(13.0))
                    .text_color(rgb(p().muted))
                    .child(detail),
            )
        })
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    /// A hint worth reading: accent at a low alpha with an accent icon.
    Accent,
    Warning,
    Danger,
}

/// A full-width notice with an icon, text and optional trailing actions.
pub fn banner(tone: Tone, icon_path: &'static str, text: impl Into<SharedString>) -> Div {
    banner_with(tone, icon_path, text.into())
}

/// Like [`banner`] with custom content, for a bold lead followed by plain text.
pub fn banner_with(tone: Tone, icon_path: &'static str, content: impl IntoElement) -> Div {
    let palette = p();
    let (background, foreground): (Hsla, u32) = match tone {
        Tone::Info => (rgb(palette.sidebar_accent).into(), palette.muted),
        Tone::Accent => (accent_subtle(), palette.accent),
        Tone::Warning => (
            rgb(crate::theme::SUNLIGHT).opacity(0.14).into(),
            crate::theme::mix(crate::theme::SUNLIGHT, palette.foreground, 0.35),
        ),
        Tone::Danger => (
            rgb(palette.destructive)
                .opacity(if palette.dark { 0.14 } else { 0.08 })
                .into(),
            palette.destructive,
        ),
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .py(px(8.0))
        .pl(px(12.0))
        .pr(px(8.0))
        .rounded(px(10.0))
        .bg(background)
        .text_size(px(13.0))
        .text_color(rgb(palette.foreground))
        .child(icon(icon_path, 16.0, foreground))
        .child(div().flex_1().min_w_0().child(content))
}

/// Compact accent button for banners: 28 px, radius 6.
pub fn small_primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    small_primary_button_with(id, label.into())
}

/// Like [`small_primary_button`] with custom content.
pub fn small_primary_button_with(
    id: impl Into<ElementId>,
    content: impl IntoElement,
) -> Stateful<Div> {
    interactive(id)
        .h(px(28.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(6.0))
        .bg(rgb(p().accent))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().accent_foreground))
        .hover(|style| style.opacity(0.9))
        .child(content)
}

/// Compact outline button: 28 px, radius 6, the control border.
pub fn small_outline_button(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    interactive(id)
        .h(px(28.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .flex_shrink_0()
        .rounded(px(6.0))
        .border_1()
        .border_color(rgb(p().input))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().foreground))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(content)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PillTone {
    Neutral,
    Ok,
    Bad,
}

/// 20 px status pill: neutral, accent (on, connected) or red (ended, failed).
pub fn pill(tone: PillTone, text: impl Into<SharedString>) -> Div {
    let palette = p();
    let (background, foreground): (Hsla, u32) = match tone {
        PillTone::Neutral => (rgb(palette.hover).into(), palette.muted),
        PillTone::Ok => (accent_subtle(), palette.accent),
        PillTone::Bad => (
            rgb(palette.destructive)
                .opacity(if palette.dark { 0.14 } else { 0.08 })
                .into(),
            palette.destructive,
        ),
    };
    div()
        .h(px(20.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(10.0))
        .bg(background)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(foreground))
        .child(text.into())
}

/// Shadow of menus, popovers and dialogs: soft drop, plus a faint ring on dark surfaces.
pub fn overlay_shadow() -> Vec<BoxShadow> {
    let drop = |alpha: f32, blur: f32| BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(8.0)),
        blur_radius: px(blur),
        spread_radius: px(0.0),
        inset: false,
    };
    if p().dark {
        vec![
            drop(0.5, 28.0),
            BoxShadow {
                color: hsla(0.0, 0.0, 1.0, 0.08),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(1.0),
                inset: false,
            },
        ]
    } else {
        vec![drop(0.12, 24.0)]
    }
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

/// Eyebrow label above a group of rows.
pub fn eyebrow(text: impl Into<SharedString>) -> Div {
    div()
        .mt_4()
        .mb_1()
        .text_size(px(11.0))
        .font_family(crate::fonts::MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Title and description on the left, the control on the right at a 24 px gap. No border: put
/// rows in [`setting_group`] or [`setting_rows`] so the dividers sit between them.
pub fn setting_row(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    let description = description.into();
    div()
        .flex()
        .items_center()
        .gap_6()
        .py(px(14.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.0))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .when(!description.is_empty(), |element| {
                    element.child(
                        div()
                            .mt(px(2.0))
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .text_color(rgb(p().muted))
                            .child(description),
                    )
                }),
        )
        .child(div().flex_shrink_0().child(control))
}

/// Rows separated by a divider; the first row has none.
pub fn setting_rows(rows: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            row.when(index > 0, |row| {
                row.border_t_1().border_color(rgb(p().divider))
            })
        }))
}

/// A bordered group of settings rows under a 17 px title and an optional muted line.
pub fn setting_group(
    title: impl Into<SharedString>,
    summary: Option<SharedString>,
    rows: impl IntoIterator<Item = Div>,
) -> Div {
    div()
        .mb(px(14.0))
        .px(px(16.0))
        .pt(px(6.0))
        .pb(px(2.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(rgb(p().border))
        .child(
            div()
                .mt(px(8.0))
                .mb(px(if summary.is_some() { 4.0 } else { 6.0 }))
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .when_some(summary, |element, summary| {
            element.child(
                div()
                    .mb(px(6.0))
                    .text_size(px(13.0))
                    .line_height(px(18.0))
                    .text_color(rgb(p().muted))
                    .child(summary),
            )
        })
        .child(setting_rows(rows))
}

/// Small label above rows that are not in a group: 12 px semibold muted.
pub fn section_label(text: impl Into<SharedString>) -> Div {
    div()
        .pt(px(16.0))
        .pb(px(2.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Page header of an account or Google page: a 44 px tile, a 17 px title and a muted line.
pub fn page_header(
    tile_content: impl IntoElement,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(rgb(p().divider))
        .child(
            div()
                .size(px(44.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .border_1()
                .border_color(rgb(p().border))
                .bg(rgb(p().surface))
                .child(tile_content),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(rgb(p().muted))
                        .child(detail.into()),
                ),
        )
}

/// Segmented choice: the selected option sits on the background, the rest on a tinted track.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    interactive(id)
        .h(px(28.0))
        .px_3()
        .flex()
        .items_center()
        .rounded(px(8.0))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .when(selected, |element| {
            element
                .bg(rgb(if p().dark { p().hover } else { p().background }))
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

/// Shell of a text field: 34 px, radius 10, a clear border that shows the control border on
/// hover and the accent while the input has focus. Pass the input with its own appearance off.
pub fn field_shell(
    id: impl Into<ElementId>,
    focus_handle: FocusHandle,
    input: impl IntoElement,
    width: f32,
) -> Stateful<Div> {
    div()
        .id(id)
        .track_focus(&focus_handle)
        .w(px(width))
        .max_w_full()
        .h(px(34.0))
        .px(px(10.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(10.0))
        .border_1()
        .border_color(rgb(p().input))
        .bg(rgb(p().surface))
        .text_size(px(13.0))
        .focus(|style| style.border_color(rgb(p().accent)))
        .child(div().w_full().child(input))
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
