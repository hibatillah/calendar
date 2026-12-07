//! Calendar floating layers: the days-shown popover and the time-zone menu under the day header,
//! the help menu, the keyboard shortcuts dialog and the command bar. The command bar and the
//! dialog are centred on the whole window over a dimmed backdrop; the popover and menus are
//! anchored to the control that opened them.

use super::navigation::{WEEK_DAY_LIMITS, day_count_limits};
use super::*;
use crate::service::snapshot::split_calendar_key;
use crate::theme::{CONTROL_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_XL, scrim};
use crate::widgets::{disabled_because, icon, kbd, menu, menu_item, tip};
use brief_model::EVENT_COLORS;
use gpui_kit::component::input::InputEvent;

const COMMAND_BAR_WIDTH: f32 = 560.0;
const COMMAND_ROW_HEIGHT: f32 = 32.0;
const SHORTCUTS_WIDTH: f32 = 520.0;
const DAY_COUNT_WIDTH: f32 = 188.0;
const CALENDAR_MENU_WIDTH: f32 = 264.0;

/// One entry of the command bar.
pub(super) struct Command {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    /// The shortcut shown at the right, when it has one.
    pub(super) keys: Option<&'static str>,
    pub(super) run: fn(&mut Shell, &mut Window, &mut Context<Shell>),
}

pub(super) static COMMANDS: [Command; 8] = [
    Command {
        id: "go-today",
        label: "Go to today",
        keys: Some("T"),
        run: |app, _, context| {
            app.go_today();
            context.notify();
        },
    },
    Command {
        id: "new-event",
        label: "New event",
        keys: Some("N"),
        run: |app, window, context| app.new_event(window, context),
    },
    Command {
        id: "view-day",
        label: "Switch to Day view",
        keys: Some("D"),
        run: |app, _, context| app.set_view(GridView::Day, context),
    },
    Command {
        id: "view-week",
        label: "Switch to Week view",
        keys: Some("W"),
        run: |app, _, context| app.set_view(GridView::Week, context),
    },
    Command {
        id: "view-month",
        label: "Switch to Month view",
        keys: Some("M"),
        run: |app, _, context| app.set_view(GridView::Month, context),
    },
    Command {
        id: "days-shown",
        label: "Change days shown",
        keys: None,
        run: |app, _, context| {
            if day_count_limits(app.view).is_some() {
                app.day_count_open = true;
                context.notify();
            }
        },
    },
    Command {
        id: "shortcuts",
        label: "Keyboard shortcuts",
        keys: Some("?"),
        run: |app, _, context| {
            app.shortcuts_open = true;
            context.notify();
        },
    },
    Command {
        id: "settings",
        label: "Open settings",
        keys: Some("Ctrl ,"),
        run: |app, window, context| app.show_settings(window, context),
    },
];

/// The commands whose name contains every word of `query`, in list order; all of them for an
/// empty query.
pub(super) fn matching_commands(query: &str) -> Vec<&'static Command> {
    let query = query.trim().to_lowercase();

    COMMANDS
        .iter()
        .filter(|command| {
            let label = command.label.to_lowercase();
            query.split_whitespace().all(|word| label.contains(word))
        })
        .collect()
}

/// The hint under the days-shown field: the limit of the view, in the words of the view.
pub(super) fn day_count_hint(view: GridView) -> Option<String> {
    let (least, most) = day_count_limits(view)?;
    let name = if view == GridView::Day { "Day" } else { "Week" };

    Some(format!("{name} view shows {least} to {most} days."))
}

