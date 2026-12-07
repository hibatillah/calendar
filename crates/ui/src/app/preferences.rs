use chrono::{Timelike, Weekday};
use std::path::PathBuf;

const MINUTES_PER_DAY: u32 = 24 * 60;

/// Settings kept in `preferences.json` inside the data directory. A missing or corrupt file gives the defaults.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub sunday_first: bool,
    pub tray_all_day: bool,
    pub working_hours: WorkingHours,
    pub theme: ThemeChoice,
    /// 24-hour or 12-hour clock for the times the app shows (typed times stay `HH:MM`).
    pub clock: ClockFormat,
    /// Toasts for event reminders; the tray reads this.
    pub reminders: bool,
    /// Toasts for new Inbox mail; the tray reads this.
    pub mail_toasts: bool,
    pub start_with_windows: bool,
    pub close_to_tray: bool,
    pub mail_density: MailDensity,
    pub mail_layout: MailLayout,
    pub mark_read_on_open: bool,
    /// Which app shows when the window opens.
    pub open_on_start: OpenOnStart,
    /// The app shown when the window was last closed or switched.
    pub last_module: StartModule,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            sunday_first: false,
            tray_all_day: true,
            working_hours: WorkingHours::default(),
            theme: ThemeChoice::System,
            clock: ClockFormat::default(),
            reminders: true,
            mail_toasts: true,
            start_with_windows: false,
            close_to_tray: true,
            mail_density: MailDensity::Compact,
            mail_layout: MailLayout::Focused,
            mark_read_on_open: true,
            open_on_start: OpenOnStart::LastUsed,
            last_module: StartModule::Calendar,
            path: None,
        }
    }
}

/// Light, dark or follow the Windows setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// How times of day are shown: `14:30` or `2:30 PM`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ClockFormat {
    Hours24,
    #[default]
    Hours12,
}

impl ClockFormat {
    /// A time of day: `14:30` or `2:30 PM`.
    pub fn time<T: Timelike>(self, time: &T) -> String {
        match self {
            Self::Hours24 => format!("{:02}:{:02}", time.hour(), time.minute()),
            Self::Hours12 => {
                let (hour, suffix) = Self::twelve(time.hour());

                format!("{hour}:{:02} {suffix}", time.minute())
            }
        }
    }

    /// A time of day without a needless `:00`: `14:30` or `2:30 PM` and `2 PM`. Event blocks,
    /// chips and the popover use it.
    pub fn compact<T: Timelike>(self, time: &T) -> String {
        match self {
            Self::Hours24 => self.time(time),
            Self::Hours12 if time.minute() == 0 => {
                let (hour, suffix) = Self::twelve(time.hour());

                format!("{hour} {suffix}")
            }
            Self::Hours12 => self.time(time),
        }
    }

    /// A span of times joined by an en dash: `10 AM–11:30 AM` or `10:00–11:30`.
    pub fn range<T: Timelike>(self, start: &T, end: &T) -> String {
        format!("{}–{}", self.compact(start), self.compact(end))
    }

    /// A whole hour for the timeline gutter: `14:00` or `2 PM`.
    pub fn hour(self, hour: u32) -> String {
        match self {
            Self::Hours24 => format!("{hour:02}:00"),
            Self::Hours12 => {
                let (hour, suffix) = Self::twelve(hour);

                format!("{hour} {suffix}")
            }
        }
    }

    fn twelve(hour: u32) -> (u32, &'static str) {
        let suffix = if hour < 12 { "AM" } else { "PM" };

        (
            match hour % 12 {
                0 => 12,
                other => other,
            },
            suffix,
        )
    }
}

/// Row height of the mail list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MailDensity {
    #[default]
    Compact,
    Comfortable,
}

/// The app a new window starts in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenOnStart {
    #[default]
    LastUsed,
    Calendar,
    Mail,
}

/// One of the two apps, as remembered between runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StartModule {
    #[default]
    Calendar,
    Mail,
}

/// Where an open message appears: replacing the list, or beside it in a third pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MailLayout {
    #[default]
    Focused,
    ThreePane,
}

