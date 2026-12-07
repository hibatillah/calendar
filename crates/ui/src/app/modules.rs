//! The app registry. Only Calendar is reachable from the window; Mail stays registered but frozen.
//!
//! Each app (Calendar, Mail) is one [`AppModule`] entry in [`MODULES`]: its identity, an optional
//! unread dot, and the view functions the shell calls (sidebar, header,
//! content). The shell draws the sidebar frame, the 50 px header with the window
//! controls and the content column; an app draws only what is inside. State of an app lives in
//! its own fields of `Shell` (or its own state struct), so adding an app means a new module file,
//! one entry below and one `brief_model::Module` variant, without touching the other apps.

use super::*;

/// What an app's header shows: the shell lays it out and adds the window controls.
pub(super) struct AppHeader {
    /// A control before the title, such as the reader's back button.
    pub leading: Option<AnyElement>,
    pub title: String,
    /// Small text on the title's baseline: "Week 50", "2 of 13".
    pub meta: Option<String>,
    /// View controls, left to right, before the primary action.
    pub controls: Vec<AnyElement>,
    pub primary: Option<PrimaryAction>,
}

/// The app's primary action (New event, New message, Reply). The shell draws it as a primary
/// button with its shortcut, or as an icon-only button in a narrow window.
pub(super) struct PrimaryAction {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub key: &'static str,
    pub run: fn(&mut Shell, &mut Window, &mut Context<Shell>),
}

pub(super) struct AppModule {
    pub module: Module,
    pub sidebar_width: f32,
    pub sidebar: fn(&Shell, &mut Context<Shell>) -> AnyElement,
    /// The `bool` is true in a narrow window: fold secondary controls.
    pub header: fn(&Shell, bool, &mut Context<Shell>) -> AppHeader,
    pub content: fn(&Shell, &mut Window, &mut Context<Shell>) -> AnyElement,
    /// A floating layer over the content column, such as a header menu.
    pub overlay: fn(&Shell, &mut Context<Shell>) -> Option<AnyElement>,
}

/// Registered apps. No UI entry point opens Mail while it is frozen.
pub(super) static MODULES: [AppModule; 2] = [
    AppModule {
        module: Module::Calendar,
        sidebar_width: crate::theme::SIDEBAR_CALENDAR_WIDTH,
        sidebar: |shell, context| shell.calendar_sidebar(context).into_any_element(),
        header: |shell, _, context| shell.calendar_header(context),
        content: |shell, window, context| {
            shell.calendar_content(window, context).into_any_element()
        },
        overlay: |_, _| None,
    },
    AppModule {
        module: Module::Mail,
        sidebar_width: crate::theme::SIDEBAR_MAIL_WIDTH,
        sidebar: |shell, context| shell.mail_sidebar(context).into_any_element(),
        header: |shell, compact, context| shell.mail_header(compact, context),
        content: |shell, window, context| shell.mail_content(window, context).into_any_element(),
        overlay: |shell, context| {
            (shell.mail.more_open && shell.mail.selected.is_some())
                .then(|| shell.more_menu(context).into_any_element())
        },
    },
];

/// The registry entry of `module`.
pub(super) fn entry(module: Module) -> &'static AppModule {
    MODULES
        .iter()
        .find(|entry| entry.module == module)
        .unwrap_or(&MODULES[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_module_has_one_entry_and_the_lookup_never_misses() {
        for module in [Module::Calendar, Module::Mail] {
            assert_eq!(MODULES.iter().filter(|e| e.module == module).count(), 1);
            assert_eq!(entry(module).module, module);
        }
    }
}