/// Shortcuts by group, as the dialog lists them.
const SHORTCUT_GROUPS: [(&str, &[(&str, &str)]); 3] = [
    (
        "Calendar",
        &[
            ("T", "Go to today"),
            ("D", "Day view"),
            ("W", "Week view"),
            ("M", "Month view"),
            ("N", "New event"),
            ("Ctrl D", "Duplicate the event under the menu"),
            ("Del", "Delete the event under the menu"),
        ],
    ),
    (
        "Anywhere",
        &[
            ("Ctrl K", "Command bar"),
            ("Ctrl 1", "Calendar"),
            ("Ctrl 2", "Mail"),
            ("Ctrl ,", "Settings"),
            ("?", "Keyboard shortcuts"),
            ("Esc", "Close the open card"),
        ],
    ),
    (
        "Days shown popover",
        &[
            ("2 to 9", "Days in the week view (arrows up to 14)"),
            ("1 to 5", "Days in the day view"),
        ],
    ),
];

impl Shell {
    /// Whether any calendar floating layer is open (they close together on a click outside).
    pub(super) fn calendar_layer_open(&self) -> bool {
        self.day_count_open
            || self.zone_menu.is_some()
            || self.help_menu_open
            || self.view_menu_open
    }

    /// Closes the layers anchored to the day header row.
    pub(super) fn close_zone_and_days(&mut self) {
        self.day_count_open = false;
        self.day_count_limited = false;
        self.zone_menu = None;
    }

    /// Whether any floating dropdown (calendar layers, a calendar's "···" menu, the event menu)
    /// is open.
    pub(super) fn floating_open(&self) -> bool {
        self.calendar_layer_open() || self.calendar_menu.is_some() || self.event_menu.is_some()
    }

    /// The one way every floating dropdown closes: a click outside, the wheel, Esc and the window
    /// losing focus all land here, and the keyboard goes back to the window.
    pub(super) fn dismiss_floating(&mut self, window: &mut Window, context: &mut Context<Self>) {
        self.close_calendar_layers();
        self.calendar_menu = None;
        self.event_menu = None;
        self.focus.focus(window, context);
        context.notify();
    }

    pub(super) fn close_calendar_layers(&mut self) {
        self.day_count_open = false;
        self.day_count_limited = false;
        self.zone_menu = None;
        self.help_menu_open = false;
        self.view_menu_open = false;
    }

    /// Closes every shell overlay and the calendar's transient state, so none survives a change
    /// of app.
    pub(super) fn reset_overlays(&mut self) {
        self.close_calendar_layers();
        self.calendar_menu = None;
        self.delete_confirm = None;
        self.command_bar = None;
        self.shortcuts_open = false;
        self.multi_selected.clear();
        self.hover_slot = None;
        self.gesture = None;
    }

    /// Whether the command bar or the shortcuts dialog is open over the window.
    pub(super) fn dialog_open(&self) -> bool {
        self.command_bar.is_some() || self.shortcuts_open || self.delete_confirm.is_some()
    }

    pub(super) fn open_command_bar(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if self.settings_open || self.setup_locked() {
            return;
        }
        self.close_calendar_layers();
        let input =
            context.new(|context| InputState::new(window, context).placeholder("Type a command"));
        context
            .subscribe_in(
                &input,
                window,
                |app, _, event: &InputEvent, window, context| match event {
                    InputEvent::PressEnter { .. } => app.run_selected_command(window, context),
                    InputEvent::Change => {
                        // A new query starts at the best match again.
                        app.command_index = 0;
                        context.notify();
                    }
                    _ => context.notify(),
                },
            )
            .detach();
        input.focus_handle(context).focus(window, context);
        self.command_index = 0;
        self.command_bar = Some(input);
        context.notify();
    }

    pub(super) fn close_command_bar(&mut self, window: &mut Window, context: &mut Context<Self>) {
        if self.command_bar.take().is_some() {
            self.focus.focus(window, context);
            context.notify();
        }
    }

    pub(super) fn command_query(&self, context: &App) -> String {
        self.command_bar
            .as_ref()
            .map(|input| input.read(context).value().to_string())
            .unwrap_or_default()
    }

    fn run_selected_command(&mut self, window: &mut Window, context: &mut Context<Self>) {
        let query = self.command_query(context);
        let matches = matching_commands(&query);
        if let Some(command) = matches.get(self.command_index.min(matches.len().saturating_sub(1)))
        {
            self.run_command(command, window, context);
        }
    }

