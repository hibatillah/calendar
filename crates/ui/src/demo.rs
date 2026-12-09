//! Seed data for `brief-ui --demo`: two accounts and a week of events, so every screen can be
//! looked at without a Google account. Nothing here is read from or written to disk, and the demo
//! service never contacts Google.

use crate::service::snapshot::CalendarView;
use crate::service::{AccountView, Snapshot};
use brief_calendar::{CalendarEvent, monday, resolve_local};
use brief_google::Permissions;
use chrono::{DateTime, Datelike, Duration, Utc};
use chrono_tz::Tz;
use std::collections::HashSet;

pub const ZONE: Tz = Tz::Asia__Jakarta;
pub const WORK: &str = "demo-work";
pub const PERSONAL: &str = "demo-personal";

/// Which account looks broken, to review the "Reconnect Google" banner and states.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Variant {
    #[default]
    Healthy,
    /// The Work account's refresh token was rejected.
    Reconnect,
    /// Configured, but no account is connected yet.
    Empty,
}

fn account(
    account_id: &str,
    email: &str,
    name: &str,
    color_index: usize,
    calendars: &[(&str, &str, bool)],
) -> AccountView {
    AccountView {
        account_id: account_id.into(),
        email: email.into(),
        name: name.into(),
        permissions: Some(Permissions {
            calendar_list: true,
            read_events: true,
            write_events: true,
        }),
        error: None,
        calendars: calendars
            .iter()
            .map(|(id, summary, writable)| CalendarView {
                key: format!("{account_id}/{id}"),
                summary: (*summary).into(),
                color: brief_model::account_color(color_index),
                writable: *writable,
            })
            .collect(),
        color_index,
    }
}

/// Titles the Main and CalMonth boards draw in the work colour; every other event is personal.
const WORK_TITLES: &[&str] = &[
    "Standup",
    "Sprint planning",
    "Retro",
    "Design review",
    "Client call",
    "Product sync",
    "1:1",
    "Code review",
    "Workshop",
    "Team sync",
    "Calendar UI review",
    "Team offsite",
    "Quick sync",
    "Deep work",
    "Weekly report",
];

/// The week of the Main board, Sunday to Saturday, as (day, start minute, end minute, title).
const WEEK: &[(i64, u32, u32, &str)] = &[
    (0, 600, 690, "Brunch"),
    (0, 900, 960, "Reading"),
    (1, 540, 570, "Standup"),
    (1, 600, 690, "Design review"),
    (1, 720, 780, "Lunch with Rina"),
    (2, 600, 690, "Calendar UI review"),
    (2, 630, 720, "Client call"),
    (2, 780, 960, "Deep work"),
    (2, 840, 885, "Quick sync"),
    (3, 540, 570, "Standup"),
    (4, 540, 630, "Code review"),
    (4, 840, 900, "Team sync"),
    (4, 870, 960, "Retro"),
    (5, 420, 480, "Gym"),
    (5, 900, 960, "Weekly report"),
    (6, 540, 720, "Kontrol THT"),
    (6, 600, 660, "Groceries"),
    (3, 0, 0, "Team offsite"),
    (5, 0, 0, "GPT Subs"),
    (6, 1200, 1260, "Bali flight"),
];

/// The other days of the CalMonth board, by day of the month: (day, start minute, title). A start
/// of 0 is an all-day event.
const MONTH: &[(u32, u32, &str)] = &[
    (2, 540, "Standup"),
    (3, 960, "Dentist"),
    (5, 600, "Sprint planning"),
    (5, 900, "Retro"),
    (6, 0, "GPT Subs"),
    (6, 0, "Bali Announcement"),
    (6, 1140, "Family dinner"),
    (8, 720, "Family lunch"),
    (9, 660, "Design review"),
    (10, 540, "Standup"),
    (10, 840, "Client call"),
    (13, 0, "Weekend trip"),
    (14, 480, "Kontrol THT"),
    (16, 600, "Product sync"),
    (16, 900, "1:1"),
    (19, 540, "Code review"),
    (19, 780, "Workshop"),
    (19, 960, "Team sync"),
    (20, 420, "Gym"),
    (21, 1140, "Family dinner"),
    (12, 600, "Reading"),
    (15, 1020, "Groceries"),
    (17, 480, "Gym"),
    (18, 1200, "Dinner with Andi"),
    (7, 600, "Brunch"),
    (4, 540, "Standup"),
];

