//! The pure parts of the event sheet's pickers: the time list, the mini month, zone and repeat
//! labels, the custom repeat builder, guest addresses and the links kept in the description.

use super::form_time::time_text;
use super::preferences::ClockFormat;
use brief_calendar::recurrence::{MonthlyRule, Pattern, Repeat, RepeatEnd, RepeatPreset};
use brief_model::{MAX_STORED_ATTENDEES, is_plausible_email};
use chrono::{Datelike, Duration, NaiveDate, Weekday};

/// One row of the time list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TimeOption {
    pub minutes: u32,
    pub label: String,
    /// The length from the start time, for an end-time list ("30min", "1h 30min").
    pub duration: Option<String>,
}

/// Every quarter hour of a day. With `after` (the start time) only later times are listed, each
/// with its length from the start.
pub(super) fn time_options(clock: ClockFormat, after: Option<u32>) -> Vec<TimeOption> {
    (0..24 * 4)
        .map(|step| step * 15)
        .filter(|minutes| after.is_none_or(|start| *minutes > start))
        .map(|minutes| TimeOption {
            minutes,
            label: time_text(clock, minutes),
            duration: after
                .map(|start| super::event_sheet::short_duration(i64::from(minutes - start))),
        })
        .collect()
}

/// The first day of `date`'s month moved by `months`.
pub(super) fn shift_month(date: NaiveDate, months: i32) -> NaiveDate {
    let index = date.year() * 12 + date.month0() as i32 + months;

    NaiveDate::from_ymd_opt(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1)
        .unwrap_or(date)
}

/// Six weeks of days that cover `month`, the first column being Monday or Sunday.
pub(super) fn month_cells(month: NaiveDate, sunday_first: bool) -> Vec<NaiveDate> {
    let first = month.with_day(1).unwrap_or(month);
    let lead = if sunday_first {
        first.weekday().num_days_from_sunday()
    } else {
        first.weekday().num_days_from_monday()
    };
    let start = first - Duration::days(i64::from(lead));

    (0..42)
        .map(|offset| start + Duration::days(offset))
        .collect()
}

/// "GMT+07:00", "GMT-03:30".
pub(super) fn gmt_long(offset_seconds: i32) -> String {
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let minutes = offset_seconds.abs() / 60;

    format!("GMT{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

fn ordinal(number: u32) -> String {
    let suffix = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };

    format!("{number}{suffix}")
}

/// A Repeat menu entry named for the event's start date: "Weekly on Tuesday", "Monthly on the
/// 2nd Tuesday", "Annually on Dec 8".
pub(super) fn preset_label(preset: RepeatPreset, date: NaiveDate) -> String {
    let weekday = date.format("%A");

    match preset {
        RepeatPreset::Daily => "Daily".to_owned(),
        RepeatPreset::EveryWeekday => "Every weekday (Mon\u{2013}Fri)".to_owned(),
        RepeatPreset::WeeklyOnDay => format!("Weekly on {weekday}"),
        RepeatPreset::EveryTwoWeeksOnDay => format!("Every 2 weeks on {weekday}"),
        RepeatPreset::MonthlyOnDay => format!("Monthly on day {}", date.day()),
        RepeatPreset::MonthlyOnNthWeekday => {
            let nth = (date.day() - 1) / 7 + 1;
            let word = if nth == 5 {
                "last".to_owned()
            } else {
                ordinal(nth)
            };

            format!("Monthly on the {word} {weekday}")
        }
        RepeatPreset::YearlyOnDate => format!("Annually on {}", date.format("%b %-d")),
        RepeatPreset::Custom => "Custom\u{2026}".to_owned(),
    }
}

/// The presets in menu order.
pub(super) const PRESETS: [RepeatPreset; 8] = [
    RepeatPreset::Daily,
    RepeatPreset::EveryWeekday,
    RepeatPreset::WeeklyOnDay,
    RepeatPreset::EveryTwoWeeksOnDay,
    RepeatPreset::MonthlyOnDay,
    RepeatPreset::MonthlyOnNthWeekday,
    RepeatPreset::YearlyOnDate,
    RepeatPreset::Custom,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Never,
    After,
    On,
}

/// The custom repeat builder's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CustomRepeat {
    pub interval: u32,
    pub unit: Unit,
    pub weekdays: Vec<Weekday>,
    /// Monthly: the same day number (true) or the same nth weekday (false).
    pub by_day_number: bool,
    pub end: End,
    pub count: u32,
}

impl CustomRepeat {
    /// Starts from the event's date: every week on its weekday.
    pub(super) fn starting(date: NaiveDate) -> Self {
        Self {
            interval: 1,
            unit: Unit::Week,
            weekdays: vec![date.weekday()],
            by_day_number: true,
            end: End::Never,
            count: 10,
        }
    }

