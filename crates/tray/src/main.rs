//! The always-running tray process: tray icon, menu and the idle sync poll. No window toolkit and
//! no async runtime, so its idle memory stays small. The UI is a separate process that this one
//! starts on demand; while it runs it owns syncing and this process only re-reads the cache.
//!
//! It also shows Windows toasts (event reminders, new Inbox mail), keeps the "Start with Windows"
//! entry in step with the preference and, for the UI process, ends itself on request.
//!
//! Threads: the main thread (Win32 message loop, tray icon) and one worker thread that blocks until
//! the next poll (every five minutes, or "Sync now") or the next reminder. No timers.
//!
//! Command line (handled before the single-instance check, then the process exits):
//! `--quit` ends the running tray; `--autostart=on|off` writes or removes the Run entry.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod control;
mod menu_theme;
mod preferences;
mod reminders;
mod summary;
mod toast;
mod worker;

use brief_platform::{
    instance::{self, TRAY_INSTANCE, UI_INSTANCE},
    logging,
};
use brief_sync::{migrate_legacy_data, scheduler::Message};
use preferences::TrayPreferences;
use std::sync::{Arc, Mutex, mpsc};
use summary::Summary;
use tray_icon::{
    Icon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::{
                AllowSetForegroundWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, MSG,
                PM_NOREMOVE, PeekMessageW, SM_CXSMICON, TranslateMessage, WM_APP, WM_LBUTTONUP,
                WM_RBUTTONUP,
            },
        },
    },
    core::w,
};

const UI_EXECUTABLE: &str = "brief-ui.exe";
const QUIT_LABEL: &str = "Quit Brief";
const QUIT_LABEL_WINDOW_OPEN: &str = "Quit tray (window stays open)";
/// Icon resource ids embedded by `build.rs`: the glyph for a dark and for a light taskbar.
const TRAY_ICON_DARK_TASKBAR: u16 = 2;
const TRAY_ICON_LIGHT_TASKBAR: u16 = 3;

type SharedSummary = Arc<Mutex<Summary>>;

