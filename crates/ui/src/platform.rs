use gpui_kit::*;

pub fn backdrop() -> WindowBackgroundAppearance {
    WindowBackgroundAppearance::Opaque
}

/// Whether a launch argument may be handed to a UI process that already runs. Only what the tray
/// and a toast click send: the window itself, Settings (a page name), Mail and one message.
pub fn forwardable(argument: &str) -> bool {
    let plain = |text: &str| {
        !text.is_empty()
            && !text
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
    };
    match argument {
        "--mail" | "--settings" | "--agenda" | "--new-event" | "--new-message" => true,
        other => {
            other.strip_prefix("--settings=").is_some_and(|page| {
                plain(page)
                    && page
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | ':' | '_'))
            }) || other.strip_prefix("--mail-message=").is_some_and(plain)
        }
    }
}

/// Hands this process's command line to the UI process that already runs, which acts on it (and
/// comes to the front). False when there is no such process or it does not listen, in which case
/// the caller only focuses its window.
#[cfg(not(target_os = "windows"))]
pub fn forward_arguments(_arguments: &[String]) -> bool {
    false
}

/// Listens for command lines of later UI processes. Does nothing off Windows.
#[cfg(not(target_os = "windows"))]
pub fn listen(_sender: async_channel::Sender<Vec<String>>) {}

#[cfg(target_os = "windows")]
mod control {
    use std::sync::OnceLock;
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
            UI::WindowsAndMessaging::{
                AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, FindWindowExW,
                GetWindowThreadProcessId, HWND_MESSAGE, RegisterClassW, SendMessageW,
                WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WNDCLASSW,
            },
        },
        core::{PCWSTR, w},
    };

    const CLASS_NAME: PCWSTR = w!("app.brief.UiControl");
    /// Tags a `WM_COPYDATA` message as ours.
    const MAGIC: usize = 0x4252_4946;
    static SENDER: OnceLock<async_channel::Sender<Vec<String>>> = OnceLock::new();

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_COPYDATA && lparam.0 != 0 {
            // SAFETY: for WM_COPYDATA, lparam points to a COPYDATASTRUCT that lives during the call.
            let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if data.dwData == MAGIC && !data.lpData.is_null() && data.cbData < 4096 {
                // SAFETY: the sender guarantees `cbData` readable bytes at `lpData`.
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                let arguments: Vec<String> = String::from_utf8_lossy(bytes)
                    .split('\n')
                    .filter(|argument| super::forwardable(argument))
                    .map(str::to_owned)
                    .collect();
                if let Some(sender) = SENDER.get() {
                    let _ = sender.try_send(arguments);
                }
                return LRESULT(1);
            }
        }

        // SAFETY: forwards the message this procedure received, unchanged.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// Creates the hidden window on the calling thread, whose message loop (GPUI's) dispatches to it.
    pub fn listen(sender: async_channel::Sender<Vec<String>>) {
        let _ = SENDER.set(sender);
        // SAFETY: plain Win32 calls; the class name is constant and the procedure has the
        // required signature.
        let created = unsafe {
            let Ok(instance) = GetModuleHandleW(None) else {
                return;
            };
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance.into(),
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            RegisterClassW(&class) != 0
                && CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    CLASS_NAME,
                    w!("Brief UI control"),
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    Some(instance.into()),
                    None,
                )
                .is_ok()
        };
        if !created {
            tracing::warn!(action = "ui_control_window_failed");
        }
    }

    pub fn forward_arguments(arguments: &[String]) -> bool {
        let text = arguments
            .iter()
            .filter(|argument| super::forwardable(argument))
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        // SAFETY: plain Win32 calls; `data` and `text` outlive the synchronous SendMessageW.
        unsafe {
            let Ok(window) = FindWindowExW(Some(HWND_MESSAGE), None, CLASS_NAME, None) else {
                return false;
            };
            let mut process = 0u32;
            GetWindowThreadProcessId(window, Some(&mut process));
            // This process was just started by a click, so it may give the foreground to the target.
            let _ = AllowSetForegroundWindow(process);
            let data = COPYDATASTRUCT {
                dwData: MAGIC,
                cbData: text.len() as u32,
                lpData: text.as_ptr() as *mut _,
            };
            SendMessageW(
                window,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(&data as *const COPYDATASTRUCT as isize)),
            )
            .0 != 0
        }
    }
}

