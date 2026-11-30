//! Start with Windows: one `HKCU\...\Run` value that starts `brief.exe` (the tray) at sign-in. The
//! window stays closed until the user opens it. The UI asks for a change with `brief.exe
//! --autostart=on|off`; the tray also reconciles the value with the preference when it starts, so
//! a moved install or a hand-edited preference converges.

use std::path::Path;
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
    },
    core::HSTRING,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Brief";

/// The command Windows runs: the executable path, quoted so a path with spaces works.
pub fn run_command(executable: &Path) -> String {
    format!("\"{}\"", executable.display())
}

/// Whether `executable` is the installed copy (`%ProgramFiles%\Brief`). Only that copy owns the
/// Run entry on its own; a build run from another folder changes it only when asked to.
pub fn is_installed(executable: &Path, program_files: Option<&str>) -> bool {
    let (Some(program_files), Some(folder)) = (program_files, executable.parent()) else {
        return false;
    };

    folder
        .to_string_lossy()
        .eq_ignore_ascii_case(&format!(r"{}\Brief", program_files.trim_end_matches('\\')))
}

/// Writes or removes the Run value. Removing a value that is not there is a success.
pub fn apply(enabled: bool, executable: &Path) -> Result<(), String> {
    let key = HSTRING::from(RUN_KEY);
    let name = HSTRING::from(VALUE_NAME);
    let status = if enabled {
        let command: Vec<u8> = run_command(executable)
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: the strings and the buffer outlive the call; the byte length matches the buffer.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                command.len() as u32,
            )
        }
    } else {
        // SAFETY: the strings outlive the call.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) }
    };

    if status == ERROR_SUCCESS || (!enabled && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(format!("registry error {}", status.0))
    }
}

#[cfg(test)]
mod tests {
    use super::{is_installed, run_command};
    use std::path::Path;

    #[test]
    fn only_the_installed_copy_reconciles_the_run_entry() {
        let installed = Path::new(r"C:\Program Files\Brief\brief.exe");
        assert!(is_installed(installed, Some(r"C:\Program Files")));
        assert!(is_installed(installed, Some(r"c:\program files\")));
        assert!(!is_installed(installed, None));
        assert!(!is_installed(
            Path::new(r"C:\code\target\debug\brief.exe"),
            Some(r"C:\Program Files")
        ));
    }

    #[test]
    fn the_run_value_quotes_the_path_so_spaces_survive() {
        assert_eq!(
            run_command(Path::new(r"C:\Program Files\Brief\brief.exe")),
            r#""C:\Program Files\Brief\brief.exe""#
        );
    }
}
