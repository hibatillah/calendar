use super::*;

pub(super) use crate::widgets::{button, nav_button};

/// What the "···" button of a calendar row runs when pressed.
pub(super) type MenuOpener = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// What a click on a calendar's tile runs (it shows or hides the calendar).
pub(super) type TileClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The calendar's tile: a 16 px rounded square, filled while the calendar is shown and an outline
/// while it is hidden, with a feed glyph on a subscribed calendar.
pub(super) fn calendar_tile(color: u32, filled: bool, feed: bool) -> Div {
    div()
        .size(px(16.0))
        .flex_shrink_0()
        .rounded(px(5.0))
        .border(px(1.5))
        .border_color(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .when(filled, |tile| tile.bg(rgb(color)))
        .when(feed, |tile| {
            tile.child(crate::widgets::icon(
                "icons/rss.svg",
                10.0,
                if filled { p().on_today } else { color },
            ))
        })
}

/// A calendar row under an account: the tile, the name, the Default tag and the hover "···" menu.
/// `current` gives it the sidebar's selected fill (its events panel is open).
pub(super) fn calendar_toggle(
    identifier: SharedString,
    title: SharedString,
    color: u32,
    visible: bool,
    default_tag: bool,
    open_menu: Option<MenuOpener>,
) -> Stateful<Div> {
    calendar_row(
        identifier,
        title,
        color,
        (visible, false, false),
        default_tag,
        open_menu,
        None,
    )
}

/// [`calendar_toggle`] with a feed glyph, a current-row fill and a tile of its own.
pub(super) fn calendar_row(
    identifier: SharedString,
    title: SharedString,
    color: u32,
    (visible, feed, current): (bool, bool, bool),
    default_tag: bool,
    open_menu: Option<MenuOpener>,
    on_tile: Option<TileClick>,
) -> Stateful<Div> {
    let group = SharedString::from(format!("{identifier}-group"));
    let more = SharedString::from(format!("{identifier}-more"));
    let tile_id = SharedString::from(format!("{identifier}-tile"));
    let palette = p();
    let tile = calendar_tile(color, visible, feed);

    div()
        .id(identifier)
        .group(group.clone())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, context| {
            context.stop_propagation()
        })
        .h(px(28.0))
        .pl(px(8.0))
        .pr(px(4.0))
        .flex()
        .items_center()
        .gap(px(9.0))
        .rounded(px(crate::theme::RADIUS_MD))
        .cursor_pointer()
        .when(current, |row| row.bg(rgb(palette.sidebar_selected)))
        .when(!current, |row| {
            row.hover(|style| style.bg(rgb(p().sidebar_hover)))
        })
        .child(match on_tile {
            Some(on_tile) => div()
                .id(tile_id)
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .on_click(move |event, window, context| {
                    context.stop_propagation();
                    on_tile(event, window, context)
                })
                .child(tile)
                .into_any_element(),
            None => tile.into_any_element(),
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(rgb(if visible {
                    palette.foreground
                } else {
                    palette.muted
                }))
                .child(title),
        )
        .when(default_tag, |row| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .text_color(rgb(palette.muted))
                    .child("Default"),
            )
        })
        // The "···" button shows while the pointer is over the row.
        .when_some(open_menu, |row, open_menu| {
            row.child(
                div()
                    .id(more)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, move |event, window, context| {
                        context.stop_propagation();
                        open_menu(event, window, context)
                    })
                    .size(px(20.0))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(crate::theme::RADIUS_SM))
                    .invisible()
                    .group_hover(group, |style| style.visible())
                    .hover(|style| style.bg(rgb(p().hover)))
                    .child(crate::widgets::icon(
                        "icons/ellipsis.svg",
                        14.0,
                        palette.muted,
                    )),
            )
        })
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
                .max_h(px(640.0))
                .overflow_hidden()
                .rounded(px(crate::theme::RADIUS_XL))
                .bg(rgb(p().popover))
                .border_1()
                .border_color(rgb(p().border))
                .shadow(crate::widgets::overlay_shadow())
                .child(content),
        )
}