#[cfg(target_os = "windows")]
pub use control::{forward_arguments, listen};

/// Brings the main window of the UI process that already runs to the front. Does nothing when
/// that process only shows the tray agenda popup, which has no title.
#[cfg(not(target_os = "windows"))]
pub fn focus_existing_window() {}

#[cfg(target_os = "windows")]
pub fn focus_existing_window() {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
        },
        core::HSTRING,
    };
    // SAFETY: plain Win32 calls with a valid wide string; a missing window yields an error.
    unsafe {
        if let Ok(window) = FindWindowW(None, &HSTRING::from(crate::WINDOW_TITLE)) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

/// Runs one command of the tray executable (`brief.exe`, next to this one): `--quit` ends the
/// tray, `--autostart=on|off` writes or removes the Start with Windows entry. Fire and forget; a
/// missing tray executable is only logged. Tests and non-Windows builds do nothing.
pub fn tray_command(argument: &str) {
    #[cfg(all(target_os = "windows", not(test)))]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: the debug build of the tray is a console program.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let Ok(path) = std::env::current_exe() else {
            return;
        };
        let mut command = std::process::Command::new(path.with_file_name("brief.exe"));
        command.arg(argument).creation_flags(CREATE_NO_WINDOW);
        match command.spawn() {
            Ok(_) => tracing::info!(action = "tray_command", argument),
            Err(error) => tracing::warn!(action = "tray_command_failed", argument, %error),
        }
    }
    #[cfg(not(all(target_os = "windows", not(test))))]
    let _ = argument;
}

/// A rectangle in one coordinate space (physical pixels on Windows): the monitor, its work area or
/// the flyout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn width(self) -> f32 {
        self.right - self.left
    }

    fn height(self) -> f32 {
        self.bottom - self.top
    }
}

/// The screen edge the taskbar sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// The edge the work area leaves to the taskbar: the side where the monitor extends furthest past
/// the work area. A hidden taskbar (no difference anywhere) counts as the bottom.
pub(crate) fn taskbar_edge(monitor: Area, work: Area) -> Edge {
    [
        (Edge::Bottom, monitor.bottom - work.bottom),
        (Edge::Top, work.top - monitor.top),
        (Edge::Left, work.left - monitor.left),
        (Edge::Right, monitor.right - work.right),
    ]
    .into_iter()
    .filter(|(_, inset)| *inset > 0.0)
    .max_by(|first, second| first.1.total_cmp(&second.1))
    .map_or(Edge::Bottom, |(edge, _)| edge)
}