    /// The same builder showing an existing rule, so editing it starts from what it says.
    pub(super) fn from_repeat(repeat: &Repeat, date: NaiveDate) -> Self {
        let mut custom = Self::starting(date);
        custom.interval = repeat.interval;
        match &repeat.pattern {
            Pattern::Daily => custom.unit = Unit::Day,
            Pattern::Weekly { weekdays } => {
                custom.unit = Unit::Week;
                custom.weekdays = weekdays.clone();
            }
            Pattern::Monthly(rule) => {
                custom.unit = Unit::Month;
                custom.by_day_number = matches!(rule, MonthlyRule::DayOfMonth(_));
            }
            Pattern::Yearly { .. } => custom.unit = Unit::Year,
        }
        match repeat.end {
            RepeatEnd::Never => custom.end = End::Never,
            RepeatEnd::After(count) => {
                custom.end = End::After;
                custom.count = count;
            }
            RepeatEnd::On(_) => custom.end = End::On,
        }

        custom
    }

    /// The rule for an event on `date`; `until` is the typed last day for [`End::On`].
    pub(super) fn to_repeat(
        &self,
        date: NaiveDate,
        until: Option<NaiveDate>,
    ) -> Result<Repeat, String> {
        let mut repeat = match self.unit {
            Unit::Day => Repeat::daily(),
            Unit::Week => {
                let mut repeat = Repeat::weekly_on(date);
                repeat.pattern = Pattern::Weekly {
                    weekdays: {
                        let mut days = self.weekdays.clone();
                        days.sort_by_key(|day| day.num_days_from_monday());
                        days.dedup();
                        days
                    },
                };
                repeat
            }
            Unit::Month if self.by_day_number => Repeat::monthly_on_day(date),
            Unit::Month => Repeat::monthly_on_nth_weekday(date),
            Unit::Year => Repeat::yearly_on(date),
        };
        repeat.interval = self.interval;
        repeat.end = match self.end {
            End::Never => RepeatEnd::Never,
            End::After => RepeatEnd::After(self.count),
            End::On => RepeatEnd::On(until.ok_or("Type the last day, such as 2026-12-31.")?),
        };
        repeat.validate()?;

        Ok(repeat)
    }
}

/// Addresses typed or pasted into the guest field: split at spaces, commas and semicolons;
/// "Name <a@b.co>" gives the address in the brackets.
pub(super) fn parse_guest_emails(text: &str) -> Vec<String> {
    text.split(|character: char| character.is_whitespace() || matches!(character, ',' | ';'))
        .map(|word| word.trim_matches(|character| matches!(character, '<' | '>' | '"')))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Why `typed` cannot join a guest list of `count` already holding `listed`, or `None` when it can.
pub(super) fn guest_problem(typed: &str, listed: &[&str], count: usize) -> Option<String> {
    if !is_plausible_email(typed) {
        return Some(format!("{typed} is not an email address."));
    }
    if listed
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(typed))
    {
        return Some(format!("{typed} is already a guest."));
    }
    if count >= MAX_STORED_ATTENDEES {
        return Some(format!(
            "An event can have at most {MAX_STORED_ATTENDEES} guests here."
        ));
    }

    None
}

/// Whether `text` is a link the links list accepts.
pub(super) fn is_link(text: &str) -> bool {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));

    rest.is_some_and(|rest| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        !host.is_empty() && !text.contains(char::is_whitespace)
    })
}

/// The description text and the links listed under it: the trailing lines that are links, after a
/// blank line, are the list.
pub(super) fn split_description(description: &str) -> (String, Vec<String>) {
    let lines: Vec<&str> = description.lines().collect();
    let mut start = lines.len();
    while start > 0 && is_link(lines[start - 1].trim()) {
        start -= 1;
    }
    let separated = start == 0
        || lines
            .get(start.wrapping_sub(1))
            .is_some_and(|line| line.trim().is_empty());
    if start == lines.len() || !separated {
        return (description.to_owned(), Vec::new());
    }
    let text = lines[..start].join("\n").trim_end().to_owned();

    (
        text,
        lines[start..]
            .iter()
            .map(|line| line.trim().to_owned())
            .collect(),
    )
}