/// The commands another process can give `brief.exe`; `true` when one was handled.
fn run_command(argument: Option<&str>) -> bool {
    match argument {
        Some("--quit") => {
            // A tray that has just started may not have its control window yet; wait for it briefly.
            for _ in 0..10 {
                if control::request_quit() || !instance::is_running(TRAY_INSTANCE) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        Some(flag @ ("--autostart=on" | "--autostart=off")) => {
            if let Ok(executable) = std::env::current_exe() {
                let _ = autostart::apply(flag.ends_with("on"), &executable);
            }
        }
        _ => return false,
    }

    true
}

fn main() {
    // Per-monitor awareness lets the tray icon load the 20, 24 or 32 px frame at 125, 150, 200 %.
    // It has to come before any window or icon exists, so it is the first statement.
    // SAFETY: called once at start-up before any window exists.
    let dpi = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if run_command(std::env::args().nth(1).as_deref()) {
        return;
    }
    let Ok(_instance) = instance::acquire(TRAY_INSTANCE) else {
        return;
    };
    // Right after the instance check, so `brief.exe --quit` finds a tray that is still starting.
    let control = control::create();
    logging::init("tray");
    if let Err(error) = dpi {
        tracing::warn!(action = "dpi_awareness_failed", %error);
    }
    if let Err(error) = control {
        tracing::warn!(action = "tray_control_window_failed", %error);
    }
    if let Err(error) = migrate_legacy_data() {
        tracing::warn!(action = "legacy_migration_failed", ?error);
    }
    toast::init_identity();
    menu_theme::apply(TrayPreferences::load().unwrap_or_default().theme);
    // Reconcile the Run entry with the preference, so an edited file converges. Only the installed
    // copy does it: a build run from a folder must not take over the entry of the installed one.
    if let Ok(executable) = std::env::current_exe()
        && autostart::is_installed(&executable, std::env::var("ProgramFiles").ok().as_deref())
        && let Some(preferences) = TrayPreferences::load()
        && let Err(error) = autostart::apply(preferences.start_with_windows, &executable)
    {
        tracing::warn!(action = "autostart_reconcile_failed", %error);
    }

    // Posting a thread message needs the queue to exist; creating it first avoids a lost first update.
    let mut message = MSG::default();
    // SAFETY: plain Win32 calls on this thread.
    let main_thread = unsafe {
        let _ = PeekMessageW(&mut message, None, WM_APP, WM_APP, PM_NOREMOVE);
        GetCurrentThreadId()
    };

    let summary = SharedSummary::default();
    let (sender, messages) = mpsc::channel();
    let worker_summary = summary.clone();
    std::thread::Builder::new()
        .name("brief-tray-sync".into())
        .spawn(move || worker::run(&messages, &worker_summary, main_thread))
        .expect("spawn tray sync thread");

    let mut light_taskbar = taskbar_is_light();
    let open = MenuItem::with_id("open", "Open Brief", true, None);
    let next = MenuItem::with_id("next", "No more events today", false, None);
    let new_event = MenuItem::with_id("new_event", "New event", true, None);
    let sync = MenuItem::with_id("sync", "Sync now", true, None);
    let last_synced = MenuItem::with_id("last_synced", "Not synced yet", false, None);
    let settings = MenuItem::with_id("settings", "Settings", true, None);
    let quit = MenuItem::with_id("quit", QUIT_LABEL, true, None);
    let menu = Menu::new();
    let built = menu.append_items(&[
        &open,
        &new_event,
        &PredefinedMenuItem::separator(),
        &next,
        &PredefinedMenuItem::separator(),
        &sync,
        &last_synced,
        &settings,
        &quit,
    ]);
    let tray = built.map_err(|error| error.to_string()).and_then(|()| {
        TrayIconBuilder::new()
            .with_tooltip("Brief")
            .with_icon(tray_icon(light_taskbar).map_err(|error| error.to_string())?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| error.to_string())
    });
    let tray = match tray {
        Ok(tray) => tray,
        Err(error) => {
            tracing::error!(action = "tray_unavailable", %error);
            return;
        }
    };

    let mut ui_open = false;
    // SAFETY: `tray_click` matches the subclass signature and the window belongs to this thread.
    let subclassed = unsafe {
        SetWindowSubclass(
            HWND(tray.window_handle() as _),
            Some(tray_click),
            TRAY_CLICK_SUBCLASS,
            0,
        )
    };
    if !subclassed.as_bool() {
        tracing::warn!(action = "tray_click_hook_failed");
    }

    let apply_summary = || {
        let summary = summary.lock().unwrap().clone();
        next.set_text(&summary.next_item);
        last_synced.set_text(&summary.last_synced_item);
        let _ = tray.set_tooltip(Some(&summary.tooltip));
    };

    // SAFETY: standard message loop; `message` is only read after `GetMessageW` filled it. A quit
    // request from the UI process ends it with `WM_QUIT`.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // The loop wakes on tray hover, clicks and sync summaries, so a theme change shows up there.
        let light = taskbar_is_light();
        if light != light_taskbar
            && let Ok(icon) = tray_icon(light)
        {
            let _ = tray.set_icon(Some(icon));
            light_taskbar = light;
        }
        // Quitting the tray does not close an open window; the menu says so.
        let ui_now = instance::is_running(UI_INSTANCE);
        if ui_now != ui_open {
            quit.set_text(if ui_now {
                QUIT_LABEL_WINDOW_OPEN
            } else {
                QUIT_LABEL
            });
            ui_open = ui_now;
        }
        if message.message == WM_APP {
            apply_summary();
        } else {
            // SAFETY: the message came from `GetMessageW`.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        // The left click is handled by `tray_click` below; the events only need draining.
        while TrayIconEvent::receiver().try_recv().is_ok() {}
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id.0.as_str() {
                "open" => launch_ui(None),
                "new_event" => launch_ui(Some("--new-event")),
                "settings" => launch_ui(Some("--settings")),
                "sync" => {
                    let _ = sender.send(Message::SyncNow);
                }
                "quit" => {
                    tracing::info!(action = "quit_requested");
                    let _ = sender.send(Message::Stop);
                    return;
                }
                _ => (),
            }
        }
    }
    tracing::info!(action = "quit_requested_by_ui");
    let _ = sender.send(Message::Stop);
}

/// `tray-icon`'s callback message for mouse events on the icon (its private `WM_USER_TRAYICON`;
/// the crate is pinned to the version this was checked against).
const WM_USER_TRAYICON: u32 = 6002;
const TRAY_CLICK_SUBCLASS: usize = 1;

/// Sees every message of the tray's hidden window before `tray-icon` does. `tray-icon` drops all
/// mouse events of an icon whose position Windows cannot report, which is the case while the icon
/// sits in the hidden overflow area, so a left click there did nothing. Handling the left button
/// here opens the flyout in every case; the right-click menu is still `tray-icon`'s.
unsafe extern "system" fn tray_click(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_USER_TRAYICON {
        match lparam.0 as u32 {
            WM_LBUTTONUP => launch_ui(Some("--agenda")),
            // The menu opens in `tray-icon`'s handler right after this one: set its theme first,
            // from the choice the UI saved, so a change of theme shows at the next right click.
            WM_RBUTTONUP => menu_theme::apply(TrayPreferences::load().unwrap_or_default().theme),
            _ => (),
        }
    }

    // SAFETY: passes the message on unchanged to the next handler of this window.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// Starts the UI process next to this executable. A UI that already runs focuses itself instead.
fn launch_ui(argument: Option<&str>) {
    let Ok(path) = std::env::current_exe() else {
        return;
    };
    // The user just clicked this process (icon, menu or toast), so the window it starts may take the
    // foreground; the flyout needs focus to close itself when the user clicks elsewhere.
    // SAFETY: plain Win32 call; ASFW_ANY is `u32::MAX`.
    let _ = unsafe { AllowSetForegroundWindow(u32::MAX) };
    let mut command = std::process::Command::new(path.with_file_name(UI_EXECUTABLE));
    command.args(argument);
    match command.spawn() {
        Ok(_) => tracing::info!(action = "ui_launch", argument = argument.unwrap_or("")),
        Err(error) => tracing::warn!(action = "ui_launch_failed", %error),
    }
}

/// The glyph that stays legible on the current taskbar, at the size the shell shows (Windows picks the nearest frame).
fn tray_icon(light_taskbar: bool) -> Result<Icon, tray_icon::BadIcon> {
    // SAFETY: plain Win32 metric query.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;

    Icon::from_resource(tray_icon_id(light_taskbar), Some((side, side)))
}

fn tray_icon_id(light_taskbar: bool) -> u16 {
    if light_taskbar {
        TRAY_ICON_LIGHT_TASKBAR
    } else {
        TRAY_ICON_DARK_TASKBAR
    }
}

/// The taskbar and tray follow the "system" light/dark setting, not the app setting.
fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` and `size` outlive the call and `size` is its byte length.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };

    status.is_ok() && value == 1
}

#[cfg(test)]
mod tests {
    use super::{TRAY_ICON_DARK_TASKBAR, TRAY_ICON_LIGHT_TASKBAR, run_command, tray_icon_id};

    #[test]
    fn only_the_known_commands_end_the_process_early() {
        assert!(!run_command(None));
        assert!(!run_command(Some("--agenda")));
        assert!(!run_command(Some("--autostart=maybe")));
    }

    #[test]
    fn each_taskbar_theme_gets_its_own_glyph() {
        assert_eq!(tray_icon_id(false), TRAY_ICON_DARK_TASKBAR);
        assert_eq!(tray_icon_id(true), TRAY_ICON_LIGHT_TASKBAR);
    }
}
