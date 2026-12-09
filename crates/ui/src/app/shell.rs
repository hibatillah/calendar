//! The window's layout: the open app's sidebar, then the content column with its header.
//! What is inside each app is drawn by the app (`modules.rs` lists them); overlays (event popover,
//! compose, the Turn on Mail step) sit above the three columns.

use super::*;

impl Render for Shell {
    fn render(&mut self, window: &mut Window, context: &mut Context<Self>) -> impl IntoElement {
        let palette = p();
        self.viewport_width = f32::from(window.viewport_size().width);
        if !self.settings_open && self.module == Module::Calendar {
            self.ensure_sheet(window, context);
        }
        self.tick_form_anim(window);
        self.sync_day_count_input(window, context);
        let mut root = div()
            .id("brief-app")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .text_color(rgb(palette.foreground))
            .text_size(px(13.0))
            .bg(rgb(palette.background))
            .font_family(crate::fonts::SANS)
            .on_key_down(
                context.listener(|app, event: &KeyDownEvent, window, context| {
                    // The tray flyout is a separate view of today: it has no shortcuts and must
                    // never switch the hidden main window's module.
                    if app.agenda_only {
                        if event.keystroke.key == "escape" {
                            app.escape_topmost(window, context);
                        }
                        return;
                    }
                    if app.command_bar.is_some()
                        && matches!(event.keystroke.key.as_str(), "up" | "down")
                    {
                        app.move_command_selection(event.keystroke.key == "down", context);
                        return;
                    }
                    if app.picker_key(event, context) {
                        return;
                    }
                    if app.event_menu_key(event, window, context) {
                        return;
                    }
                    let control_k = event.keystroke.modifiers.control
                        && event.keystroke.key == "k"
                        && app.module == Module::Calendar;
                    // Same guards as Ctrl+1/2: only the command bar itself may be open.
                    if control_k
                        && !app.settings_open
                        && !app.setup_locked()
                        && (app.command_bar.is_some() || !app.modal_open())
                    {
                        if app.command_bar.is_some() {
                            app.close_command_bar(window, context);
                        } else {
                            app.open_command_bar(window, context);
                        }
                        return;
                    }
                    // Digits and arrows set the days shown, never inside a text field or a dialog.
                    if !app.modal_open()
                        && !app.settings_open
                        && !app.text_input_focused(window, context)
                        && app.day_count_key(event, context)
                    {
                        return;
                    }
                    if !app.modal_open() && app.shell_shortcut(event, window, context) {
                        return;
                    }
                    let plain = !event.keystroke.modifiers.control
                        && !event.keystroke.modifiers.alt
                        && !event.keystroke.modifiers.platform;
                    // Plain keys are commands only when nothing modal is open and no text field
                    // has the focus.
                    let free = !app.modal_open()
                        && !app.settings_open
                        && app.selected.is_none()
                        && !app.text_input_focused(window, context);
                    if free && plain && app.module == Module::Mail {
                        app.mail_key(event, window, context);
                    }
                    if free && plain && app.module == Module::Calendar {
                        match event.keystroke.key.as_str() {
                            "d" => app.set_view(GridView::Day, context),
                            "w" => app.set_view(GridView::Week, context),
                            "m" => app.set_view(GridView::Month, context),
                            "t" => {
                                app.go_today();
                                context.notify();
                            }
                            "n" => app.new_event(window, context),
                            _ if event.keystroke.key_char.as_deref() == Some("?") => {
                                app.shortcuts_open = true;
                                context.notify();
                            }
                            _ => (),
                        }
                    }
                    if event.keystroke.key == "escape" {
                        app.escape_topmost(window, context);
                    }
                }),
            )
            .on_mouse_move(
                context.listener(|app, event: &MouseMoveEvent, window, context| {
                    app.move_gesture(event.position, window, context)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                context.listener(|app, _, window, context| app.finish_gesture(window, context)),
            );
        if self.agenda_only {
            // The flyout paints its own surface over the whole window, so no area stays unpainted
            // below the content while the window is still being fitted to it.
            return root
                .bg(rgb(palette.popover))
                .child(self.agenda(window, context))
                .into_any_element();
        }

        let entry = modules::entry(self.module);
        let compact = self.header_is_compact(window);
        // Settings is a dialog over the open app, which stays drawn underneath.
        let (sidebar_width, sidebar, header, content, overlay) = (
            entry.sidebar_width,
            (entry.sidebar)(self, context),
            (entry.header)(self, compact, context),
            (entry.content)(self, window, context),
            (entry.overlay)(self, context),
        );
        let column = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(palette.background))
            .when(!self.sidebar_hidden, |element| {
                element.border_l_1().border_color(rgb(palette.border))
            })
            .child(self.view_header(header, compact, context))
            .child(content)
            .children(overlay);
        root = root
            .when(!self.sidebar_hidden, |root| {
                root.child(
                    div()
                        .w(px(sidebar_width))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .bg(rgb(palette.sidebar))
                        .child(sidebar),
                )
            })
            .children(self.upcoming_panel_view(context))
            .child(column);
        if self.selected.is_some() && !self.settings_open && self.module == Module::Calendar {
            if let Some(zones) = self.snap_zone_previews(window) {
                root = root.child(zones);
            }
            if self.sheet.is_some() {
                root = root.child(self.sheet_view(window, context));
            }
            if let Some(popover) = self.sheet_popover(window, context) {
                root = root.child(popover);
            }
        }
        if self.event_menu.is_some() && !self.settings_open && self.module == Module::Calendar {
            root = root.child(self.event_menu_view(window, context));
        }
        if self.mail.composing() && !self.settings_open {
            root = root.child(self.compose_view(context));
        }
        if self.settings_open {
            root = root.child(self.settings_dialog(window, context));
        }
        if let Some(consent) = self.consent_view(context) {
            root = root.child(consent);
        }
        if self.module == Module::Calendar && !self.settings_open {
            if self.help_menu_open {
                // The whole window: a click anywhere else closes the menu.
                root = root.child(self.calendar_layer_backdrop(0.0, context));
                root = root.child(self.help_menu(context));
            }
            if self.view_menu_open {
                root = root.child(self.calendar_layer_backdrop(0.0, context));
                root = root.child(self.view_menu(context));
            }
            if let Some(menu) = self.calendar_menu_view(window, context) {
                root = root.child(menu);
            }
            if let Some(confirm) = self.delete_confirm_view(context) {
                root = root.child(confirm);
            }
            if self.shortcuts_open {
                root = root.child(self.shortcuts_view(context));
            }
            if let Some(command_bar) = self.command_bar_view(context) {
                root = root.child(command_bar);
            }
        }
        // Every dimmed layer leaves the header strip usable: drag and the window controls.
        if self.settings_open
            || self.dialog_open()
            || self.consent.is_some()
            || self.mail.composing()
        {
            root = root.child(self.modal_chrome());
        }

        root.into_any_element()
    }
}
