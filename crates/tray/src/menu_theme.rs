//! Makes the tray's right-click menu follow the app's theme choice (System, Light or Dark).
//!
//! Win32 popup menus are drawn by the system and take their look from the process-wide "preferred
//! app mode" of `uxtheme.dll`. Windows exports no documented call for it; the stable way, used by
//! Windows' own apps and by Explorer extensions since 1903, is two ordinals of `uxtheme.dll`:
//! 135 `SetPreferredAppMode` and 136 `FlushMenuThemes`. If the library or an ordinal is missing
//! (a future Windows, a stripped image) the menu keeps the system look, which is safe.

use crate::preferences::ThemePreference;
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
    core::{PCSTR, w},
};

const ORDINAL_SET_PREFERRED_APP_MODE: usize = 135;
const ORDINAL_FLUSH_MENU_THEMES: usize = 136;

/// `PreferredAppMode`: follow the system app theme, or always dark, or always light.
const ALLOW_DARK: i32 = 1;
const FORCE_DARK: i32 = 2;
const FORCE_LIGHT: i32 = 3;

/// The preferred app mode for a theme choice.
pub fn app_mode(theme: ThemePreference) -> i32 {
    match theme {
        ThemePreference::System => ALLOW_DARK,
        ThemePreference::Dark => FORCE_DARK,
        ThemePreference::Light => FORCE_LIGHT,
    }
}

/// Applies `theme` to the menus this process opens next. Call it before every `TrackPopupMenu`,
/// so a change of the choice shows at once.
pub fn apply(theme: ThemePreference) {
    // SAFETY: loads a system library by name and calls two exports whose signatures are
    // `i32 SetPreferredAppMode(i32)` and `void FlushMenuThemes()`; both are looked up by ordinal
    // and skipped when missing.
    unsafe {
        let Ok(library) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        let export =
            |library: HMODULE, ordinal: usize| GetProcAddress(library, PCSTR(ordinal as *const u8));
        let (Some(set_mode), Some(flush)) = (
            export(library, ORDINAL_SET_PREFERRED_APP_MODE),
            export(library, ORDINAL_FLUSH_MENU_THEMES),
        ) else {
            tracing::warn!(action = "menu_theme_unavailable");
            return;
        };
        let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
        let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
        set_mode(app_mode(theme));
        flush();
    }
}

#[cfg(test)]
mod tests {
    use super::{ALLOW_DARK, FORCE_DARK, FORCE_LIGHT, app_mode};
    use crate::preferences::ThemePreference;
    use core::prelude::v1::test;

    #[test]
    fn each_theme_choice_maps_to_its_own_app_mode() {
        assert_eq!(app_mode(ThemePreference::System), ALLOW_DARK);
        assert_eq!(app_mode(ThemePreference::Dark), FORCE_DARK);
        assert_eq!(app_mode(ThemePreference::Light), FORCE_LIGHT);
    }
}
