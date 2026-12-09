use super::*;
use chrono_tz::{America::New_York, Asia::Jakarta};

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

fn anchor(start: NaiveDate) -> Anchor {
    Anchor {
        date: start,
        zone: Jakarta,
    }
}

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| (*line).to_owned()).collect()
}

/// Tuesday, 2026-10-13: the 2nd Tuesday of its month.
const TUESDAY: fn() -> NaiveDate = || date(2026, 10, 13);

fn round_trip(repeat: &Repeat, all_day: bool) -> Repeat {
    let line = repeat.to_rrule(all_day, Jakarta);
    let parsed = Recurrence::parse(std::slice::from_ref(&line), anchor(TUESDAY()));

    assert!(!parsed.unsupported_rule, "{line} must parse");
    parsed.repeat.unwrap()
}

#[test]
fn every_preset_writes_its_rule_and_reads_back_as_itself() {
    let start = TUESDAY();
    let expected = [
        (RepeatPreset::Daily, "RRULE:FREQ=DAILY"),
        (
            RepeatPreset::EveryWeekday,
            "RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        ),
        (RepeatPreset::WeeklyOnDay, "RRULE:FREQ=WEEKLY;BYDAY=TU"),
        (
            RepeatPreset::EveryTwoWeeksOnDay,
            "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU",
        ),
        (
            RepeatPreset::MonthlyOnDay,
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=13",
        ),
        (
            RepeatPreset::MonthlyOnNthWeekday,
            "RRULE:FREQ=MONTHLY;BYDAY=2TU",
        ),
        (
            RepeatPreset::YearlyOnDate,
            "RRULE:FREQ=YEARLY;BYMONTH=10;BYMONTHDAY=13",
        ),
    ];

    for (preset, line) in expected {
        let repeat = Repeat::from_preset(preset, start);

        assert_eq!(repeat.to_rrule(false, Jakarta), line);
        assert_eq!(round_trip(&repeat, false), repeat);
        assert_eq!(repeat.preset(start), preset, "{line}");
        assert_eq!(repeat.validate(), Ok(()));
    }
}

#[test]
fn a_rule_that_leaves_parts_out_takes_them_from_the_start_date() {
    let parse = |rule: &str, start: NaiveDate| {
        Recurrence::parse(&lines(&[rule]), anchor(start))
            .repeat
            .unwrap()
    };

    assert_eq!(
        parse("RRULE:FREQ=WEEKLY", TUESDAY()),
        Repeat::weekly_on(TUESDAY())
    );
    assert_eq!(
        parse("RRULE:FREQ=MONTHLY", TUESDAY()),
        Repeat::monthly_on_day(TUESDAY())
    );
    assert_eq!(
        parse("RRULE:FREQ=YEARLY", TUESDAY()),
        Repeat::yearly_on(TUESDAY())
    );
    // Lower case and Google's own Sunday week start are accepted.
    assert_eq!(
        parse("rrule:freq=daily;wkst=SU", TUESDAY()),
        Repeat::daily()
    );
}

#[test]
fn the_last_weekday_and_a_fifth_weekday_are_both_last() {
    let fifth_friday = date(2026, 10, 30);
    let last = Repeat::monthly_on_nth_weekday(fifth_friday);

    assert_eq!(
        last.to_rrule(false, Jakarta),
        "RRULE:FREQ=MONTHLY;BYDAY=-1FR"
    );
    assert_eq!(round_trip(&last, false), last);
    assert_eq!(last.label(), "Every month on the last Fri");
    assert_eq!(
        Repeat::monthly_on_nth_weekday(date(2026, 10, 23)).to_rrule(false, Jakarta),
        "RRULE:FREQ=MONTHLY;BYDAY=4FR"
    );
}

#[test]
fn custom_rules_round_trip_with_every_kind_of_end() {
    let custom = [
        Repeat {
            interval: 3,
            pattern: Pattern::Daily,
            end: RepeatEnd::After(10),
        },
        Repeat {
            interval: 2,
            pattern: Pattern::Weekly {
                weekdays: vec![Weekday::Mon, Weekday::Wed, Weekday::Sun],
            },
            end: RepeatEnd::On(date(2027, 3, 1)),
        },
        Repeat {
            interval: 6,
            pattern: Pattern::Monthly(MonthlyRule::DayOfMonth(31)),
            end: RepeatEnd::Never,
        },
        Repeat {
            interval: 1,
            pattern: Pattern::Monthly(MonthlyRule::NthWeekday {
                ordinal: 3,
                weekday: Weekday::Thu,
            }),
            end: RepeatEnd::After(1),
        },
        Repeat {
            interval: 4,
            pattern: Pattern::Yearly { month: 2, day: 29 },
            end: RepeatEnd::On(date(2040, 2, 29)),
        },
    ];

    for repeat in custom {
        assert_eq!(repeat.validate(), Ok(()));
        assert_eq!(repeat.preset(TUESDAY()), RepeatPreset::Custom);
        for all_day in [false, true] {
            assert_eq!(round_trip(&repeat, all_day), repeat, "{repeat:?} {all_day}");
        }
    }
}

#[test]
fn a_rule_that_ends_is_never_a_preset() {
    let ending = Repeat::daily().ending(RepeatEnd::After(5));

    assert_eq!(ending.preset(TUESDAY()), RepeatPreset::Custom);
}

#[test]
fn an_end_date_is_the_last_local_second_for_a_timed_event_and_a_plain_date_for_all_day() {
    let until = Repeat::daily().ending(RepeatEnd::On(date(2026, 12, 31)));

    // 23:59:59 in Jakarta (UTC+7) is 16:59:59 UTC.
    assert_eq!(
        until.to_rrule(false, Jakarta),
        "RRULE:FREQ=DAILY;UNTIL=20261231T165959Z"
    );
    // New York is UTC-5 in December: the same local second is the next UTC day.
    assert_eq!(
        until.to_rrule(false, New_York),
        "RRULE:FREQ=DAILY;UNTIL=20270101T045959Z"
    );
    assert_eq!(
        until.to_rrule(true, Jakarta),
        "RRULE:FREQ=DAILY;UNTIL=20261231"
    );

    // A UTC end reads back as the local date it falls on, also from Google's own spelling.
    let google = Recurrence::parse(
        &lines(&["RRULE:FREQ=DAILY;UNTIL=20261231T165959Z"]),
        anchor(TUESDAY()),
    );
    assert_eq!(
        google.repeat.unwrap().end,
        RepeatEnd::On(date(2026, 12, 31))
    );
    let floating = Recurrence::parse(
        &lines(&["RRULE:FREQ=DAILY;UNTIL=20261231T120000"]),
        anchor(TUESDAY()),
    );
    assert_eq!(
        floating.repeat.unwrap().end,
        RepeatEnd::On(date(2026, 12, 31))
    );
}

#[test]
fn rules_the_sheet_cannot_edit_are_flagged_and_other_lines_are_kept() {
    for rule in [
        "RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "RRULE:FREQ=YEARLY;BYYEARDAY=100",
        "RRULE:FREQ=WEEKLY;BYDAY=2TU",
        "RRULE:FREQ=MONTHLY;BYMONTHDAY=1,15",
        "RRULE:FREQ=DAILY;COUNT=3;UNTIL=20261231",
        "RRULE:FREQ=HOURLY",
        "RRULE:INTERVAL=2",
        "RRULE:FREQ=DAILY;INTERVAL=0",
        "RRULE:FREQ=WEEKLY;WKST=WE",
    ] {
        let parsed = Recurrence::parse(&lines(&[rule]), anchor(TUESDAY()));

        assert!(parsed.unsupported_rule && parsed.repeat.is_none(), "{rule}");
    }
    let two_rules = Recurrence::parse(
        &lines(&["RRULE:FREQ=DAILY", "RRULE:FREQ=WEEKLY"]),
        anchor(TUESDAY()),
    );
    assert!(two_rules.unsupported_rule);

    let with_exceptions = Recurrence::parse(
        &lines(&[
            "RRULE:FREQ=WEEKLY;BYDAY=TU",
            "EXDATE;TZID=Asia/Jakarta:20261020T090000",
            "RDATE:20261101T020000Z",
        ]),
        anchor(TUESDAY()),
    );
    assert_eq!(with_exceptions.repeat, Some(Repeat::weekly_on(TUESDAY())));
    assert!(!with_exceptions.unsupported_rule && !with_exceptions.is_empty());
    assert_eq!(
        with_exceptions.lines_with(&Repeat::daily(), false, Jakarta),
        lines(&[
            "RRULE:FREQ=DAILY",
            "EXDATE;TZID=Asia/Jakarta:20261020T090000",
            "RDATE:20261101T020000Z",
        ]),
        "a new rule keeps the deleted and added occurrences"
    );
    assert!(Recurrence::parse(&[], anchor(TUESDAY())).is_empty());
}

#[test]
fn labels_read_like_the_menu() {
    let start = TUESDAY();
    let label = |repeat: Repeat| repeat.label();

    assert_eq!(label(Repeat::daily()), "Every day");
    assert_eq!(label(Repeat::every_weekday()), "Every weekday");
    assert_eq!(label(Repeat::weekly_on(start)), "Every week on Tue");
    assert_eq!(
        label(Repeat::every_two_weeks_on(start)),
        "Every 2 weeks on Tue"
    );
    assert_eq!(
        label(Repeat::monthly_on_day(start)),
        "Every month on the 13th"
    );
    assert_eq!(
        label(Repeat::monthly_on_nth_weekday(start)),
        "Every month on the 2nd Tue"
    );
    assert_eq!(label(Repeat::yearly_on(start)), "Every year on Oct 13");
    assert_eq!(
        label(Repeat {
            interval: 3,
            pattern: Pattern::Daily,
            end: RepeatEnd::After(10),
        }),
        "Every 3 days, 10 times"
    );
    assert_eq!(
        label(Repeat {
            interval: 1,
            pattern: Pattern::Weekly {
                weekdays: vec![Weekday::Mon, Weekday::Wed, Weekday::Fri],
            },
            end: RepeatEnd::On(date(2026, 12, 31)),
        }),
        "Every week on Mon, Wed, Fri, until Dec 31, 2026"
    );
    assert_eq!(
        label(Repeat::daily().ending(RepeatEnd::After(1))),
        "Every day, 1 time"
    );
    // 11th, 12th and 13th are all "th".
    assert_eq!(
        label(Repeat::monthly_on_day(date(2026, 10, 11))),
        "Every month on the 11th"
    );
    assert_eq!(
        label(Repeat::monthly_on_day(date(2026, 10, 22))),
        "Every month on the 22nd"
    );
}

#[test]
fn invalid_rules_are_refused_with_a_message() {
    let broken = [
        Repeat {
            interval: 0,
            ..Repeat::daily()
        },
        Repeat {
            interval: 100,
            ..Repeat::daily()
        },
        Repeat {
            interval: 1,
            pattern: Pattern::Weekly {
                weekdays: Vec::new(),
            },
            end: RepeatEnd::Never,
        },
        Repeat::new(1, Pattern::Monthly(MonthlyRule::DayOfMonth(32))),
        Repeat::new(
            1,
            Pattern::Monthly(MonthlyRule::NthWeekday {
                ordinal: 5,
                weekday: Weekday::Mon,
            }),
        ),
        Repeat::new(1, Pattern::Yearly { month: 2, day: 30 }),
        Repeat::daily().ending(RepeatEnd::After(0)),
        Repeat::daily().ending(RepeatEnd::After(1000)),
    ];

    for repeat in broken {
        assert!(repeat.validate().is_err(), "{repeat:?}");
    }
}
