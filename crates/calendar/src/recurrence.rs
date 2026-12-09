//! Repeat rules: a typed value for what the event sheet offers, and the conversion to and from the
//! `RRULE` lines of Google's `recurrence` field. Pure: no HTTP, no storage.
//!
//! A [`Repeat`] is always fully explicit (a weekly rule names its weekdays, a monthly rule its day,
//! a yearly rule its month and day), so it can be labelled and compared without the event that owns
//! it. [`Recurrence::parse`] fills those parts from the event's start when the rule leaves them out.
//! A rule that uses anything the sheet cannot edit (`BYSETPOS`, several rules, `BYYEARDAY`, ...) is
//! kept as unsupported: it is shown as a custom rule and never rewritten unless the user picks a
//! new repeat. `EXDATE`, `RDATE` and `EXRULE` lines are kept verbatim next to a rewritten rule, so
//! the occurrences the user deleted from a series stay deleted.

use chrono::{DateTime, Datelike, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;

/// Most repeats Brief writes in one rule; far beyond any sensible calendar.
pub const MAX_REPEAT_COUNT: u32 = 999;
/// Longest gap between repeats Brief writes (`INTERVAL`).
pub const MAX_REPEAT_INTERVAL: u32 = 99;

/// What a repeat does on each round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    Daily,
    /// Sorted Monday to Sunday, never empty, no repeats.
    Weekly {
        weekdays: Vec<Weekday>,
    },
    Monthly(MonthlyRule),
    Yearly {
        month: u32,
        day: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonthlyRule {
    /// The same day number, 1 to 31 (a month without it is skipped, as iCalendar says).
    DayOfMonth(u32),
    /// The nth weekday of the month: `ordinal` is 1 to 4, or -1 for the last one.
    NthWeekday { ordinal: i8, weekday: Weekday },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatEnd {
    Never,
    /// The last day (local date) an occurrence may start on.
    On(NaiveDate),
    /// The total number of occurrences, the first included.
    After(u32),
}

/// One repeat rule as the sheet edits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repeat {
    /// 1 is "every", 2 is "every other", and so on.
    pub interval: u32,
    pub pattern: Pattern,
    pub end: RepeatEnd,
}

/// The ready-made choices of the Repeat menu. Anything else is `Custom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatPreset {
    Daily,
    EveryWeekday,
    WeeklyOnDay,
    EveryTwoWeeksOnDay,
    MonthlyOnDay,
    MonthlyOnNthWeekday,
    YearlyOnDate,
    Custom,
}

/// Where a rule is anchored: the local date the event starts on and the zone its rule runs in.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub date: NaiveDate,
    pub zone: Tz,
}

const WEEKDAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "MO"),
    (Weekday::Tue, "TU"),
    (Weekday::Wed, "WE"),
    (Weekday::Thu, "TH"),
    (Weekday::Fri, "FR"),
    (Weekday::Sat, "SA"),
    (Weekday::Sun, "SU"),
];
const WORK_WEEK: [Weekday; 5] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
];

fn weekday_code(weekday: Weekday) -> &'static str {
    WEEKDAYS[weekday.num_days_from_monday() as usize].1
}

fn parse_weekday(code: &str) -> Option<Weekday> {
    WEEKDAYS
        .iter()
        .find(|(_, name)| *name == code)
        .map(|(weekday, _)| *weekday)
}

/// "Mon", "Tue", ...
pub fn weekday_short(weekday: Weekday) -> &'static str {
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][weekday.num_days_from_monday() as usize]
}

fn month_short(month: u32) -> &'static str {
    [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month as usize).saturating_sub(1).min(11)]
}

fn ordinal_word(number: u32) -> String {
    let suffix = match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };

    format!("{number}{suffix}")
}

fn sorted_weekdays(mut weekdays: Vec<Weekday>) -> Vec<Weekday> {
    weekdays.sort_by_key(|weekday| weekday.num_days_from_monday());
    weekdays.dedup();

    weekdays
}

