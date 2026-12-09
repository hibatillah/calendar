//! Seed data for `brief-ui --demo`: two accounts, a week of events and an inbox, so every screen
//! can be looked at without a Google account. Nothing here is read from or written to disk, and
//! the demo service never contacts Google. Delete this module when the real mail store lands and
//! screens are reviewed against live data.

use crate::service::snapshot::CalendarView;
use crate::service::{AccountView, Snapshot};
use brief_calendar::{CalendarEvent, monday, resolve_local};
use brief_google::Permissions;
use brief_mail::{Attachment, Block, Folder, MessageBody, MessageSummary, Span};
use brief_model::mail_message_key;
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
    /// Both accounts sync Calendar but neither has granted Gmail: Mail offers "Add Gmail access".
    MailAccess,
}

fn permissions(gmail: bool) -> (Option<Permissions>, bool) {
    (
        Some(Permissions {
            calendar_list: true,
            read_events: true,
            write_events: true,
        }),
        gmail,
    )
}

fn account(
    account_id: &str,
    email: &str,
    name: &str,
    color_index: usize,
    calendars: &[(&str, &str, bool)],
) -> AccountView {
    let (permissions, gmail_modify) = permissions(true);

    AccountView {
        account_id: account_id.into(),
        email: email.into(),
        name: name.into(),
        permissions,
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
        gmail_modify,
        mail_enabled: true,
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
    let mut personal = account(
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
    if variant == Variant::MailAccess {
        for account in [&mut work, &mut personal] {
            account.gmail_modify = false;
            account.mail_enabled = false;
        }
    }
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

struct Row {
    account_id: &'static str,
    from: &'static str,
    address: &'static str,
    subject: &'static str,
    snippet: &'static str,
    minutes_ago: i64,
    unread: bool,
    attachment: bool,
    starred: bool,
    label: &'static str,
    folder: Folder,
}

#[allow(clippy::too_many_arguments)]
const fn row(
    account_id: &'static str,
    from: &'static str,
    address: &'static str,
    subject: &'static str,
    snippet: &'static str,
    minutes_ago: i64,
    flags: u8,
    label: &'static str,
) -> Row {
    Row {
        account_id,
        from,
        address,
        subject,
        snippet,
        minutes_ago,
        unread: flags & 1 != 0,
        attachment: flags & 2 != 0,
        starred: flags & 4 != 0,
        label,
        folder: Folder::Inbox,
    }
}

const UNREAD: u8 = 1;
const ATTACHED: u8 = 2;
const STARRED: u8 = 4;

fn rows() -> Vec<Row> {
    vec![
        row(
            WORK,
            "Rina Putri",
            "rina@work.example.com",
            "Q4 roadmap review",
            "Habib, I added the sync milestones to the doc. Can you check section 3 before Friday?",
            40,
            UNREAD | ATTACHED | STARRED,
            "Planning",
        ),
        row(
            WORK,
            "CI Runner",
            "ci@work.example.com",
            "Build failed on main: windows-msvc",
            "cargo test exited with code 101 in crates/sync after 4m 12s",
            67,
            UNREAD,
            "CI",
        ),
        row(
            PERSONAL,
            "Your bank",
            "no-reply@bank.example.com",
            "Your October e-statement is ready",
            "The statement for your savings account is attached as a PDF.",
            112,
            UNREAD | ATTACHED,
            "",
        ),
        row(
            PERSONAL,
            "Andi Pratama",
            "andi@example.com",
            "Futsal Sabtu jam 4?",
            "Lapangan sudah dibooking, tinggal konfirmasi siapa saja yang ikut.",
            150,
            0,
            "",
        ),
        row(
            PERSONAL,
            "Design Weekly",
            "hello@designweekly.example.com",
            "Issue 212: Native UI that feels instant",
            "This week: list virtualization, font fallback on Windows, and why skeletons lie.",
            60 * 20,
            0,
            "",
        ),
        row(
            WORK,
            "Sari Wulandari",
            "sari@work.example.com",
            "Re: Invoice INV-0931",
            "Thanks, payment is scheduled for Monday. Receipt attached for your records.",
            60 * 22,
            ATTACHED,
            "Finance",
        ),
        row(
            WORK,
            "Calendar",
            "calendar@work.example.com",
            "Invitation: Sprint planning, Mon 09:00",
            "You have been invited by Rina Putri. Join from the meeting link in the event.",
            60 * 52,
            UNREAD,
            "",
        ),
        row(
            PERSONAL,
            "Dimas",
            "dimas@example.com",
            "Foto nikahan sudah diupload",
            "Link folder-nya aku kirim di sini ya, ada sekitar 300 foto.",
            60 * 53,
            0,
            "",
        ),
        row(
            WORK,
            "Cloud billing",
            "billing@cloud.example.com",
            "Your October invoice",
            "Invoice for the period 1 to 31 October is now available in the console.",
            60 * 75,
            ATTACHED,
            "",
        ),
        row(
            PERSONAL,
            "Ibu",
            "ibu@example.com",
            "Jangan lupa makan",
            "Nak, minggu depan pulang ke rumah? Kabari ya.",
            60 * 76,
            UNREAD,
            "",
        ),
        row(
            WORK,
            "Fajar Nugroho",
            "fajar@work.example.com",
            "Re: GPUI TextView test results",
            "41 of 50 rendered fine. Tables with nested colspan still break the layout.",
            60 * 100,
            0,
            "",
        ),
        row(
            PERSONAL,
            "Security alert",
            "security@accounts.example.com",
            "New sign-in on Windows",
            "Your account was signed in to from a new Windows device in Pekanbaru.",
            60 * 101,
            0,
            "",
        ),
        row(
            WORK,
            "Rina Putri",
            "rina@work.example.com",
            "Notes from Thursday sync",
            "Short version: Step 0 review moves to week 3, memory numbers first.",
            60 * 124,
            0,
            "",
        ),
        row(
            PERSONAL,
            "Marketplace",
            "orders@market.example.com",
            "Pesanan kamu sudah dikirim",
            "Paket dengan nomor resi sedang dalam perjalanan ke Pekanbaru.",
            60 * 125,
            0,
            "",
        ),
        row(
            PERSONAL,
            "Rust Indonesia",
            "meetup@rust.example.com",
            "Meetup online: async Rust di Windows",
            "Daftar sekarang, kuota terbatas 100 peserta.",
            60 * 150,
            0,
            "",
        ),
        row(
            WORK,
            "Hendra",
            "hendra@work.example.com",
            "Contract draft v3",
            "Attached the revised draft with the changes from legal highlighted.",
            60 * 170,
            ATTACHED,
            "",
        ),
        row(
            PERSONAL,
            "Domain registrar",
            "support@registrar.example.com",
            "Renewal reminder",
            "Your domain renews in 30 days. No action needed if auto-renew is on.",
            60 * 190,
            0,
            "",
        ),
        row(
            WORK,
            "Rina Putri",
            "rina@work.example.com",
            "Welcome to the team space",
            "Here is where we keep the specs, the PRD and the weekly notes.",
            60 * 220,
            STARRED,
            "",
        ),
    ]
}

pub fn messages(now: DateTime<Utc>) -> Vec<MessageSummary> {
    let mut summaries: Vec<MessageSummary> = rows()
        .into_iter()
        .enumerate()
        .map(|(index, row)| MessageSummary {
            message_key: mail_message_key(row.account_id, &format!("m{index}")),
            account_id: row.account_id.into(),
            thread_id: format!("t{index}"),
            from_name: row.from.into(),
            from_address: row.address.into(),
            subject: row.subject.into(),
            snippet: row.snippet.into(),
            received_at: now - Duration::minutes(row.minutes_ago),
            unread: row.unread,
            starred: row.starred,
            has_attachments: row.attachment,
            labels: if row.label.is_empty() {
                Vec::new()
            } else {
                vec![row.label.into()]
            },
            folder: row.folder,
        })
        .collect();
    // A few messages outside the inbox so the other folders are not empty.
    summaries.push(MessageSummary {
        message_key: mail_message_key(WORK, "sent1"),
        account_id: WORK.into(),
        thread_id: "ts1".into(),
        from_name: "Habib Work".into(),
        from_address: "habib@work.example.com".into(),
        subject: "Step 0 memory numbers".into(),
        snippet: "Here is how I want to report memory for Step 0.".into(),
        received_at: now - Duration::hours(30),
        unread: false,
        starred: false,
        has_attachments: false,
        labels: Vec::new(),
        folder: Folder::Sent,
    });
    summaries.push(MessageSummary {
        message_key: mail_message_key(PERSONAL, "old1"),
        account_id: PERSONAL.into(),
        thread_id: "to1".into(),
        from_name: "Newsletter".into(),
        from_address: "news@example.com".into(),
        subject: "Five tools for keyboard-first people".into(),
        snippet: "A short list of launchers, editors and mail clients built for speed.".into(),
        received_at: now - Duration::days(9),
        unread: false,
        starred: false,
        has_attachments: false,
        labels: Vec::new(),
        folder: Folder::Archive,
    });

    summaries
}

fn text(value: &str) -> Span {
    Span::Text(value.into())
}

/// A body for any demo message: the first one is long and has a link, a blocked image and an
/// attachment; the rest are short.
pub fn body(summary: &MessageSummary) -> MessageBody {
    if summary.subject == "Q4 roadmap review" {
        return MessageBody {
            message_key: summary.message_key.clone(),
            to: "you, Fajar".into(),
            cc: "Fajar Nugroho".into(),
            blocks: vec![
                Block::Paragraph(vec![text("Hi Habib,")]),
                Block::Paragraph(vec![
                    text("I added the sync milestones to the roadmap doc. Can you check section 3 before Friday? The main change is that the "),
                    Span::Bold("Step 0 review".into()),
                    text(" now happens in week 3, and "),
                    Span::Italic("memory numbers come first".into()),
                    text("."),
                ]),
                Block::Paragraph(vec![
                    text("The doc is here: "),
                    Span::Link {
                        text: "Q4 roadmap (shared drive)".into(),
                        destination: "https://docs.example.com/roadmap".into(),
                    },
                    text(". Hover any link to see where it really goes."),
                ]),
                Block::BlockedImage,
                Block::Bullets(vec![
                    "First useful paint".into(),
                    "Window-open idle".into(),
                    "Peak after a heavy HTML email".into(),
                ]),
                Block::Quote("Looks good. One question on the memory target, is 100 MB measured hidden or with the window open?".into()),
                Block::Paragraph(vec![text("Thanks,"), text(" Rina")]),
            ],
            attachments: vec![Attachment {
                name: "q4-roadmap.pdf".into(),
                kind: "PDF".into(),
                size_bytes: 1_800_000,
                downloaded: false,
            }],
        };
    }

    MessageBody {
        message_key: summary.message_key.clone(),
        to: "you".into(),
        cc: String::new(),
        blocks: vec![
            Block::Paragraph(vec![text(&summary.snippet)]),
            Block::Paragraph(vec![text(
                "This is a demo message. Real bodies are fetched on open, with the previous and next one.",
            )]),
        ],
        attachments: if summary.has_attachments {
            vec![Attachment {
                name: "statement-oct.pdf".into(),
                kind: "PDF".into(),
                size_bytes: 2_400_000,
                downloaded: false,
            }]
        } else {
            Vec::new()
        },
    }
}

/// Events around `now` for the tray flyout in the demo: one running, one next (with a location),
/// later ones today, an all-day event, and some tomorrow.
pub fn flyout_events(now: DateTime<Utc>) -> Vec<CalendarEvent> {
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
    vec![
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
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_inbox_spans_both_accounts_and_has_unread_mail() {
        let messages = messages(Utc::now());

        assert!(messages.iter().any(|message| message.account_id == WORK));
        assert!(
            messages
                .iter()
                .any(|message| message.account_id == PERSONAL)
        );
        assert!(messages.iter().any(|message| message.unread));
    }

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