    /// Up and down move the highlight in the command list, stopping at its ends.
    pub(super) fn move_command_selection(&mut self, down: bool, context: &mut Context<Self>) {
        let query = self.command_query(context);
        let last = matching_commands(&query).len().saturating_sub(1);
        self.command_index = if down {
            (self.command_index + 1).min(last)
        } else {
            self.command_index.saturating_sub(1)
        };
        context.notify();
    }

    pub(super) fn run_command(
        &mut self,
        command: &'static Command,
        window: &mut Window,
        context: &mut Context<Self>,
    ) {
        self.close_command_bar(window, context);
        tracing::info!(action = "command_run", command = command.id);
        (command.run)(self, window, context);
    }

    /// Keys of the open days-shown popover: digits set the count, the arrows step it. True when
    /// used.
    pub(super) fn day_count_key(
        &mut self,
        event: &KeyDownEvent,
        context: &mut Context<Self>,
    ) -> bool {
        if !self.day_count_open || event.keystroke.modifiers.modified() {
            return false;
        }
        let current = self.visible_days();
        match event.keystroke.key.as_str() {
            "up" | "right" => self.set_day_count(current + 1, context),
            "down" | "left" => self.set_day_count(current - 1, context),
            key => match key.parse::<i64>() {
                Ok(count) if key.len() == 1 => self.set_day_count(count, context),
                _ => return false,
            },
        }

        true
    }