/// One weekday's working hours as minutes after local midnight; `end_minute` is on the same day.
/// The hours are kept while the day is switched off.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WorkingDay {
    pub enabled: bool,
    pub start_minute: u32,
    pub end_minute: u32,
}

impl Default for WorkingDay {
    fn default() -> Self {
        Self {
            enabled: false,
            start_minute: 9 * 60,
            end_minute: 17 * 60,
        }
    }
}

impl WorkingDay {
    fn is_valid(&self) -> bool {
        self.start_minute < self.end_minute && self.end_minute < MINUTES_PER_DAY
    }

    /// Reads `HH:MM` text; the end must come after the start on the same day.
    pub fn parse(enabled: bool, start: &str, end: &str) -> Result<Self, String> {
        let minute = |text: &str, label: &str| {
            chrono::NaiveTime::parse_from_str(text.trim(), "%H:%M")
                .map(|time| time.hour() * 60 + time.minute())
                .map_err(|_| format!("Use HH:MM for the {label} time."))
        };
        let day = Self {
            enabled,
            start_minute: minute(start, "start")?,
            end_minute: minute(end, "end")?,
        };
        if day.is_valid() {
            Ok(day)
        } else {
            Err("The end time must be after the start time on the same day.".into())
        }
    }
}

/// The weekly schedule, indexed by days from Monday; it does not depend on the week-start preference.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WorkingHours {
    /// Whether the week and day views shade the hours outside the schedule.
    pub enabled: bool,
    pub days: [WorkingDay; 7],
}

impl Default for WorkingHours {
    fn default() -> Self {
        let mut days = [WorkingDay::default(); 7];
        for day in &mut days[..5] {
            day.enabled = true;
        }
        Self {
            enabled: true,
            days,
        }
    }
}

impl WorkingHours {
    /// Replaces invalid stored hours with the defaults, so a hand-edited file cannot break the grid.
    pub fn sanitized(mut self) -> Self {
        for day in &mut self.days {
            if !day.is_valid() {
                *day = WorkingDay {
                    enabled: day.enabled,
                    ..WorkingDay::default()
                };
            }
        }
        self
    }

    /// Minute range of the day to mark in the grid, or `None` when the marker or the day is off.
    pub fn working_range(&self, weekday: Weekday) -> Option<(u32, u32)> {
        if !self.enabled {
            return None;
        }
        let day = self.days[weekday.num_days_from_monday() as usize];

        day.enabled.then_some((day.start_minute, day.end_minute))
    }
}

impl Preferences {
    /// The file in the data directory. Without a data directory preferences last for this run only.
    pub fn load_from_data_directory() -> Self {
        Self::load(
            brief_platform::paths::data_directory()
                .map(|directory| directory.join("preferences.json")),
        )
    }

