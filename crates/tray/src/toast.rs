//! Windows toasts: what they say (pure, tested) and how they are shown. An unpackaged app can only
//! toast under an AppUserModelID that Windows knows. This process sets that id on itself, writes
//! the id's display name under `HKCU\Software\Classes\AppUserModelId`, and the installer's Start
//! menu shortcut carries the same id and the icon. Clicks arrive in this process, so the tray
//! must be running to react to a toast.

use crate::reminders::DueReminder;

/// The id the shortcut, the process and the toasts share.
pub const APP_USER_MODEL_ID: &str = "app.brief.Brief";
/// At most this many new messages get a toast of their own; more are summarised in one.
const INDIVIDUAL_MAIL_TOASTS: usize = 3;
/// Launch argument of a toast that opens a message in the UI process.
pub const OPEN_MESSAGE_ARGUMENT: &str = "--mail-message=";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastContent {
    pub title: String,
    pub body: String,
    /// Passed to the UI process when the toast is clicked; empty opens the window.
    pub launch: String,
}

/// One new Inbox message as the toast needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMessage {
    pub message_key: String,
    pub from: String,
    pub subject: String,
}

/// The toast for one event reminder: the title, then the start time and place.
pub fn reminder_toast<Zone: chrono::TimeZone>(reminder: &DueReminder, zone: &Zone) -> ToastContent
where
    Zone::Offset: std::fmt::Display,
{
    let time = reminder.start.with_timezone(zone).format("%H:%M");
    let body = if reminder.location.trim().is_empty() {
        format!("Starts at {time}")
    } else {
        format!("Starts at {time} · {}", reminder.location.trim())
    };

    ToastContent {
        title: if reminder.title.trim().is_empty() {
            "(No title)".into()
        } else {
            reminder.title.clone()
        },
        body,
        launch: String::new(),
    }
}

/// One toast per message up to three; beyond that a single summary, so a burst of mail is not a
/// wall of notifications. Sender and subject only, never the text of the message.
pub fn mail_toasts(messages: &[NewMessage]) -> Vec<ToastContent> {
    if messages.len() <= INDIVIDUAL_MAIL_TOASTS {
        return messages
            .iter()
            .map(|message| ToastContent {
                title: message.from.clone(),
                body: message.subject.clone(),
                launch: format!("{OPEN_MESSAGE_ARGUMENT}{}", message.message_key),
            })
            .collect();
    }
    let latest = &messages[0];

    vec![ToastContent {
        title: format!("{} new messages", messages.len()),
        body: format!("Latest: {} · {}", latest.from, latest.subject),
        launch: "--mail".into(),
    }]
}

/// Whether `argument` is one of the launch arguments this tray hands to the UI process.
pub fn is_launch_argument(argument: &str) -> bool {
    argument == "--mail"
        || argument
            .strip_prefix(OPEN_MESSAGE_ARGUMENT)
            .is_some_and(|key| !key.is_empty() && !key.contains(char::is_whitespace))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // Control characters other than tab and newline are not valid XML.
            control if control.is_control() && !matches!(control, '\t' | '\n') => (),
            other => escaped.push(other),
        }
    }

    escaped
}

/// The toast XML: a title and one body line. `launch` is delivered to the click handler.
pub fn toast_xml(content: &ToastContent) -> String {
    format!(
        r#"<toast launch="{}"><visual><binding template="ToastGeneric"><text hint-maxLines="1">{}</text><text hint-maxLines="2">{}</text></binding></visual></toast>"#,
        escape(&content.launch),
        escape(&content.title),
        escape(&content.body)
    )
}

#[cfg(windows)]
pub use windows_backend::{init_identity, show};