/// Where the flyout goes: against the work-area edge next to the taskbar, `gap` away from it, and
/// level with the tray icon `anchor` along that edge, kept inside the work area.
pub(crate) fn flyout_area(
    work: Area,
    edge: Edge,
    anchor: (f32, f32),
    width: f32,
    height: f32,
    gap: f32,
) -> Area {
    let width = width.min(work.width());
    let height = height.min(work.height());
    let across = |anchor: f32, start: f32, end: f32, length: f32| {
        (anchor - length / 2.0).clamp(start, (end - length).max(start))
    };
    let (left, top) = match edge {
        Edge::Bottom => (
            across(anchor.0, work.left, work.right, width),
            work.bottom - gap - height,
        ),
        Edge::Top => (
            across(anchor.0, work.left, work.right, width),
            work.top + gap,
        ),
        Edge::Left => (
            work.left + gap,
            across(anchor.1, work.top, work.bottom, height),
        ),
        Edge::Right => (
            work.right - gap - width,
            across(anchor.1, work.top, work.bottom, height),
        ),
    };

    let left = left.clamp(work.left, (work.right - width).max(work.left));
    let top = top.clamp(work.top, (work.bottom - height).max(work.top));

    Area {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// The flyout `current` resized to `height`, shrinking toward the taskbar: the edge next to it
/// stays. With the taskbar on a side, the edge nearer to the work area's end stays, since tray
/// icons sit at the bottom of a vertical taskbar. The result stays inside `work`.
pub(crate) fn fit_height(current: Area, work: Area, edge: Edge, height: f32) -> Area {
    let height = height.min(work.height());
    let keep_top = match edge {
        Edge::Top => true,
        Edge::Bottom => false,
        Edge::Left | Edge::Right => {
            (current.top + current.bottom) / 2.0 < (work.top + work.bottom) / 2.0
        }
    };
    let top = if keep_top {
        current.top
    } else {
        current.bottom - height
    }
    .clamp(work.top, (work.bottom - height).max(work.top));

    Area {
        top,
        bottom: top + height,
        ..current
    }
}

/// Width of the tray flyout (a compact card).
const FLYOUT_WIDTH: f32 = 300.0;
/// The flyout is this tall at most (it scrolls inside beyond that). It opens at the height of its
/// content (`app::flyout_height_for`); `fit_flyout` only corrects a later change of the data.
pub const FLYOUT_HEIGHT: f32 = 620.0;
/// Space between the flyout and the taskbar edge, in logical pixels.
#[cfg(target_os = "windows")]
const FLYOUT_GAP: f32 = 8.0;

/// Gives the flyout window `height` (its laid-out content), keeping its bottom edge where it is so
/// it stays anchored above the tray. Does nothing when the height already matches.
pub fn fit_flyout(height: Pixels, window: &mut Window, context: &mut App) {
    if (window.bounds().size.height - height).abs() < px(1.0) {
        return;
    }
    #[cfg(all(target_os = "windows", not(test)))]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let window_id = handle.hwnd.get();
        let client_height = (f32::from(height) * window.scale_factor()).round() as i32;
        let window_handle = Window::window_handle(window);
        // Deferred: moving the window inside a frame would re-enter GPUI's resize handling.
        context.defer(move |context| {
            fit_window_height(window_id, client_height);
            // The swap chain is resized by WM_SIZE, but the new area holds nothing until a frame
            // is drawn into it (it shows as a white block): ask for a full redraw at the new size.
            let _ = window_handle.update(context, |_, window, _| window.refresh());
            redraw_now(window_id);
        });
    }
    #[cfg(not(all(target_os = "windows", not(test))))]
    let _ = context;
}

/// Invalidates the whole client area and sends the paint right away.
#[cfg(all(target_os = "windows", not(test)))]
fn redraw_now(window_id: isize) {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow},
    };
    unsafe {
        let _ = RedrawWindow(
            Some(HWND(window_id as *mut _)),
            None,
            None,
            RDW_INVALIDATE | RDW_UPDATENOW,
        );
    }
}

/// Rounded corners for the flyout (Windows 11; older versions ignore the preference).
pub fn round_flyout_corners(window: &Window) {
    #[cfg(all(target_os = "windows", not(test)))]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::HWND,
            Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        };
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let preference = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(handle.hwnd.get() as *mut _),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &preference as *const _ as *const _,
                std::mem::size_of_val(&preference) as u32,
            );
        }
    }
    #[cfg(not(all(target_os = "windows", not(test))))]
    let _ = window;
}

