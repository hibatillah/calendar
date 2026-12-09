//! Small shared elements drawn from the Monochrome palette: buttons, chips, switches, banners.
//!
//! Every interactive element stops the mouse press from reaching a drag region behind it, so a
//! click on a button never starts a window move.

use crate::theme::{
    CONTROL_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, RADIUS_XS, SEGMENT_HEIGHT, p,
};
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
        .size(px(CONTROL_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_LG))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(icon(path, 15.0, color))
}

/// The content of a tooltip: one short line on the primary surface, shortcut in mono.
struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = p();

        let (label, keys) = tip_parts(&self.0);

        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(CONTROL_HEIGHT))
            .px(px(8.0))
            .rounded(px(crate::theme::RADIUS_SEGMENT))
            .bg(rgb(palette.primary))
            .text_color(rgb(palette.on_primary))
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .font_family(crate::fonts::SANS)
            .child(label.to_owned())
            .when_some(keys, |element, keys| {
                element.child(
                    div()
                        .opacity(0.7)
                        .font_family(crate::fonts::MONO)
                        .text_size(px(10.5))
                        .child(keys),
                )
            })
    }
}

/// The 1 px drop under raised controls (secondary buttons, search fields, the chosen tab).
pub fn raised_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, if p().dark { 0.3 } else { 0.05 }),
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Section label in UPPERCASE: CALENDARS, INBOXES, LABELS, TODAY.
pub fn micro_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().muted))
        .child(text.into().to_uppercase())
}

/// A tooltip text such as `Settings (Ctrl+,)` split into the label and the keys as the canvas
/// draws them (`Ctrl ,`); a text without a trailing bracket has no keys.
fn tip_parts(text: &str) -> (&str, Option<String>) {
    match text
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
    {
        Some((label, keys)) if !keys.is_empty() => (label, Some(keys.replace('+', " "))),
        _ => (text, None),
    }
}

/// A floating menu card: 5 px inside, radius 12, the overlay shadow.
pub fn menu() -> Div {
    let palette = p();

    div()
        .flex()
        .flex_col()
        .p(px(5.0))
        .rounded(px(RADIUS_XL))
        .bg(rgb(palette.popover))
        .border_1()
        .border_color(rgb(palette.border))
        .shadow(overlay_shadow())
        .text_size(px(13.0))
        .text_color(rgb(palette.foreground))
}

/// One 30 px menu row: an optional 14 px check column, the label and a muted key at the right.
/// `checked` is `None` for a menu without checks; the checked row is highlighted.
pub fn menu_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: Option<bool>,
    key: Option<&'static str>,
) -> Stateful<Div> {
    let palette = p();

    interactive(id)
        .h(px(30.0))
        .px(px(10.0))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(9.0))
        .rounded(px(RADIUS_MD))
        .when(checked == Some(true), |element| {
            element.bg(rgb(palette.menu_hover))
        })
        .hover(|style| style.bg(rgb(palette.menu_hover)))
        .when_some(checked, |element, checked| {
            element.child(div().w(px(14.0)).flex_shrink_0().when(checked, |element| {
                element.child(icon("icons/check.svg", 14.0, palette.foreground))
            }))
        })
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .when_some(key, |element, key| {
            element.child(
                div()
                    .font_family(crate::fonts::MONO)
                    .text_size(px(10.5))
                    .text_color(rgb(palette.muted))
                    .child(key),
            )
        })
}

/// A menu row with a leading icon, the label and optional trailing content (a muted value, a
/// chevron, a switch).
pub fn menu_item_icon(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    trailing: Option<AnyElement>,
) -> Stateful<Div> {
    let palette = p();

    interactive(id)
        .h(px(30.0))
        .px(px(10.0))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(9.0))
        .rounded(px(RADIUS_MD))
        .hover(|style| style.bg(rgb(palette.menu_hover)))
        .child(
            div()
                .w(px(16.0))
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(icon(icon_path, 14.0, palette.muted)),
        )
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .children(trailing)
}

/// The tooltip of an icon button, by id; empty for none.
fn nav_label(id: &str) -> &'static str {
    match id {
        "previous" => "Previous",
        "next" => "Next",
        "new-event" => "New event",
        "month-prev" => "Previous month",
        "month-next" => "Next month",
        "add-settings-account" => "Add Google account",
        "close-editor" | "compose-close" | "mail-notice-dismiss" => "Close",
        "agenda-open-icon" => "Open Brief",
        "sheet-more" => "More",
        "sheet-panel" => "Not available yet",
        "calendar-help" => "Help",
        "close-settings" => "Close",
        _ => "",
    }
}