#[cfg(windows)]
mod windows_backend {
    use super::{APP_USER_MODEL_ID, ToastContent, is_launch_argument, toast_xml};
    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager},
        Win32::{
            Foundation::ERROR_SUCCESS,
            System::{
                Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
                WinRT::{RO_INIT_MULTITHREADED, RoInitialize},
            },
            UI::Shell::SetCurrentProcessExplicitAppUserModelID,
        },
        core::{HSTRING, IInspectable, Interface, PCWSTR, Result, w},
    };

    /// Names this process for the shell and registers the display name Windows shows on toasts.
    /// Safe to call on every start; the registry value is rewritten only when it changed.
    pub fn init_identity() {
        // SAFETY: a constant, valid wide string; called once on start-up.
        if let Err(error) =
            unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_USER_MODEL_ID)) }
        {
            tracing::warn!(action = "aumid_set_failed", %error);
        }
        let key = HSTRING::from(format!(
            r"Software\Classes\AppUserModelId\{APP_USER_MODEL_ID}"
        ));
        set_text_value(&key, w!("DisplayName"), "Brief");
        // The icon file ships next to the executable (installer and portable ZIP).
        if let Some(icon) = std::env::current_exe()
            .ok()
            .map(|executable| executable.with_file_name("brief.ico"))
            .filter(|icon| icon.exists())
        {
            set_text_value(&key, w!("IconUri"), &icon.to_string_lossy());
        }
    }

    fn set_text_value(key: &HSTRING, name: PCWSTR, text: &str) {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: `key`, `name` and `bytes` outlive the call; the byte length matches the buffer.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ.0,
                Some(bytes.as_ptr().cast()),
                bytes.len() as u32,
            )
        };
        if status != ERROR_SUCCESS {
            tracing::warn!(action = "aumid_register_failed", status = status.0);
        }
    }

    /// Shows one toast; false when Windows refused it. `open_ui` runs on a Windows thread-pool
    /// thread when the user clicks it, with the toast's launch argument (none for the window).
    pub fn show(content: &ToastContent, open_ui: fn(Option<&str>)) -> bool {
        match try_show(content, open_ui) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(action = "toast_failed", %error);
                false
            }
        }
    }

    fn try_show(content: &ToastContent, open_ui: fn(Option<&str>)) -> Result<()> {
        // Multi-threaded apartment; already initialised on this thread is not an error here.
        // SAFETY: plain WinRT initialisation, no pointers.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(toast_xml(content)))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        toast.Activated(&TypedEventHandler::new(
            move |_: windows::core::Ref<'_, ToastNotification>,
                  arguments: windows::core::Ref<'_, IInspectable>| {
                let launch = arguments
                    .as_ref()
                    .and_then(|arguments| arguments.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|arguments| arguments.Arguments().ok())
                    .map(|launch| launch.to_string())
                    .unwrap_or_default();
                // Only the arguments this tray itself writes reach the UI process.
                open_ui(is_launch_argument(&launch).then_some(launch.as_str()));
                Ok(())
            },
        ))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_USER_MODEL_ID))?
            .Show(&toast)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};

    fn reminder(title: &str, location: &str) -> DueReminder {
        DueReminder {
            key: "key".into(),
            title: title.into(),
            location: location.into(),
            start: DateTime::parse_from_rfc3339("2026-12-01T10:30:00Z")
                .unwrap()
                .with_timezone(&Utc),
        }
    }

    fn message(index: usize) -> NewMessage {
        NewMessage {
            message_key: format!("gmail:account:{index}"),
            from: format!("Sender {index}"),
            subject: format!("Subject {index}"),
        }
    }

    #[test]
    fn a_reminder_names_the_start_in_the_display_zone_and_the_place() {
        let zone = chrono::FixedOffset::east_opt(7 * 3600).unwrap();

        let toast = reminder_toast(&reminder("Planning", " Room 4 "), &zone);
        assert_eq!(toast.title, "Planning");
        assert_eq!(toast.body, "Starts at 17:30 · Room 4");
        assert_eq!(toast.launch, "");
        assert_eq!(reminder_toast(&reminder("", ""), &Utc).title, "(No title)");
        assert_eq!(
            reminder_toast(&reminder("x", ""), &Utc).body,
            "Starts at 10:30"
        );
    }

    #[test]
    fn a_few_new_messages_get_their_own_toasts_and_a_burst_one_summary() {
        let few: Vec<_> = (1..=3).map(message).collect();
        let toasts = mail_toasts(&few);
        assert_eq!(toasts.len(), 3);
        assert_eq!(toasts[0].title, "Sender 1");
        assert_eq!(toasts[0].body, "Subject 1");
        assert_eq!(toasts[0].launch, "--mail-message=gmail:account:1");

        let burst: Vec<_> = (1..=7).map(message).collect();
        let toasts = mail_toasts(&burst);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "7 new messages");
        assert_eq!(toasts[0].launch, "--mail");
        assert!(mail_toasts(&[]).is_empty());
    }

    #[test]
    fn toast_text_cannot_break_out_of_the_xml() {
        let xml = toast_xml(&ToastContent {
            title: "A & B <script>".into(),
            body: "say \"hi\"\u{7}".into(),
            launch: "--mail-message=x\"y".into(),
        });

        assert!(xml.contains("A &amp; B &lt;script&gt;"));
        assert!(xml.contains("say &quot;hi&quot;<"));
        assert!(xml.contains(r#"launch="--mail-message=x&quot;y""#));
        assert!(!xml.contains('\u{7}'));
    }

    #[test]
    fn only_the_tray_s_own_launch_arguments_open_the_ui() {
        assert!(is_launch_argument("--mail"));
        assert!(is_launch_argument("--mail-message=gmail:account:abc"));
        for rejected in [
            "",
            "--mail-message=",
            "--mail-message=a b",
            "--settings",
            "C:\\evil.exe",
        ] {
            assert!(!is_launch_argument(rejected), "{rejected}");
        }
    }
}