#[cfg(all(target_os = "windows", not(test)))]
fn fit_window_height(window_id: isize, client_height: i32) {
    use windows::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
        },
    };
    let area = |rect: RECT| Area {
        left: rect.left as f32,
        top: rect.top as f32,
        right: rect.right as f32,
        bottom: rect.bottom as f32,
    };
    let window = HWND(window_id as *mut _);
    let mut outer = RECT::default();
    let mut client = RECT::default();
    unsafe {
        if GetWindowRect(window, &mut outer).is_err() || GetClientRect(window, &mut client).is_err()
        {
            return;
        }
        let mut information = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut information).as_bool() {
            return;
        }
        let frame = (outer.bottom - outer.top) - (client.bottom - client.top);
        let outer_height = client_height + frame;
        let work = area(information.rcWork);
        let edge = taskbar_edge(area(information.rcMonitor), work);
        let fitted = fit_height(area(outer), work, edge, outer_height as f32);
        if let Err(error) = SetWindowPos(
            window,
            None,
            outer.left,
            fitted.top.round() as i32,
            outer.right - outer.left,
            fitted.height().round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) {
            tracing::warn!(%error, "Could not fit the tray flyout to its content");
        }
    }
}

/// Where the tray flyout goes. `near_cursor` puts it above the mouse, which is on the tray icon
/// after a click; without it (the demo) it sits in the bottom-right corner of the work area. The
/// window is `height` tall (logical pixels), the height of the flyout's content.
pub fn agenda_bounds(context: &App, near_cursor: bool, height: f32) -> Bounds<Pixels> {
    #[cfg(target_os = "windows")]
    if near_cursor && let Some(bounds) = windows_agenda_bounds(height) {
        return bounds;
    }
    let _ = near_cursor;
    let display = context.primary_display().expect("Desktop display");
    let bounds = display.visible_bounds();
    let width = px(FLYOUT_WIDTH).min(bounds.size.width);
    let height = px(height).min(bounds.size.height);
    Bounds {
        origin: point(
            bounds.origin.x + bounds.size.width - width - px(12.0),
            bounds.origin.y + bounds.size.height - height - px(12.0),
        ),
        size: size(width, height),
    }
}