fn tip_if<E: StatefulInteractiveElement>(element: E, text: &'static str) -> E {
    if text.is_empty() {
        element
    } else {
        tip(element, text)
    }
}

/// Gives an icon-only control a tooltip (shown after the pointer rests on it) that names the
/// action and, in brackets, its shortcut, for example `New message (C)`.
pub fn tip<E: StatefulInteractiveElement>(element: E, text: impl Into<SharedString>) -> E {
    let text = text.into();

    element.tooltip(move |_, context| context.new(|_| Tip(text.clone())).into())
}

/// 28 px square icon button of the shell's top rows: `icon_size` is 14 for arrows, 16 for actions.
pub fn nav_button(id: &'static str, path: &'static str, icon_size: f32) -> Stateful<Div> {
    tip_if(interactive(id), nav_label(id))
        .size(px(CONTROL_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_LG))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(icon(path, icon_size, p().muted))
}

/// Outlined button with an optional leading icon: 28 px, radius 9, medium label.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(CONTROL_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(rgb(p().border))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().foreground))
        .hover(|style| style.bg(rgb(p().hover)))
        .child(label.into())
}

/// Secondary button of the top toolbar: the surface fill with a 1 px border and no shadow, 28 px.
/// The view dropdown, Today and the previous/next group all share this look.
pub fn secondary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    secondary_shell(interactive(id))
        .px(px(10.0))
        .child(label.into())
}

/// Like [`secondary_button`] with custom content, such as an icon before the label.
pub fn secondary_button_with(id: impl Into<ElementId>, content: impl IntoElement) -> Stateful<Div> {
    secondary_shell(interactive(id))
        .gap(px(6.0))
        .px(px(10.0))
        .child(content)
}

fn secondary_shell(element: Stateful<Div>) -> Stateful<Div> {
    let palette = p();

    element
        .h(px(CONTROL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .gap(px(6.0))
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(palette.foreground))
        .hover(|style| style.bg(rgb(palette.hover)))
}

/// Text-only button without a border.
pub fn ghost_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(CONTROL_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(RADIUS_LG))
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
        .h(px(CONTROL_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(RADIUS_LG))
        .bg(rgb(p().primary))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().on_primary))
        .hover(|style| style.opacity(0.9))
        .child(content)
}

/// Destructive action: red label on a 10 % red tint, a little stronger on hover.
pub fn danger_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    interactive(id)
        .h(px(CONTROL_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(RADIUS_LG))
        .bg(rgb(p().destructive).opacity(0.1))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().destructive))
        .hover(|style| style.bg(rgb(p().destructive).opacity(0.16)))
        .child(label.into())
}

/// A button that cannot be pressed: muted with the arrow cursor. It must not set `hover` again
/// (GPUI asserts one hover style per element); build it without a click handler.
/// Like [`disabled`], and the layer on top explains why in a tooltip.
pub fn disabled_because(element: Stateful<Div>, reason: &'static str) -> Stateful<Div> {
    element.relative().opacity(0.4).cursor_default().child(
        tip(div().id(reason), reason)
            .absolute()
            .inset_0()
            .cursor_default()
            .occlude(),
    )
}

/// The visual of an on/off switch (32 x 18, 14 px knob): the primary track when on. Wrap it in a
/// clickable element.
pub fn switch(on: bool) -> Div {
    div()
        .w(px(32.0))
        .h(px(18.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(if on { p().primary } else { p().switch_off }))
        .child(
            div()
                .absolute()
                .top(px(2.0))
                .left(px(if on { 16.0 } else { 2.0 }))
                .size(px(14.0))
                .rounded_full()
                .shadow_sm()
                .bg(rgb(p().background)),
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
        .rounded(px(RADIUS_SM))
        .bg(rgb(p().sidebar_selected))
        .text_size(px(11.0))
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Keycap for shortcut hints: Geist Mono 10.5 in a 1 px ring.
pub fn kbd(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(RADIUS_XS))
        .border_1()
        .border_color(rgb(p().border))
        .font_family(crate::fonts::MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(10.5))
        .text_color(rgb(p().muted))
        .child(text.into())
}

/// Neutral grey at `alpha`: the keycap fill on a primary button, whichever way it is inverted.
fn rgba_gray(alpha: f32) -> Hsla {
    hsla(0.0, 0.0, 0.5, alpha)
}

/// Keycap on a primary button (a shortcut hint inside Send or New message).
pub fn kbd_on_primary(text: impl Into<SharedString>) -> Div {
    let palette = p();
    div()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(RADIUS_XS))
        .bg(rgba_gray(0.28))
        .font_family(crate::fonts::MONO)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(10.5))
        .text_color(rgb(palette.on_primary))
        .child(text.into())
}