impl Repeat {
    fn new(interval: u32, pattern: Pattern) -> Self {
        Self {
            interval,
            pattern,
            end: RepeatEnd::Never,
        }
    }

    /// The same rule ending as `end` says.
    #[must_use]
    pub fn ending(mut self, end: RepeatEnd) -> Self {
        self.end = end;

        self
    }

    pub fn daily() -> Self {
        Self::new(1, Pattern::Daily)
    }

    pub fn every_weekday() -> Self {
        Self::new(
            1,
            Pattern::Weekly {
                weekdays: WORK_WEEK.to_vec(),
            },
        )
    }

    /// Every week on the weekday of `date`.
    pub fn weekly_on(date: NaiveDate) -> Self {
        Self::new(
            1,
            Pattern::Weekly {
                weekdays: vec![date.weekday()],
            },
        )
    }

    /// Every other week on the weekday of `date`.
    pub fn every_two_weeks_on(date: NaiveDate) -> Self {
        Self::new(
            2,
            Pattern::Weekly {
                weekdays: vec![date.weekday()],
            },
        )
    }

    /// Every month on the day number of `date`.
    pub fn monthly_on_day(date: NaiveDate) -> Self {
        Self::new(1, Pattern::Monthly(MonthlyRule::DayOfMonth(date.day())))
    }

    /// Every month on the same nth weekday as `date` ("the 2nd Tuesday"; the fifth one is "last").
    pub fn monthly_on_nth_weekday(date: NaiveDate) -> Self {
        let ordinal = match (date.day() - 1) / 7 + 1 {
            5 => -1,
            nth => i8::try_from(nth).unwrap_or(1),
        };

        Self::new(
            1,
            Pattern::Monthly(MonthlyRule::NthWeekday {
                ordinal,
                weekday: date.weekday(),
            }),
        )
    }

    /// Every year on the month and day of `date`.
    pub fn yearly_on(date: NaiveDate) -> Self {
        Self::new(
            1,
            Pattern::Yearly {
                month: date.month(),
                day: date.day(),
            },
        )
    }

    /// The ready-made rule for `preset` on an event starting on `start`; `Custom` has no rule of
    /// its own, so it gives a weekly one the sheet can start editing from.
    pub fn from_preset(preset: RepeatPreset, start: NaiveDate) -> Self {
        match preset {
            RepeatPreset::Daily => Self::daily(),
            RepeatPreset::EveryWeekday => Self::every_weekday(),
            RepeatPreset::WeeklyOnDay | RepeatPreset::Custom => Self::weekly_on(start),
            RepeatPreset::EveryTwoWeeksOnDay => Self::every_two_weeks_on(start),
            RepeatPreset::MonthlyOnDay => Self::monthly_on_day(start),
            RepeatPreset::MonthlyOnNthWeekday => Self::monthly_on_nth_weekday(start),
            RepeatPreset::YearlyOnDate => Self::yearly_on(start),
        }
    }

    /// Which menu entry this rule is for an event starting on `start`. A rule that ends is custom.
    pub fn preset(&self, start: NaiveDate) -> RepeatPreset {
        const PRESETS: [RepeatPreset; 7] = [
            RepeatPreset::Daily,
            RepeatPreset::EveryWeekday,
            RepeatPreset::WeeklyOnDay,
            RepeatPreset::EveryTwoWeeksOnDay,
            RepeatPreset::MonthlyOnDay,
            RepeatPreset::MonthlyOnNthWeekday,
            RepeatPreset::YearlyOnDate,
        ];

        PRESETS
            .into_iter()
            .find(|preset| *self == Self::from_preset(*preset, start))
            .unwrap_or(RepeatPreset::Custom)
    }