/// The description as saved: the text, a blank line and one link per line.
pub(super) fn compose_description(text: &str, links: &[String]) -> String {
    if links.is_empty() {
        return text.to_owned();
    }
    if text.trim().is_empty() {
        return links.join("\n");
    }

    format!("{}\n\n{}", text.trim_end(), links.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn the_time_list_is_every_quarter_hour_and_the_end_list_shows_lengths() {
        let all = time_options(ClockFormat::Hours24, None);
        assert_eq!(
            (all.len(), all[0].label.as_str(), all[95].label.as_str()),
            (96, "00:00", "23:45")
        );
        let twelve = time_options(ClockFormat::Hours12, None);
        assert_eq!(twelve[53].label, "1:15 PM");
        let end = time_options(ClockFormat::Hours12, Some(13 * 60));
        assert_eq!(end[0].minutes, 13 * 60 + 15);
        assert_eq!(end[0].duration.as_deref(), Some("15min"));
        assert_eq!(end[1].duration.as_deref(), Some("30min"));
        assert_eq!(end[3].duration.as_deref(), Some("1h"));
        assert_eq!(end[5].duration.as_deref(), Some("1h 30min"));
    }

    #[test]
    fn the_mini_month_covers_six_weeks_from_the_chosen_first_day() {
        let december = date(2026, 12, 1);
        let monday = month_cells(december, false);
        assert_eq!((monday.len(), monday[0]), (42, date(2026, 11, 30)));
        let sunday = month_cells(december, true);
        assert_eq!(sunday[0], date(2026, 11, 29));
        assert!(monday.contains(&date(2026, 12, 31)));
        assert_eq!(shift_month(date(2026, 12, 15), 1), date(2027, 1, 1));
        assert_eq!(shift_month(date(2026, 1, 31), -1), date(2025, 12, 1));
    }

    #[test]
    fn zone_offsets_and_repeat_entries_read_from_the_date() {
        assert_eq!(gmt_long(7 * 3600), "GMT+07:00");
        assert_eq!(gmt_long(-(3 * 3600 + 1800)), "GMT-03:30");
        let tuesday = date(2026, 12, 8);
        assert_eq!(
            preset_label(RepeatPreset::WeeklyOnDay, tuesday),
            "Weekly on Tuesday"
        );
        assert_eq!(
            preset_label(RepeatPreset::MonthlyOnNthWeekday, tuesday),
            "Monthly on the 2nd Tuesday"
        );
        assert_eq!(
            preset_label(RepeatPreset::MonthlyOnDay, tuesday),
            "Monthly on day 8"
        );
        assert_eq!(
            preset_label(RepeatPreset::YearlyOnDate, tuesday),
            "Annually on Dec 8"
        );
        assert_eq!(
            preset_label(RepeatPreset::MonthlyOnNthWeekday, date(2026, 12, 29)),
            "Monthly on the last Tuesday"
        );
    }

    #[test]
    fn the_custom_builder_makes_a_valid_rule_or_says_why_not() {
        let tuesday = date(2026, 12, 8);
        let mut custom = CustomRepeat::starting(tuesday);
        custom.interval = 2;
        custom.weekdays = vec![Weekday::Thu, Weekday::Tue];
        let repeat = custom.to_repeat(tuesday, None).unwrap();
        assert_eq!(repeat.label(), "Every 2 weeks on Tue, Thu");
        custom.end = End::After;
        custom.count = 5;
        assert_eq!(
            custom.to_repeat(tuesday, None).unwrap().label(),
            "Every 2 weeks on Tue, Thu, 5 times"
        );
        custom.end = End::On;
        assert!(custom.to_repeat(tuesday, None).is_err());
        custom.weekdays.clear();
        custom.end = End::Never;
        assert!(custom.to_repeat(tuesday, None).is_err());
        custom.interval = 100;
        custom.weekdays = vec![Weekday::Tue];
        assert!(custom.to_repeat(tuesday, None).is_err());
        let from = CustomRepeat::from_repeat(&Repeat::monthly_on_nth_weekday(tuesday), tuesday);
        assert_eq!((from.unit, from.by_day_number), (Unit::Month, false));
    }

    #[test]
    fn guests_are_split_checked_and_capped() {
        assert_eq!(
            parse_guest_emails("a@x.co, Bo <b@x.co>; c@x.co"),
            ["a@x.co", "Bo", "b@x.co", "c@x.co"]
        );
        assert_eq!(guest_problem("a@x.co", &[], 0), None);
        assert!(
            guest_problem("Bo", &[], 0)
                .unwrap()
                .contains("not an email")
        );
        assert!(
            guest_problem("A@x.co", &["a@x.co"], 1)
                .unwrap()
                .contains("already")
        );
        assert!(
            guest_problem("z@x.co", &[], MAX_STORED_ATTENDEES)
                .unwrap()
                .contains("at most")
        );
    }

    #[test]
    fn links_round_trip_through_the_description() {
        assert!(is_link("https://example.com/a?b=1") && is_link("http://x.co"));
        assert!(!is_link("example.com") && !is_link("https://") && !is_link("https://a b"));
        let links = vec![
            "https://example.com/doc".to_owned(),
            "https://x.co".to_owned(),
        ];
        let saved = compose_description("Agenda\nitem 2", &links);
        assert_eq!(
            saved,
            "Agenda\nitem 2\n\nhttps://example.com/doc\nhttps://x.co"
        );
        assert_eq!(
            split_description(&saved),
            ("Agenda\nitem 2".to_owned(), links.clone())
        );
        assert_eq!(
            compose_description("", &links),
            "https://example.com/doc\nhttps://x.co"
        );
        assert_eq!(
            split_description("https://example.com/doc"),
            (String::new(), vec!["https://example.com/doc".to_owned()])
        );
        // A link inside the text, with no blank line before it, stays in the text.
        let inline = "See\nhttps://x.co";
        assert_eq!(split_description(inline), (inline.to_owned(), Vec::new()));
    }
}
