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
        "--mail" | "--settings" => true,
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

pub fn agenda_bounds(context: &App) -> Bounds<Pixels> {
    #[cfg(target_os = "windows")]
    if let Some(bounds) = windows_agenda_bounds() {
        return bounds;
    }
    let display = context.primary_display().expect("Desktop display");
    let bounds = display.visible_bounds();
    let vertical = bounds.origin.y + bounds.size.height - px(540.0);
    Bounds {
        origin: point(bounds.origin.x + bounds.size.width - px(400.0), vertical),
        size: size(px(380.0), px(470.0)),
    }
}

#[cfg(target_os = "windows")]
fn windows_agenda_bounds() -> Option<Bounds<Pixels>> {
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
        let work = information.rcWork;
        let width = 380.0_f32.min((work.right - work.left) as f32 / scale);
        let height = 470.0_f32.min((work.bottom - work.top) as f32 / scale);
        let horizontal = (cursor.x as f32 / scale - width / 2.0)
            .clamp(work.left as f32 / scale, work.right as f32 / scale - width);
        let vertical = (cursor.y as f32 / scale - height - 8.0)
            .clamp(work.top as f32 / scale, work.bottom as f32 / scale - height);
        Some(Bounds::new(
            point(px(horizontal), px(vertical)),
            size(px(width), px(height)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::forwardable;

    #[test]
    fn only_requests_the_tray_itself_sends_are_forwarded() {
        for accepted in [
            "--mail",
            "--settings",
            "--settings=google",
            "--settings=account:abc-1",
            "--mail-message=gmail:account:abc",
        ] {
            assert!(forwardable(accepted), "{accepted}");
        }
        for rejected in [
            "",
            "--demo",
            "--agenda",
            "--first-run",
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