    /// The limits the sheet and Google both keep, as a message the sheet can show.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_REPEAT_INTERVAL).contains(&self.interval) {
            return Err(format!(
                "A repeat can skip between 1 and {MAX_REPEAT_INTERVAL} periods."
            ));
        }
        match &self.pattern {
            Pattern::Daily => {}
            Pattern::Weekly { weekdays } => {
                if weekdays.is_empty() {
                    return Err("Choose at least one weekday to repeat on.".into());
                }
            }
            Pattern::Monthly(MonthlyRule::DayOfMonth(day)) => {
                if !(1..=31).contains(day) {
                    return Err("A month has days 1 to 31.".into());
                }
            }
            Pattern::Monthly(MonthlyRule::NthWeekday { ordinal, .. }) => {
                if !matches!(ordinal, 1..=4 | -1) {
                    return Err("Choose the 1st to 4th or the last weekday of the month.".into());
                }
            }
            Pattern::Yearly { month, day } => {
                // Year 2000 is a leap year, so February 29 stays allowed.
                if NaiveDate::from_ymd_opt(2000, *month, *day).is_none() {
                    return Err("Choose a date that exists in a year.".into());
                }
            }
        }
        if let RepeatEnd::After(count) = self.end
            && !(1..=MAX_REPEAT_COUNT).contains(&count)
        {
            return Err(format!(
                "A repeat can end after 1 to {MAX_REPEAT_COUNT} times."
            ));
        }

        Ok(())
    }

    /// "Every 2 weeks on Tue", "Every weekday", "Every month on the 2nd Tue, 10 times".
    pub fn label(&self) -> String {
        let every = |unit: &str| match self.interval {
            1 => format!("Every {unit}"),
            count => format!("Every {count} {unit}s"),
        };
        let mut text = match &self.pattern {
            Pattern::Daily => every("day"),
            Pattern::Weekly { weekdays } if self.interval == 1 && weekdays == &WORK_WEEK => {
                "Every weekday".into()
            }
            Pattern::Weekly { weekdays } if self.interval == 1 && weekdays.len() == 7 => {
                "Every day".into()
            }
            Pattern::Weekly { weekdays } => format!(
                "{} on {}",
                every("week"),
                weekdays
                    .iter()
                    .map(|weekday| weekday_short(*weekday))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Pattern::Monthly(MonthlyRule::DayOfMonth(day)) => {
                format!("{} on the {}", every("month"), ordinal_word(*day))
            }
            Pattern::Monthly(MonthlyRule::NthWeekday { ordinal, weekday }) => format!(
                "{} on the {} {}",
                every("month"),
                if *ordinal < 0 {
                    "last".to_owned()
                } else {
                    ordinal_word(u32::from(ordinal.unsigned_abs()))
                },
                weekday_short(*weekday)
            ),
            Pattern::Yearly { month, day } => {
                format!("{} on {} {day}", every("year"), month_short(*month))
            }
        };
        match self.end {
            RepeatEnd::Never => {}
            RepeatEnd::On(date) => {
                text.push_str(&format!(
                    ", until {} {}, {}",
                    month_short(date.month()),
                    date.day(),
                    date.year()
                ));
            }
            RepeatEnd::After(1) => text.push_str(", 1 time"),
            RepeatEnd::After(count) => text.push_str(&format!(", {count} times")),
        }

        text
    }

    /// The `RRULE:` line. A timed event ends on a date at the last second of that local day in
    /// `zone`, written in UTC as RFC 5545 asks; an all-day event ends on the plain date.
    pub fn to_rrule(&self, all_day: bool, zone: Tz) -> String {
        let mut parts = vec![format!(
            "FREQ={}",
            match self.pattern {
                Pattern::Daily => "DAILY",
                Pattern::Weekly { .. } => "WEEKLY",
                Pattern::Monthly(_) => "MONTHLY",
                Pattern::Yearly { .. } => "YEARLY",
            }
        )];
        if self.interval != 1 {
            parts.push(format!("INTERVAL={}", self.interval));
        }
        match &self.pattern {
            Pattern::Daily => {}
            Pattern::Weekly { weekdays } => parts.push(format!(
                "BYDAY={}",
                weekdays
                    .iter()
                    .map(|weekday| weekday_code(*weekday))
                    .collect::<Vec<_>>()
                    .join(",")
            )),
            Pattern::Monthly(MonthlyRule::DayOfMonth(day)) => {
                parts.push(format!("BYMONTHDAY={day}"));
            }
            Pattern::Monthly(MonthlyRule::NthWeekday { ordinal, weekday }) => {
                parts.push(format!("BYDAY={ordinal}{}", weekday_code(*weekday)));
            }
            Pattern::Yearly { month, day } => {
                parts.push(format!("BYMONTH={month}"));
                parts.push(format!("BYMONTHDAY={day}"));
            }
        }
        match self.end {
            RepeatEnd::Never => {}
            RepeatEnd::After(count) => parts.push(format!("COUNT={count}")),
            RepeatEnd::On(date) if all_day => {
                parts.push(format!("UNTIL={}", date.format("%Y%m%d")))
            }
            RepeatEnd::On(date) => parts.push(format!("UNTIL={}", end_of_day_utc(date, zone))),
        }

        format!("RRULE:{}", parts.join(";"))
    }
}

