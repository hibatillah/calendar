//! How the event form shows and reads times and dates: "12:30 AM" or "00:30" by the Time format
//! setting, "Tue Dec 8" for a date. Typing still accepts `HH:MM`, `h:mm AM` and `YYYY-MM-DD`.

use super::preferences::ClockFormat;
use chrono::{Datelike, NaiveDate};

/// The time of day as the form shows it.
pub(super) fn time_text(clock: ClockFormat, minutes: u32) -> String {
    let time = chrono::NaiveTime::from_hms_opt(minutes / 60 % 24, minutes % 60, 0).unwrap();

    clock.time(&time)
}

/// Minutes after midnight from `HH:MM`, `H:MM`, `h:mm AM`, `h AM` or `h:mmpm`.
pub(super) fn parse_time(text: &str) -> Option<u32> {
    let upper = text.trim().to_ascii_uppercase();
    let (number, meridiem) = if let Some(rest) = upper.strip_suffix("AM") {
        (rest.trim(), Some(false))
    } else if let Some(rest) = upper.strip_suffix("PM") {
        (rest.trim(), Some(true))
    } else {
        (upper.as_str(), None)
    };
    let (hour, minute) = match number.split_once(':') {
        Some((hour, minute)) => (hour.trim(), minute.trim()),
        None if meridiem.is_some() => (number, "0"),
        None => return None,
    };
    let digits = |value: &str| {
        (!value.is_empty() && value.len() <= 2 && value.bytes().all(|b| b.is_ascii_digit()))
            .then(|| value.parse::<u32>().ok())
            .flatten()
    };
    let (hour, minute) = (digits(hour)?, digits(minute)?);
    if minute > 59 {
        return None;
    }
    let hour = match meridiem {
        Some(afternoon) => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            hour % 12 + if afternoon { 12 } else { 0 }
        }
        None if hour > 23 => return None,
        None => hour,
    };

    Some(hour * 60 + minute)
}

/// "Tue Dec 8", with the year when it is not `current_year`.
pub(super) fn date_text(date: NaiveDate, current_year: i32) -> String {
    if date.year() == current_year {
        date.format("%a %b %-d").to_string()
    } else {
        date.format("%a %b %-d, %Y").to_string()
    }
}

/// A date from `YYYY-MM-DD`, or from "Tue Dec 8", "Dec 8", "8 Dec" and the same with a year; a
/// date without a year takes `default_year`. A typed weekday is ignored.
pub(super) fn parse_date(text: &str, default_year: i32) -> Option<NaiveDate> {
    let text = text.trim();
    if let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Some(date);
    }
    let mut words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !word.is_empty())
        .collect();
    if words.first().is_some_and(|word| {
        word.len() >= 3
            && word.chars().all(|c| c.is_ascii_alphabetic())
            && word.parse::<chrono::Weekday>().is_ok()
    }) {
        words.remove(0);
    }
    let year = match words.len() {
        2 => default_year.to_string(),
        3 => words.pop()?.to_owned(),
        _ => return None,
    };
    let (first, second) = (words[0], words[1]);
    let (month, day) = if first.chars().all(|c| c.is_ascii_digit()) {
        (second, first)
    } else {
        (first, second)
    };

    NaiveDate::parse_from_str(&format!("{month} {day} {year}"), "%b %d %Y")
        .or_else(|_| NaiveDate::parse_from_str(&format!("{month} {day} {year}"), "%B %d %Y"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn times_are_shown_by_the_clock_and_read_back() {
        assert_eq!(time_text(ClockFormat::Hours12, 30), "12:30 AM");
        assert_eq!(time_text(ClockFormat::Hours12, 13 * 60), "1:00 PM");
        assert_eq!(time_text(ClockFormat::Hours24, 30), "00:30");
        for minutes in [0, 30, 12 * 60, 12 * 60 + 5, 23 * 60 + 59] {
            for clock in [ClockFormat::Hours12, ClockFormat::Hours24] {
                assert_eq!(parse_time(&time_text(clock, minutes)), Some(minutes));
            }
        }
    }

    #[test]
    fn typed_times_in_either_style_parse() {
        assert_eq!(parse_time("09:00"), Some(540));
        assert_eq!(parse_time("9:05"), Some(545));
        assert_eq!(parse_time("1 am"), Some(60));
        assert_eq!(parse_time("12 PM"), Some(720));
        assert_eq!(parse_time("12:15am"), Some(15));
        assert_eq!(parse_time("11:59 PM"), Some(23 * 60 + 59));
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("13 PM"), None);
        assert_eq!(parse_time("0 AM"), None);
        assert_eq!(parse_time("9:60"), None);
        assert_eq!(parse_time("nine"), None);
        assert_eq!(parse_time("9"), None);
    }

    #[test]
    fn dates_are_shown_short_and_read_back() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        assert_eq!(date_text(date, 2026), "Tue Dec 8");
        assert_eq!(date_text(date, 2025), "Tue Dec 8, 2026");
        assert_eq!(parse_date("Tue Dec 8", 2026), Some(date));
        assert_eq!(parse_date("Tue Dec 8, 2026", 2025), Some(date));
        assert_eq!(parse_date("2026-12-08", 2000), Some(date));
        assert_eq!(parse_date("dec 8", 2026), Some(date));
        assert_eq!(parse_date("8 December", 2026), Some(date));
        assert_eq!(
            parse_date("Wed Dec 8", 2026),
            Some(date),
            "weekday is ignored"
        );
        assert_eq!(parse_date("Dec 32", 2026), None);
        assert_eq!(parse_date("soon", 2026), None);
    }
}