#[cfg(target_os = "windows")]
fn windows_agenda_bounds(height: f32) -> Option<Bounds<Pixels>> {
    use windows::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::GetCursorPos,
        },
    };
    // The tray API reports physical coordinates; GPUI window bounds use logical pixels.
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut information = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut information).as_bool() {
            return None;
        }
        let mut horizontal_dpi = 96;
        let mut vertical_dpi = 96;
        GetDpiForMonitor(
            monitor,
            MDT_EFFECTIVE_DPI,
            &mut horizontal_dpi,
            &mut vertical_dpi,
        )
        .ok()?;
        let scale = horizontal_dpi as f32 / 96.0;
        let area = |rect: windows::Win32::Foundation::RECT| Area {
            left: rect.left as f32,
            top: rect.top as f32,
            right: rect.right as f32,
            bottom: rect.bottom as f32,
        };
        let work = area(information.rcWork);
        let edge = taskbar_edge(area(information.rcMonitor), work);
        let placed = flyout_area(
            work,
            edge,
            (cursor.x as f32, cursor.y as f32),
            FLYOUT_WIDTH * scale,
            height * scale,
            FLYOUT_GAP * scale,
        );
        Some(Bounds::new(
            point(px(placed.left / scale), px(placed.top / scale)),
            size(px(placed.width() / scale), px(placed.height() / scale)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, Edge, fit_height, flyout_area, forwardable, taskbar_edge};

    const MONITOR: Area = Area {
        left: 0.0,
        top: 0.0,
        right: 1920.0,
        bottom: 1080.0,
    };

    fn work_for(edge: Edge) -> Area {
        // A 48 px taskbar on the given edge.
        match edge {
            Edge::Bottom => Area {
                bottom: 1032.0,
                ..MONITOR
            },
            Edge::Top => Area {
                top: 48.0,
                ..MONITOR
            },
            Edge::Left => Area {
                left: 48.0,
                ..MONITOR
            },
            Edge::Right => Area {
                right: 1872.0,
                ..MONITOR
            },
        }
    }

    #[test]
    fn the_taskbar_edge_is_where_the_work_area_gives_way() {
        for edge in [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right] {
            assert_eq!(taskbar_edge(MONITOR, work_for(edge)), edge);
        }
        assert_eq!(taskbar_edge(MONITOR, MONITOR), Edge::Bottom, "auto-hidden");
    }

    #[test]
    fn the_flyout_sits_against_the_taskbar_edge_level_with_the_icon() {
        let (width, height, gap) = (340.0, 600.0, 8.0);
        let bottom = flyout_area(
            work_for(Edge::Bottom),
            Edge::Bottom,
            (1800.0, 1050.0),
            width,
            height,
            gap,
        );
        assert_eq!(
            (bottom.bottom, bottom.right),
            (1024.0, 1920.0),
            "kept inside on the right"
        );
        let top = flyout_area(
            work_for(Edge::Top),
            Edge::Top,
            (960.0, 20.0),
            width,
            height,
            gap,
        );
        assert_eq!((top.top, top.left), (56.0, 790.0));
        let left = flyout_area(
            work_for(Edge::Left),
            Edge::Left,
            (20.0, 1000.0),
            width,
            height,
            gap,
        );
        assert_eq!(
            (left.left, left.bottom),
            (56.0, 1080.0),
            "kept inside at the bottom"
        );
        let right = flyout_area(
            work_for(Edge::Right),
            Edge::Right,
            (1900.0, 540.0),
            width,
            height,
            gap,
        );
        assert_eq!((right.right, right.top), (1864.0, 240.0));
    }

    #[test]
    fn a_small_screen_shrinks_the_flyout_to_the_work_area() {
        let work = Area {
            left: 0.0,
            top: 0.0,
            right: 300.0,
            bottom: 400.0,
        };
        let placed = flyout_area(work, Edge::Bottom, (150.0, 390.0), 340.0, 620.0, 8.0);
        assert_eq!(
            (placed.width(), placed.height(), placed.top),
            (300.0, 400.0, 0.0)
        );
    }

    #[test]
    fn fitting_the_height_keeps_the_edge_next_to_the_taskbar() {
        let current = |top: f32, bottom: f32| Area {
            left: 100.0,
            top,
            right: 440.0,
            bottom,
        };
        let bottom = fit_height(
            current(400.0, 1024.0),
            work_for(Edge::Bottom),
            Edge::Bottom,
            300.0,
        );
        assert_eq!((bottom.top, bottom.bottom), (724.0, 1024.0));
        let top = fit_height(current(56.0, 680.0), work_for(Edge::Top), Edge::Top, 300.0);
        assert_eq!((top.top, top.bottom), (56.0, 356.0));
        let left_low = fit_height(
            current(400.0, 1000.0),
            work_for(Edge::Left),
            Edge::Left,
            300.0,
        );
        assert_eq!((left_low.top, left_low.bottom), (700.0, 1000.0));
        let right_high = fit_height(
            current(60.0, 400.0),
            work_for(Edge::Right),
            Edge::Right,
            200.0,
        );
        assert_eq!((right_high.top, right_high.bottom), (60.0, 260.0));
        assert_eq!(bottom.left, 100.0, "the width and left edge do not move");
    }

    #[test]
    fn only_requests_the_tray_itself_sends_are_forwarded() {
        for accepted in [
            "--mail",
            "--settings",
            "--agenda",
            "--new-event",
            "--new-message",
            "--settings=google",
            "--settings=account:abc-1",
            "--mail-message=gmail:account:abc",
        ] {
            assert!(forwardable(accepted), "{accepted}");
        }
        for rejected in [
            "",
            "--demo",
            "--first-run",
            "--new-event=x",
            "--mail-message=",
            "--mail-message=a b",
            "--settings=../x",
            "--settings=a\nb",
            r"C:\evil.exe",
        ] {
            assert!(!forwardable(rejected), "{rejected:?}");
        }
    }
}