/// `20261231T165959Z`: the last second of `date` in `zone`, in UTC.
fn end_of_day_utc(date: NaiveDate, zone: Tz) -> String {
    let local = date.and_hms_opt(23, 59, 59).expect("23:59:59 exists");
    let instant = match zone.from_local_datetime(&local) {
        LocalResult::Single(instant) | LocalResult::Ambiguous(_, instant) => {
            instant.with_timezone(&Utc)
        }
        // A gap at the end of the day does not occur in practice; fall back to the UTC reading.
        LocalResult::None => DateTime::from_naive_utc_and_offset(local, Utc),
    };

    instant.format("%Y%m%dT%H%M%SZ").to_string()
}

/// What an event's `recurrence` lines say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recurrence {
    /// The rule, when there is exactly one and the sheet can edit all of it.
    pub repeat: Option<Repeat>,
    /// There is a rule, but it uses something the sheet cannot edit (or there are several).
    pub unsupported_rule: bool,
    /// `EXDATE`, `RDATE` and `EXRULE` lines, kept as they are when the rule is rewritten.
    pub kept_lines: Vec<String>,
}

impl Recurrence {
    /// Reads the lines of a recurring event whose first occurrence starts as `anchor` says.
    pub fn parse(lines: &[String], anchor: Anchor) -> Self {
        let mut rules = Vec::new();
        let mut kept_lines = Vec::new();
        for line in lines {
            if line.len() >= 6 && line[..6].eq_ignore_ascii_case("RRULE:") {
                rules.push(&line[6..]);
            } else {
                kept_lines.push(line.clone());
            }
        }
        let repeat = match rules.as_slice() {
            [rule] => parse_rule(rule, anchor),
            _ => None,
        };

        Self {
            unsupported_rule: !rules.is_empty() && repeat.is_none(),
            repeat,
            kept_lines,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.repeat.is_none() && !self.unsupported_rule && self.kept_lines.is_empty()
    }

    /// The lines to send for `repeat` in place of this recurrence's rule, with the kept lines after it.
    pub fn lines_with(&self, repeat: &Repeat, all_day: bool, zone: Tz) -> Vec<String> {
        let mut lines = vec![repeat.to_rrule(all_day, zone)];
        lines.extend(self.kept_lines.iter().cloned());

        lines
    }
}

/// The lines of a new rule on an event that has none yet.
pub fn recurrence_lines(repeat: &Repeat, all_day: bool, zone: Tz) -> Vec<String> {
    vec![repeat.to_rrule(all_day, zone)]
}

fn parse_rule(rule: &str, anchor: Anchor) -> Option<Repeat> {
    let (mut frequency, mut interval, mut count, mut until) = (None, 1_u32, None, None);
    let (mut by_day, mut by_month_day, mut by_month) = (None, None, None);
    for part in rule.split(';').filter(|part| !part.is_empty()) {
        let (key, value) = part.split_once('=')?;
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => frequency = Some(value.to_ascii_uppercase()),
            "INTERVAL" => interval = value.parse().ok().filter(|interval| *interval >= 1)?,
            "COUNT" => count = Some(value.parse::<u32>().ok().filter(|count| *count >= 1)?),
            "UNTIL" => until = Some(parse_until(value, anchor.zone)?),
            "BYDAY" => by_day = Some(value.to_ascii_uppercase()),
            "BYMONTHDAY" => by_month_day = Some(value.parse::<u32>().ok()?),
            "BYMONTH" => by_month = Some(value.parse::<u32>().ok()?),
            // Only the Monday start Brief itself writes (none) and Google's own default are safe to drop.
            "WKST" if value.eq_ignore_ascii_case("MO") || value.eq_ignore_ascii_case("SU") => {}
            _ => return None,
        }
    }
    if count.is_some() && until.is_some() {
        return None;
    }
    let end = match (count, until) {
        (Some(count), _) => RepeatEnd::After(count),
        (_, Some(date)) => RepeatEnd::On(date),
        _ => RepeatEnd::Never,
    };
    let pattern = match frequency?.as_str() {
        "DAILY" if by_day.is_none() && by_month_day.is_none() && by_month.is_none() => {
            Pattern::Daily
        }
        "WEEKLY" if by_month_day.is_none() && by_month.is_none() => {
            let weekdays = match by_day {
                None => vec![anchor.date.weekday()],
                Some(list) => list
                    .split(',')
                    .map(parse_weekday)
                    .collect::<Option<Vec<_>>>()?,
            };

            Pattern::Weekly {
                weekdays: sorted_weekdays(weekdays),
            }
        }
        "MONTHLY" if by_month.is_none() => match (by_day, by_month_day) {
            (None, None) => Pattern::Monthly(MonthlyRule::DayOfMonth(anchor.date.day())),
            (None, Some(day)) => Pattern::Monthly(MonthlyRule::DayOfMonth(day)),
            (Some(list), None) => Pattern::Monthly(parse_nth_weekday(&list)?),
            (Some(_), Some(_)) => return None,
        },
        "YEARLY" if by_day.is_none() => match (by_month, by_month_day) {
            (None, None) => Pattern::Yearly {
                month: anchor.date.month(),
                day: anchor.date.day(),
            },
            (Some(month), Some(day)) => Pattern::Yearly { month, day },
            _ => return None,
        },
        _ => return None,
    };
    let repeat = Repeat {
        interval,
        pattern,
        end,
    };

    repeat.validate().ok().map(|()| repeat)
}

/// `2TU` or `-1FR`: one weekday with an ordinal.
fn parse_nth_weekday(list: &str) -> Option<MonthlyRule> {
    if list.contains(',') || list.len() < 3 {
        return None;
    }
    let (number, code) = list.split_at(list.len() - 2);

    Some(MonthlyRule::NthWeekday {
        ordinal: number.parse().ok()?,
        weekday: parse_weekday(code)?,
    })
}

/// A date (`20261231`), a UTC time (`20261231T165959Z`) or a floating one; the local date it falls
/// on in `zone`.
fn parse_until(value: &str, zone: Tz) -> Option<NaiveDate> {
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y%m%d") {
        return Some(date);
    }
    if let Some(utc) = value.strip_suffix('Z') {
        let naive = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?;

        return Some(
            DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc)
                .with_timezone(&zone)
                .date_naive(),
        );
    }

    NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S")
        .ok()
        .map(|naive| naive.date())
}

#[cfg(test)]
mod tests;
