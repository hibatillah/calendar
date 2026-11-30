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
use chrono::{DateTime, Duration, Utc};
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

pub fn snapshot(variant: Variant, today: chrono::NaiveDate) -> Snapshot {
    if variant == Variant::Empty {
        return Snapshot {
            configured: true,
            zone: Some(ZONE),
            ..Snapshot::default()
        };
    }
    let mut work = account(
        WORK,
        "habib@work.example.com",
        "Habib Work",
        0,
        &[
            ("main", "Work", true),
            ("planning", "Planning", true),
            ("holidays", "Holidays in Indonesia", false),
        ],
    );
    let mut personal = account(
        PERSONAL,
        "habib@example.com",
        "Habib",
        1,
        &[("main", "Personal", true), ("family", "Family", true)],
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
    let week = monday(today);
    let mut recurring = HashSet::new();
    let mut events = Vec::new();
    let mut add = |account_id: &str,
                   calendar: &str,
                   day: i64,
                   start: u32,
                   end: u32,
                   title: &str,
                   location: &str,
                   repeats: bool| {
        let calendar_key = format!("{account_id}/{calendar}");
        let event_id = format!("{calendar_key}/{}", events.len());
        let color_index = if account_id == WORK { 0 } else { 1 };
        if repeats {
            recurring.insert(event_id.clone());
        }
        events.push(CalendarEvent {
            event_id,
            calendar_id: calendar_key,
            title: title.into(),
            start: resolve_local(week + Duration::days(day), start, ZONE).unwrap(),
            end: resolve_local(week + Duration::days(day), end, ZONE).unwrap(),
            timezone: ZONE.name().into(),
            all_day: false,
            description: "Demo event. Nothing is sent to Google.".into(),
            location: location.into(),
            color: brief_model::account_color(color_index),
            revision: 0,
            read_only: false,
        });
    };
    for day in 0..5 {
        add(
            WORK,
            "main",
            day,
            9 * 60 + 30,
            9 * 60 + 45,
            "Standup",
            "Meet",
            true,
        );
    }
    add(
        WORK,
        "planning",
        0,
        10 * 60,
        11 * 60 + 30,
        "Sprint planning",
        "Room 2",
        false,
    );
    add(
        WORK,
        "main",
        1,
        13 * 60,
        14 * 60,
        "Design review",
        "",
        false,
    );
    add(
        WORK,
        "main",
        1,
        13 * 60 + 30,
        14 * 60 + 30,
        "1:1 with Rina",
        "",
        false,
    );
    add(
        WORK,
        "main",
        2,
        11 * 60,
        12 * 60,
        "Memory budget check",
        "",
        false,
    );
    add(
        WORK,
        "planning",
        3,
        15 * 60,
        16 * 60 + 30,
        "Step 0 review",
        "Meet",
        false,
    );
    add(
        WORK,
        "main",
        4,
        16 * 60,
        17 * 60,
        "Week in review",
        "",
        false,
    );
    add(
        PERSONAL,
        "main",
        0,
        18 * 60 + 30,
        19 * 60 + 30,
        "Gym",
        "",
        true,
    );
    add(
        PERSONAL,
        "family",
        2,
        19 * 60,
        20 * 60 + 30,
        "Dinner with family",
        "Home",
        false,
    );
    add(
        PERSONAL,
        "main",
        3,
        12 * 60,
        13 * 60,
        "Lunch with Andi",
        "Kopi Janji",
        false,
    );
    add(
        PERSONAL,
        "main",
        5,
        16 * 60,
        18 * 60,
        "Futsal",
        "Lapangan Arena",
        false,
    );
    add(
        PERSONAL,
        "family",
        6,
        10 * 60,
        12 * 60,
        "Visit Ibu",
        "",
        false,
    );
    // The next week fills the month view and the week the user pages to.
    for (offset, title) in [
        (7, "Standup"),
        (8, "Roadmap sync"),
        (10, "Retro"),
        (12, "Dentist"),
    ] {
        add(
            if title == "Dentist" { PERSONAL } else { WORK },
            "main",
            offset,
            10 * 60,
            11 * 60,
            title,
            "",
            false,
        );
    }

    Snapshot {
        configured: true,
        zone: Some(ZONE),
        accounts: vec![work, personal],
        events,
        covered: Some((
            Utc::now() - Duration::days(30),
            Utc::now() + Duration::days(180),
        )),
        pending: Vec::new(),
        recurring,
        ..Snapshot::default()
    }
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
        let snapshot = snapshot(Variant::Reconnect, Utc::now().date_naive());

        assert!(snapshot.accounts[0].needs_reconnect());
        assert!(!snapshot.accounts[1].needs_reconnect());
    }
}