    pub fn load(path: Option<PathBuf>) -> Self {
        let mut preferences: Self = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        preferences.working_hours = preferences.working_hours.sanitized();
        preferences.path = path;
        preferences
    }

    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        // Written next to the file and renamed over it, so the tray never reads half a document.
        let temporary = path.with_extension("json.tmp");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&temporary, serde_json::to_vec(self).unwrap_or_default()))
            .and_then(|()| std::fs::rename(&temporary, path));
        if let Err(error) = written {
            tracing::warn!(%error, "Could not save preferences");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("calendar-preferences-{}", uuid::Uuid::new_v4()))
            .join(name)
    }

    #[test]
    fn the_clock_format_shows_both_styles_and_the_edges_of_the_day() {
        let at = |hour, minute| chrono::NaiveTime::from_hms_opt(hour, minute, 0).unwrap();

        assert_eq!(ClockFormat::Hours24.time(&at(0, 5)), "00:05");
        assert_eq!(ClockFormat::Hours12.time(&at(0, 5)), "12:05 AM");
        assert_eq!(ClockFormat::Hours12.time(&at(12, 0)), "12:00 PM");
        assert_eq!(ClockFormat::Hours12.time(&at(14, 30)), "2:30 PM");
        assert_eq!(ClockFormat::Hours24.hour(9), "09:00");
        assert_eq!(ClockFormat::Hours12.hour(0), "12 AM");
        assert_eq!(ClockFormat::Hours12.hour(23), "11 PM");
        // A file without the field takes the design's default, the 12-hour clock.
        let old: Preferences = serde_json::from_str(r#"{"sunday_first":true}"#).unwrap();
        assert_eq!(old.clock, ClockFormat::Hours12);
    }

    #[test]
    fn missing_and_corrupt_files_give_defaults() {
        let missing = temporary_path("preferences.json");
        assert_eq!(
            Preferences::load(Some(missing.clone())),
            Preferences {
                path: Some(missing),
                ..Default::default()
            }
        );

        let corrupt = temporary_path("preferences.json");
        std::fs::create_dir_all(corrupt.parent().unwrap()).unwrap();
        std::fs::write(&corrupt, "{not json").unwrap();
        let loaded = Preferences::load(Some(corrupt.clone()));
        assert!(!loaded.sunday_first && loaded.tray_all_day);
        std::fs::remove_dir_all(corrupt.parent().unwrap()).unwrap();
    }

    #[test]
    fn saved_values_round_trip_and_unknown_fields_are_ignored() {
        let path = temporary_path("preferences.json");
        let mut preferences = Preferences::load(Some(path.clone()));
        preferences.sunday_first = true;
        preferences.tray_all_day = false;
        preferences.save();

        let loaded = Preferences::load(Some(path.clone()));
        assert!(loaded.sunday_first && !loaded.tray_all_day);
        // Written through a temporary file that is renamed over the real one.
        assert!(!path.with_extension("json.tmp").exists());

        std::fs::write(&path, r#"{"sunday_first":true,"old_option":1}"#).unwrap();
        let loaded = Preferences::load(Some(path.clone()));
        assert!(loaded.sunday_first && loaded.tray_all_day);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn working_hours_default_to_weekdays_and_round_trip_with_old_files() {
        let path = temporary_path("preferences.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"sunday_first":true}"#).unwrap();
        let mut preferences = Preferences::load(Some(path.clone()));
        let hours = preferences.working_hours;
        assert!(hours.enabled && hours.days[..5].iter().all(|day| day.enabled));
        assert!(!hours.days[5].enabled && !hours.days[6].enabled);
        assert_eq!(
            (hours.days[0].start_minute, hours.days[0].end_minute),
            (540, 1020)
        );

        preferences.working_hours.days[5] = WorkingDay::parse(true, "10:30", "14:00").unwrap();
        preferences.save();
        let loaded = Preferences::load(Some(path.clone()));
        assert_eq!(loaded.working_hours, preferences.working_hours);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn working_day_rejects_bad_times_and_ranges_that_do_not_end_later_on_the_same_day() {
        assert!(WorkingDay::parse(true, "09:00", "17:00").is_ok());
        for (start, end) in [("09:00", "09:00"), ("17:00", "09:00"), ("09:00", "24:00")] {
            assert!(
                WorkingDay::parse(true, start, end).is_err(),
                "{start}-{end}"
            );
        }
        for (start, end) in [("nine", "17:00"), ("09:00", ""), ("09:61", "17:00")] {
            let message = WorkingDay::parse(true, start, end).unwrap_err();
            assert!(message.starts_with("Use HH:MM"), "{message}");
        }
    }

    #[test]
    fn stored_hours_that_are_invalid_fall_back_and_the_marker_follows_the_schedule() {
        let mut hours = WorkingHours::default();
        hours.days[1].start_minute = 900;
        hours.days[1].end_minute = 600;
        hours.days[2].end_minute = 5000;
        let hours = hours.sanitized();
        assert_eq!(
            hours.days[1],
            WorkingDay {
                enabled: true,
                ..WorkingDay::default()
            }
        );
        assert_eq!(hours.days[2].end_minute, 1020);

        assert_eq!(hours.working_range(Weekday::Mon), Some((540, 1020)));
        assert_eq!(hours.working_range(Weekday::Sat), None);
        let off = WorkingHours {
            enabled: false,
            ..hours
        };
        assert_eq!(off.working_range(Weekday::Mon), None);
    }
}