/// Accent at 10 % (15 % on dark): the selected row of a list.
pub fn accent_subtle() -> Hsla {
    rgb(p().accent)
        .opacity(if p().dark { 0.15 } else { 0.10 })
        .into()
}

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
                .rounded(px(crate::theme::RADIUS_XL))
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
        Tone::Info => (rgb(palette.sidebar_selected).into(), palette.muted),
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
        .rounded(px(crate::theme::RADIUS_LG))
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
        .rounded(px(RADIUS_SM))
        .bg(rgb(p().primary))
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(p().on_primary))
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
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(rgb(p().border))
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
        .rounded(px(crate::theme::RADIUS_LG))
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
        .rounded(px(crate::theme::RADIUS_XL))
        .border_1()
        .border_color(rgb(p().border))
        .bg(rgb(p().surface))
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
        .min_h(px(52.0))
        .px(px(14.0))
        .py(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .when(!description.is_empty(), |element| {
                    element.child(
                        div()
                            .mt(px(2.0))
                            .text_size(px(11.5))
                            .line_height(px(15.0))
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
                row.border_t_1().border_color(rgb(p().border_subtle))
            })
        }))
}

/// A group of settings rows in one card, 16 px above the next group. A `summary` becomes an info
/// Alert (the group's title and the sentence) directly under the card.
pub fn setting_group(
    title: impl Into<SharedString>,
    summary: Option<SharedString>,
    rows: impl IntoIterator<Item = Div>,
) -> Div {
    let title = title.into();

    div()
        .mb(px(16.0))
        .child(setting_card(rows))
        .when_some(summary, |element, summary| {
            element.child(
                settings_alert(format!("alert-{title}"), title, summary)
                    .mt(px(16.0))
                    .mb_0(),
            )
        })
}

/// A quiet note: a fill close to the settings card's, a hairline border, a muted icon, a title in
/// the foreground colour and a muted 12 px sentence. 16 px below, like a settings group.
pub fn settings_alert(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
) -> Stateful<Div> {
    let palette = p();

    div()
        .id(id)
        .mb(px(16.0))
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .items_start()
        .gap(px(10.0))
        .rounded(px(crate::theme::RADIUS_XL))
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.note_fill()))
        .child(
            div()
                .mt(px(1.0))
                .child(icon("icons/info.svg", 14.0, palette.muted)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.foreground))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .text_color(rgb(palette.muted))
                        .child(message.into()),
                ),
        )
}

/// One card of settings rows with dividers between them, on the settings menu's fill.
pub fn setting_card(rows: impl IntoIterator<Item = Div>) -> Div {
    card().bg(rgb(p().sidebar)).child(setting_rows(rows))
}

/// Segmented choice (shadcn Tabs): 24 px tabs on a muted track with a 3 px inset. The chosen tab is
/// a slightly lighter fill with a 1 px border and no shadow; the rest are muted text on the track.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let palette = p();

    interactive(id)
        .h(px(SEGMENT_HEIGHT))
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(crate::theme::RADIUS_SEGMENT))
        .border_1()
        .border_color(transparent_black())
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .when(selected, |element| {
            element
                .bg(rgb(crate::theme::mix(
                    palette.foreground,
                    palette.track,
                    0.08,
                )))
                .border_color(rgb(palette.border))
                .text_color(rgb(palette.foreground))
        })
        .when(!selected, |element| element.text_color(rgb(palette.muted)))
        .child(label.into())
}

/// Track that holds [`segment`]s: its own muted fill, 3 px inset, no shadow.
pub fn segmented() -> Div {
    div()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .flex()
        .flex_shrink_0()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(RADIUS_LG))
        .bg(rgb(p().track))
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
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(rgb(p().border))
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