    /// A transparent layer under the popovers: a click anywhere else closes them and gives the
    /// keyboard back to the window. It starts `top` px down, so the day header row (the zone
    /// chips and the days button, which toggle their own layer) stays clickable above it.
    pub(super) fn calendar_layer_backdrop(
        &self,
        top: f32,
        context: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("calendar-layer-backdrop")
            .debug_selector(|| "calendar-layer-backdrop".into())
            .absolute()
            .inset_0()
            .top(px(top))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                context.listener(|app, _, window, context| app.dismiss_floating(window, context)),
            )
            .on_scroll(
                context.listener(|app, _, window, context| app.dismiss_floating(window, context)),
            )
    }

    /// The small "±" button at the far right of the day header row.
    pub(super) fn day_count_button(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();

        tip(div().id("day-count-button"), "Days shown")
            .debug_selector(|| "day-count-button".into())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .cursor_pointer()
            .size(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_MD))
            .when(self.day_count_open, |element| {
                element.bg(rgb(palette.hover))
            })
            .hover(|style| style.bg(rgb(palette.hover)))
            .child(icon("icons/plus.svg", 10.0, palette.muted))
            .child(icon("icons/minus.svg", 10.0, palette.muted))
            .on_click(context.listener(|app, _, _, context| {
                app.day_count_open = !app.day_count_open;
                app.day_count_limited = false;
                app.zone_menu = None;
                app.help_menu_open = false;
                context.notify();
            }))
    }

    /// The floating card of the days-shown field: a stepper and the limit of the view.
    pub(super) fn day_count_popover(
        &self,
        top: f32,
        context: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = p();
        let (least, most) = day_count_limits(self.view).unwrap_or(WEEK_DAY_LIMITS);
        let count = self.visible_days();
        let step = |id: &'static str, path: &'static str, enabled: bool, target: i64| {
            let button = div()
                .id(id)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .size(px(CONTROL_HEIGHT))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_MD))
                .child(icon(path, 14.0, palette.muted));
            if enabled {
                button
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .on_click(
                        context
                            .listener(move |app, _, _, context| app.set_day_count(target, context)),
                    )
            } else {
                button.opacity(0.4).cursor_default()
            }
        };
        let hint = day_count_hint(self.view).unwrap_or_default();

        menu()
            .id("day-count-popover")
            .absolute()
            .top(px(top))
            .right(px(8.0))
            .w(px(DAY_COUNT_WIDTH))
            .p(px(10.0))
            .gap(px(8.0))
            .rounded(px(RADIUS_XL))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Days shown"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(step(
                        "day-count-minus",
                        "icons/minus.svg",
                        count > least,
                        count - 1,
                    ))
                    .child(
                        div()
                            .id("day-count-value")
                            .debug_selector(|| "day-count-value".into())
                            .h(px(CONTROL_HEIGHT))
                            .w(px(64.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_LG))
                            .bg(rgb(palette.surface))
                            .border_1()
                            .border_color(rgb(palette.border))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(count.to_string()),
                    )
                    .child(step(
                        "day-count-plus",
                        "icons/plus.svg",
                        count < most,
                        count + 1,
                    )),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(if self.day_count_limited {
                        palette.foreground
                    } else {
                        palette.muted
                    }))
                    .child(hint),
            )
    }

    /// The help menu above the sidebar's help button: the command bar and the keyboard shortcuts.
    pub(super) fn help_menu(&self, context: &mut Context<Self>) -> impl IntoElement {
        menu()
            .id("help-menu")
            .absolute()
            .left(px(12.0))
            .bottom(px(44.0))
            .w(px(224.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                menu_item("help-command-bar", "Command bar", None, Some("Ctrl K")).on_click(
                    context.listener(|app, _, window, context| {
                        app.help_menu_open = false;
                        app.open_command_bar(window, context);
                    }),
                ),
            )
            .child(
                menu_item("help-shortcuts", "Keyboard shortcuts", None, Some("?")).on_click(
                    context.listener(|app, _, _, context| {
                        app.help_menu_open = false;
                        app.shortcuts_open = true;
                        context.notify();
                    }),
                ),
            )
            .child(
                menu_item("help-settings", "Settings", None, Some("Ctrl ,"))
                    .debug_selector(|| "help-settings".into())
                    .on_click(context.listener(|app, _, window, context| {
                        app.help_menu_open = false;
                        app.show_settings(window, context);
                    })),
            )
    }

    /// The view dropdown under the top bar's view button: Day, Week and Month.
    pub(super) fn view_menu(&self, context: &mut Context<Self>) -> impl IntoElement {
        menu()
            .id("view-menu")
            .absolute()
            // Under the view button: right of it sit Today, the arrows and the window controls.
            .right(px(250.0))
            .top(px(crate::theme::HEADER_HEIGHT - 6.0))
            .w(px(160.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .children(
                [
                    (GridView::Day, "view-day", "Day", "D"),
                    (GridView::Week, "view-week", "Week", "W"),
                    (GridView::Month, "view-month", "Month", "M"),
                ]
                .map(|(view, id, label, key)| {
                    menu_item(id, label, Some(self.view == view), Some(key)).on_click(
                        context.listener(move |app, _, _, context| {
                            app.view_menu_open = false;
                            app.set_view(view, context);
                        }),
                    )
                }),
            )
    }

    /// A dimmed layer over the whole window with its card centred; a click outside closes it.
    pub(super) fn centered_dialog(
        id: &'static str,
        card: impl IntoElement,
        context: &mut Context<Self>,
        close: fn(&mut Shell, &mut Window, &mut Context<Shell>),
    ) -> Stateful<Div> {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(scrim())
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                context.listener(move |app, _, window, context| close(app, window, context)),
            )
            .on_scroll(|_, _, context| context.stop_propagation())
            .child(card)
    }

    /// The command bar: a search field and the matching commands, centred on the window.
    pub(super) fn command_bar_view(&self, context: &mut Context<Self>) -> Option<Stateful<Div>> {
        let input = self.command_bar.as_ref()?;
        let palette = p();
        let query = self.command_query(context);
        let matches = matching_commands(&query);
        let empty = matches.is_empty();
        let selected = self.command_index.min(matches.len().saturating_sub(1));
        let card = menu()
            .id("command-bar")
            .debug_selector(|| "command-bar".into())
            .w(px(COMMAND_BAR_WIDTH))
            .max_h(px(420.0))
            .p(px(0.0))
            .rounded(px(RADIUS_XL))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, context| {
                context.stop_propagation()
            })
            .child(
                div()
                    .h(px(46.0))
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .text_size(px(14.0))
                    .child(icon("icons/command.svg", 15.0, palette.muted))
                    .child(div().flex_1().child(Input::new(input).appearance(false))),
            )
            .child(
                div()
                    .id("command-list")
                    .p(px(5.0))
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(matches.into_iter().enumerate().map(|(index, command)| {
                        menu_item(command.id, command.label, None, command.keys)
                            .h(px(COMMAND_ROW_HEIGHT))
                            .when(index == selected, |row| row.bg(rgb(palette.menu_hover)))
                            .on_click(context.listener(move |app, _, window, context| {
                                app.run_command(command, window, context)
                            }))
                    }))
                    .when(empty, |element| {
                        element.child(
                            div()
                                .h(px(COMMAND_ROW_HEIGHT))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .text_color(rgb(palette.muted))
                                .child("No command matches"),
                        )
                    }),
            );

        Some(Self::centered_dialog(
            "command-bar-layer",
            card,
            context,
            |app, window, context| app.close_command_bar(window, context),
        ))
    }

    /// Hides a shown calendar or shows a hidden one; the multi-selection ends with it.
    pub(super) fn toggle_calendar_visibility(&mut self, calendar_key: &str) {
        self.multi_selected.clear();
        if !self.hidden_calendars.remove(calendar_key) {
            self.hidden_calendars.insert(calendar_key.to_owned());
        }
    }

    /// Keeps only `calendar_key` visible among every calendar of every account.
    pub(super) fn show_only_calendar(&mut self, calendar_key: &str) {
        self.multi_selected.clear();
        self.hidden_calendars = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .filter(|calendar| calendar.key != calendar_key)
            .map(|calendar| calendar.key.clone())
            .collect();
    }

    /// The "···" menu of a sidebar calendar. Colours, the default calendar, tray reminders and
    /// removal have no write path or preference yet, so they are drawn off with the reason.
    pub(super) fn calendar_menu_view(
        &self,
        window: &Window,
        context: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (key, position) = self.calendar_menu.as_ref()?;
        let palette = p();
        let (left, top) = super::details::menu_origin(
            (f32::from(position.x), f32::from(position.y)),
            (CALENDAR_MENU_WIDTH, 372.0),
            (
                f32::from(window.viewport_size().width),
                f32::from(window.viewport_size().height),
            ),
        );
        let hidden = self.hidden_calendars.contains(key);
        let (only_key, toggle_key, default_key, tray_key, clear_key) = (
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
        );
        let extras = self.snapshot.calendar_extras(key);
        let account = split_calendar_key(key).map(|(account_id, _)| account_id.to_owned());
        let can_edit_colors = account.as_deref().is_some_and(|account_id| {
            self.snapshot
                .account_extras(account_id)
                .can_edit_calendar_colors
        });
        let calendar = self
            .snapshot
            .accounts
            .iter()
            .flat_map(|account| account.calendars.iter())
            .find(|calendar| &calendar.key == key);
        let shown_color = self
            .calendar_color_override(key)
            .or(calendar.map(|calendar| calendar.color));
        let pending = self.calendar_color_pending(key);
        let writable = calendar.is_some_and(|calendar| calendar.writable);
        let separator = || div().h(px(1.0)).my(px(4.0)).bg(rgb(palette.border));
        let off = |row: Stateful<Div>, reason: &'static str| disabled_because(row, reason);
        let caption = if let Some(pending) = pending {
            if pending.unknown {
                "Could not be confirmed"
            } else {
                "Saving the colour in Google"
            }
        } else if can_edit_colors {
            "Changes the calendar on every device"
        } else {
            "Reconnect Google to change colours"
        };
        let color_key = key.clone();
        let retry_key = key.clone();

        Some(
            div()
                .id("calendar-menu-layer")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    context
                        .listener(|app, _, window, context| app.dismiss_floating(window, context)),
                )
                .on_scroll(
                    context
                        .listener(|app, _, window, context| app.dismiss_floating(window, context)),
                )
                .child(
                    menu()
                        .id("calendar-menu")
                        .debug_selector(|| "calendar-menu".into())
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(CALENDAR_MENU_WIDTH))
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, context| {
                            context.stop_propagation()
                        })
                        .child(
                            div()
                                .h(px(30.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .size(px(10.0))
                                        .rounded_full()
                                        .bg(rgb(shown_color.unwrap_or(palette.muted))),
                                )
                                .child(div().flex_1().child("Colour"))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(rgb(palette.muted))
                                        .child(shown_color.map_or("", Shell::colour_name)),
                                ),
                        )
                        .when(can_edit_colors, |menu| {
                            menu.child(
                                div()
                                    .px(px(10.0))
                                    .pb(px(4.0))
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(EVENT_COLORS.iter().map(|color| {
                                        let key = color_key.clone();
                                        let rgb_value = color.rgb;

                                        colors::swatch(
                                            format!("calendar-color-{}", color.color_id).into(),
                                            color,
                                            shown_color == Some(color.rgb),
                                            18.0,
                                        )
                                        .on_click(
                                            context.listener(move |app, _, _, context| {
                                                app.choose_calendar_color(&key, rgb_value, context)
                                            }),
                                        )
                                    })),
                            )
                        })
                        .child(
                            div()
                                .px(px(10.0))
                                .pb(px(4.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(11.0))
                                .text_color(rgb(palette.muted))
                                .child(caption)
                                .when(pending.is_some_and(|pending| pending.unknown), |row| {
                                    row.child(
                                        div()
                                            .id("calendar-color-retry")
                                            .cursor_pointer()
                                            .text_color(rgb(palette.foreground))
                                            .child("Retry")
                                            .on_click(context.listener(
                                                move |app, _, _, context| {
                                                    app.retry_calendar_color(&retry_key, context)
                                                },
                                            )),
                                    )
                                })
                                .when(!can_edit_colors, |row| {
                                    row.child(
                                        div()
                                            .id("calendar-color-reconnect")
                                            .cursor_pointer()
                                            .text_color(rgb(palette.foreground))
                                            .child("Reconnect")
                                            .on_click(context.listener(
                                                |app, _, window, context| {
                                                    app.calendar_menu = None;
                                                    app.open_settings("accounts", window, context)
                                                },
                                            )),
                                    )
                                }),
                        )
                        .child(separator())
                        .child({
                            let row = menu_item(
                                "calendar-menu-default",
                                if extras.is_default {
                                    "Default calendar"
                                } else {
                                    "Make default calendar"
                                },
                                Some(extras.is_default),
                                None,
                            );
                            if writable && !extras.is_default {
                                row.on_click(context.listener(move |app, _, _, context| {
                                    app.make_default_calendar(&default_key);
                                    app.calendar_menu = None;
                                    context.notify();
                                }))
                            } else if extras.is_default {
                                // Choosing it again goes back to the primary writable calendar.
                                row.on_click(context.listener(move |app, _, _, context| {
                                    if let Some((account_id, _)) = split_calendar_key(&clear_key) {
                                        app.handle.clear_default_calendar(account_id);
                                    }
                                    app.calendar_menu = None;
                                    context.notify();
                                }))
                            } else {
                                off(row, "This calendar is read-only")
                            }
                        })
                        .child(
                            menu_item("calendar-menu-only", "Show only this calendar", None, None)
                                .on_click(context.listener(move |app, _, _, context| {
                                    app.show_only_calendar(&only_key);
                                    app.calendar_menu = None;
                                    context.notify();
                                })),
                        )
                        .child(
                            menu_item(
                                "calendar-menu-toggle",
                                if hidden {
                                    "Show calendar"
                                } else {
                                    "Hide calendar"
                                },
                                None,
                                None,
                            )
                            .on_click(context.listener(
                                move |app, _, _, context| {
                                    app.toggle_calendar_visibility(&toggle_key);
                                    app.calendar_menu = None;
                                    context.notify();
                                },
                            )),
                        )
                        .child(separator())
                        .child(
                            menu_item(
                                "calendar-menu-tray",
                                "Show reminders in the tray",
                                None,
                                None,
                            )
                            .child(crate::widgets::switch(extras.show_reminders))
                            .on_click(context.listener(
                                move |app, _, _, context| {
                                    app.toggle_calendar_reminders(&tray_key);
                                    context.notify();
                                },
                            )),
                        )
                        .child(separator())
                        .child(
                            menu_item("calendar-menu-open", "Open in Google Calendar", None, None)
                                .on_click(context.listener(|app, _, _, context| {
                                    app.calendar_menu = None;
                                    context.open_url("https://calendar.google.com/calendar/");
                                    context.notify();
                                })),
                        )
                        .child(separator())
                        .child(off(
                            menu_item(
                                "calendar-menu-remove",
                                "Remove calendar from list",
                                None,
                                None,
                            )
                            .text_color(rgb(palette.destructive)),
                            "Not available yet",
                        )),
                ),
        )
    }

    /// The keyboard shortcuts dialog, centred on the window.
    pub(super) fn shortcuts_view(&self, context: &mut Context<Self>) -> Stateful<Div> {
        let palette = p();
        let card =
            menu()
                .id("shortcuts-dialog")
                .debug_selector(|| "shortcuts-dialog".into())
                .w(px(SHORTCUTS_WIDTH))
                .max_h(px(500.0))
                .p(px(0.0))
                .rounded(px(RADIUS_XL))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, context| {
                    context.stop_propagation()
                })
                .child(
                    div()
                        .h(px(46.0))
                        .pl(px(16.0))
                        .pr(px(8.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .child("Keyboard shortcuts"),
                        )
                        .child(
                            crate::widgets::nav_button("close-editor", "icons/x.svg", 16.0)
                                .on_click(context.listener(|app, _, _, context| {
                                    app.shortcuts_open = false;
                                    context.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("shortcuts-list")
                        .px(px(16.0))
                        .pb(px(12.0))
                        .overflow_y_scroll()
                        .children(SHORTCUT_GROUPS.iter().map(|(group, rows)| {
                            div()
                                .child(
                                    div()
                                        .mt(px(12.0))
                                        .mb(px(4.0))
                                        .child(crate::widgets::micro_label(*group)),
                                )
                                .children(rows.iter().map(|(keys, label)| {
                                    div()
                                        .h(px(30.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(13.0))
                                        .child(*label)
                                        .child(div().flex().gap(px(4.0)).children(
                                            keys.split(' ').map(|key| kbd(key.to_owned())),
                                        ))
                                }))
                        })),
                );

        Self::centered_dialog("shortcuts-layer", card, context, |app, _, context| {
            app.shortcuts_open = false;
            context.notify();
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::navigation::{DAY_VIEW_DAY_LIMITS, WEEK_DAY_LIMITS};
    use super::{day_count_hint, matching_commands};
    use crate::app::GridView;
    use core::prelude::v1::test;

    #[test]
    fn the_command_bar_filters_by_every_word_of_the_query() {
        assert_eq!(matching_commands("").len(), super::COMMANDS.len());
        let names: Vec<_> = matching_commands("view week")
            .iter()
            .map(|command| command.id)
            .collect();
        assert_eq!(names, ["view-week"]);
        assert!(matching_commands("zzz").is_empty());
        assert_eq!(matching_commands("  TODAY ")[0].id, "go-today");
    }

    #[test]
    fn the_hint_names_the_limits_of_the_view() {
        assert_eq!(
            day_count_hint(GridView::Week).as_deref(),
            Some("Week view shows 2 to 14 days.")
        );
        assert_eq!(
            day_count_hint(GridView::Day).as_deref(),
            Some("Day view shows 1 to 5 days.")
        );
        assert_eq!(day_count_hint(GridView::Month), None);
        assert_eq!((WEEK_DAY_LIMITS, DAY_VIEW_DAY_LIMITS), ((2, 14), (1, 5)));
    }
}
