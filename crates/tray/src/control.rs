//! A hidden message-only window that lets another process end the tray: the UI starts
//! `brief.exe --quit` when the user closes the window with "Keep running in the tray" off. The
//! window has a class of its own, so no other program's window can be mistaken for it.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, FindWindowExW, HWND_MESSAGE, PostMessageW,
            PostQuitMessage, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WNDCLASSW,
        },
    },
    core::{PCWSTR, w},
};

const CLASS_NAME: PCWSTR = w!("app.brief.TrayControl");
const QUIT_REQUEST: u32 = WM_APP + 1;

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == QUIT_REQUEST {
        // SAFETY: ends the message loop of the thread that owns this window.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }

    // SAFETY: forwards the message this procedure received, unchanged.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Creates the window on the calling thread, which must run the message loop.
pub fn create() -> windows::core::Result<()> {
    // SAFETY: plain Win32 calls; the class name is a constant wide string and the procedure matches
    // the required signature.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_win32());
        }
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            w!("Brief tray"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )?;
    }

    Ok(())
}

/// Asks the running tray to exit. Returns false when no tray window exists.
pub fn request_quit() -> bool {
    // SAFETY: plain Win32 calls with constant arguments.
    unsafe {
        match FindWindowExW(Some(HWND_MESSAGE), None, CLASS_NAME, None) {
            Ok(window) => PostMessageW(Some(window), QUIT_REQUEST, WPARAM(0), LPARAM(0)).is_ok(),
            Err(_) => false,
        }
    }
}