/// `sunday_first` decides which date the demo week starts on, so the sample week of the design
/// (Sunday to Saturday) always lines up with the week the window shows.
pub fn snapshot_for(variant: Variant, today: chrono::NaiveDate, sunday_first: bool) -> Snapshot {
    if variant == Variant::Empty {
        return Snapshot {
            configured: true,
            zone: Some(ZONE),
            ..Snapshot::default()
        };
    }
    // The first palette colour is the design's sky (the default calendar), the third its orange.
    let personal = account(
        PERSONAL,
        "habib@example.com",
        "Habib",
        0,
        &[
            ("main", "Personal", true),
            ("family", "Family", true),
            ("holidays", "Holidays in Indonesia", false),
        ],
    );
    let mut work = account(
        WORK,
        "habib@work.example.com",
        "Habib Work",
        2,
        &[("main", "Work", true), ("team", "Team events", true)],
    );
    if variant == Variant::Reconnect {
        work.error = Some("Google no longer accepts this sign-in.".into());
    }
    let week = if sunday_first {
        today - Duration::days(today.weekday().num_days_from_sunday() as i64)
    } else {
        monday(today)
    };
    let mut recurring = HashSet::new();
    let mut events = Vec::new();
    // `date` is the local day; `start`/`end` are minutes after midnight, both 0 for all-day.
    let mut add = |title: &str, date: chrono::NaiveDate, start: u32, end: u32| {
        let work_event = WORK_TITLES.contains(&title);
        let (account_id, color_index) = if work_event { (WORK, 2) } else { (PERSONAL, 0) };
        let calendar_key = format!("{account_id}/main");
        let event_id = format!("{calendar_key}/{}", events.len());
        if title == "Standup" {
            recurring.insert(event_id.clone());
        }
        let all_day = start == 0 && end == 0;
        let (start, end) = if all_day {
            (
                resolve_local(date, 0, ZONE).unwrap(),
                resolve_local(date + Duration::days(1), 0, ZONE).unwrap(),
            )
        } else {
            (
                resolve_local(date, start, ZONE).unwrap(),
                resolve_local(date, end, ZONE).unwrap(),
            )
        };
        events.push(CalendarEvent {
            event_id,
            calendar_id: calendar_key,
            title: title.into(),
            start,
            end,
            timezone: ZONE.name().into(),
            all_day,
            description: "Demo event. Nothing is sent to Google.".into(),
            location: String::new(),
            color: brief_model::account_color(color_index),
            revision: 0,
            read_only: false,
        });
    };
    for &(day, start, end, title) in WEEK {
        let offset = if sunday_first { day } else { (day + 6) % 7 };
        add(title, week + Duration::days(offset), start, end);
    }
    // The rest of the month, outside the demo week.
    let in_week = |date: chrono::NaiveDate| date >= week && date < week + Duration::days(7);
    for &(day, start, title) in MONTH {
        let Some(date) = today.with_day(day) else {
            continue;
        };
        if !in_week(date) {
            add(title, date, start, if start == 0 { 0 } else { start + 60 });
        }
    }

    let upcoming = demo_upcoming(&events, today);

    let mut snapshot = Snapshot {
        configured: true,
        zone: Some(ZONE),
        accounts: vec![personal, work],
        events,
        covered: Some((
            Utc::now() - Duration::days(30),
            Utc::now() + Duration::days(180),
        )),
        pending: Vec::new(),
        recurring,
        ..Snapshot::default()
    };
    snapshot.extras.upcoming = upcoming;

    snapshot
}

/// The calendar events panel's lists for the demo: the Personal calendar has the events after
/// today plus a few years of birthdays, Family was read and is empty, Holidays has feed events.
fn demo_upcoming(
    events: &[CalendarEvent],
    today: chrono::NaiveDate,
) -> std::collections::HashMap<String, crate::service::UpcomingEvents> {
    let now = Utc::now();
    let event =
        |calendar: &str, title: &str, date: chrono::NaiveDate, start: u32, end: u32, color: u32| {
            let all_day = start == end;
            let (from, to) = if all_day {
                (
                    resolve_local(date, 0, ZONE).unwrap(),
                    resolve_local(date + Duration::days(1), 0, ZONE).unwrap(),
                )
            } else {
                (
                    resolve_local(date, start, ZONE).unwrap(),
                    resolve_local(date, end, ZONE).unwrap(),
                )
            };
            let calendar_id = format!("{PERSONAL}/{calendar}");

            CalendarEvent {
                event_id: format!("{calendar_id}/{title}-{date}"),
                calendar_id,
                title: title.into(),
                start: from,
                end: to,
                timezone: ZONE.name().into(),
                all_day,
                description: String::new(),
                location: String::new(),
                color,
                revision: 0,
                read_only: date > today + Duration::days(180),
            }
        };
    let violet = brief_model::account_color(3);
    let mut personal: Vec<CalendarEvent> = events
        .iter()
        .filter(|event| event.calendar_id == format!("{PERSONAL}/main") && event.start >= now)
        .cloned()
        .collect();
    let on = |month: u32, day: u32, years: i32| {
        chrono::NaiveDate::from_ymd_opt(today.year() + years, month, day).unwrap()
    };
    personal.extend([
        event("main", "Dunesday", on(12, 16, 0), 0, 0, violet),
        event("main", "Dune 3", on(12, 18, 0), 0, 0, violet),
        event("main", "Birthday", on(5, 6, 1), 0, 0, violet),
        event(
            "main",
            "Beyond Spider-verse",
            on(6, 18, 1),
            1080,
            1110,
            brief_model::account_color(5),
        ),
        event("main", "Birthday", on(5, 6, 2), 0, 0, violet),
    ]);
    personal.sort_by_key(|event| event.start);
    let holidays = vec![
        event(
            "holidays",
            "Christmas Day",
            on(12, 25, 0),
            0,
            0,
            brief_model::account_color(1),
        ),
        event(
            "holidays",
            "New Year's Day",
            on(1, 1, 1),
            0,
            0,
            brief_model::account_color(1),
        ),
    ];
    let list = |events: Vec<CalendarEvent>| crate::service::UpcomingEvents {
        events: events.into(),
        fetched_at: Some(now),
        complete_through: Some(now + Duration::days(180)),
        ..Default::default()
    };

    [
        (format!("{PERSONAL}/main"), list(personal)),
        (format!("{PERSONAL}/family"), list(Vec::new())),
        (format!("{PERSONAL}/holidays"), list(holidays)),
    ]
    .into()
}

/// Events around `now` for the tray flyout in the demo: one running, one next (with a location),
/// later ones today, an all-day event, and some tomorrow; `tomorrow_only` keeps just tomorrow's.
pub fn flyout_events(now: DateTime<Utc>, tomorrow_only: bool) -> Vec<CalendarEvent> {
    let make = |title: &str, start: DateTime<Utc>, minutes: i64, all_day: bool, location: &str| {
        let work = WORK_TITLES.contains(&title);
        let (account_id, color_index) = if work { (WORK, 2) } else { (PERSONAL, 0) };
        CalendarEvent {
            event_id: format!("{account_id}/main/flyout-{title}"),
            calendar_id: format!("{account_id}/main"),
            title: title.into(),
            start,
            end: start + Duration::minutes(minutes),
            timezone: ZONE.name().into(),
            all_day,
            description: String::new(),
            location: location.into(),
            color: brief_model::account_color(color_index),
            revision: 0,
            read_only: false,
        }
    };
    let today = now.with_timezone(&ZONE).date_naive();
    let midnight = |days: i64| resolve_local(today + Duration::days(days), 0, ZONE).unwrap();
    let mut events = vec![
        make("Company offsite", midnight(0), 24 * 60, true, ""),
        make("Design review", now - Duration::minutes(20), 45, false, ""),
        make(
            "Planning sync",
            now + Duration::minutes(25),
            30,
            false,
            "Meeting room 4",
        ),
        make(
            "Lunch with Andi",
            now + Duration::minutes(180),
            60,
            false,
            "",
        ),
        make("Futsal", now + Duration::minutes(420), 90, false, ""),
        make(
            "Gym",
            midnight(1) + Duration::minutes(7 * 60),
            60,
            false,
            "",
        ),
        make(
            "Standup",
            midnight(1) + Duration::minutes(9 * 60 + 30),
            15,
            false,
            "",
        ),
    ];
    if tomorrow_only {
        let tomorrow = midnight(1);
        events.retain(|event| event.start >= tomorrow);
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reconnect_variant_breaks_only_the_work_account() {
        let snapshot = snapshot_for(Variant::Reconnect, Utc::now().date_naive(), false);

        let account = |account_id: &str| {
            snapshot
                .accounts
                .iter()
                .find(|account| account.account_id == account_id)
                .unwrap()
        };
        assert!(account(WORK).needs_reconnect());
        assert!(!account(PERSONAL).needs_reconnect());
    }
}
