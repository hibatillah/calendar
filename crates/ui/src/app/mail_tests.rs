//! The Mail screens against a Gmail-shaped snapshot. The handle is disconnected, so nothing reaches
//! Google: snapshots and mail events are fed through the model the way the sync thread would.

use super::*;
use crate::mail::BodyState;
use crate::service::{
    AccountView, MailAccountState, MailEvent, Update,
    mail::{MailAccountStatus, MailSnapshot, SendOutcome},
};
use brief_google::Permissions;
use brief_mail::{Block, Folder, MessageBody, MessageSummary, Span};
use brief_sync::{SendError, SendReceipt};
use core::prelude::v1::test;

const ACCOUNT: &str = "account";

fn message(id: &str, unread: bool) -> MessageSummary {
    MessageSummary {
        message_key: brief_model::mail_message_key(ACCOUNT, id),
        account_id: ACCOUNT.into(),
        thread_id: format!("thread-{id}"),
        from_name: "Ada".into(),
        from_address: "ada@example.com".into(),
        subject: format!("Subject {id}"),
        snippet: "Hello".into(),
        received_at: Utc::now() - Duration::minutes(5),
        unread,
        starred: false,
        has_attachments: false,
        labels: Vec::new(),
        folder: Folder::Inbox,
    }
}

fn body(id: &str) -> MessageBody {
    MessageBody {
        message_key: brief_model::mail_message_key(ACCOUNT, id),
        to: "me@example.com".into(),
        cc: String::new(),
        blocks: vec![Block::Paragraph(vec![Span::Text("Body text".into())])],
        attachments: Vec::new(),
    }
}

fn snapshot(state: MailAccountState, gmail: bool, messages: Vec<MessageSummary>) -> Snapshot {
    Snapshot {
        configured: true,
        accounts: vec![AccountView {
            account_id: ACCOUNT.into(),
            email: "me@example.com".into(),
            name: "Me".into(),
            permissions: Some(Permissions {
                calendar_list: true,
                read_events: true,
                write_events: true,
            }),
            gmail_modify: gmail,
            mail_enabled: gmail,
            ..Default::default()
        }],
        mail: MailSnapshot {
            accounts: vec![MailAccountStatus {
                account_id: ACCOUNT.into(),
                state,
                last_synced: gmail.then(Utc::now),
            }],
            messages,
        },
        ..Snapshot::default()
    }
}

fn world(context: &mut TestAppContext) -> (Entity<Model>, Entity<Shell>, &mut VisualTestContext) {
    context.update(gpui_kit::init);
    let model = context.new(|_| Model::default());
    let feed = model.clone();
    let (app, context) = context.add_window_view(|window, context| {
        Shell::new(
            window,
            context,
            false,
            model,
            Handle::disconnected(),
            Preferences::default(),
        )
    });

    (feed, app, context)
}

fn send(model: &Entity<Model>, context: &mut VisualTestContext, update: Update) {
    model.update(context, |model, context| {
        model.apply(update);
        context.notify();
    });
}

fn mail_event(model: &Entity<Model>, context: &mut VisualTestContext, event: MailEvent) {
    send(model, context, Update::Mail(event));
}

fn draw(app: &Entity<Shell>, context: &mut VisualTestContext, width: f32, height: f32) {
    context.draw(
        point(px(0.0), px(0.0)),
        size(px(width), px(height)),
        |_, _| app.clone().into_any_element(),
    );
}

#[gpui::test]
fn gmail_messages_replace_the_empty_source_and_an_open_message_loads_its_body(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true), message("b", false)],
        )),
    );
    let key = brief_model::mail_message_key(ACCOUNT, "a");
    app.update(context, |app, _| {
        app.module = Module::Mail;
        assert_eq!(app.mail.visible("").len(), 2);
        app.mail.select(&key, true);
        // Gmail has no write path for "read" yet, so opening must not hide the unread mark.
        assert!(app.mail.selected_message().unwrap().unread);
        assert_eq!(app.mail.body, Some(BodyState::Loading));
    });

    mail_event(
        &feed,
        context,
        MailEvent::Body {
            message_key: key.clone(),
            result: Ok(Some(body("a"))),
        },
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.mail.ready_body(), Some(&body("a")));
    });
    draw(&app, context, 960.0, 600.0);

    mail_event(
        &feed,
        context,
        MailEvent::Body {
            message_key: key,
            result: Ok(None),
        },
    );
    // An earlier answer is kept, so a later "gone" answer for the same key does not hide it.
    app.read_with(context, |app, _| assert!(app.mail.ready_body().is_some()));

    let other = brief_model::mail_message_key(ACCOUNT, "b");
    app.update(context, |app, _| app.mail.select(&other, false));
    mail_event(
        &feed,
        context,
        MailEvent::Body {
            message_key: other,
            result: Err("offline".into()),
        },
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.mail.body, Some(BodyState::Failed("offline".into())));
    });
    draw(&app, context, 960.0, 600.0);
}

#[gpui::test]
fn archive_trash_unread_and_star_do_not_change_gmail_mail_in_memory(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true)],
        )),
    );
    let key = brief_model::mail_message_key(ACCOUNT, "a");
    app.update(context, |app, context| {
        app.module = Module::Mail;
        app.mail.select(&key, false);
        app.mail_archive(context);
        app.mail_trash(context);
        app.mail_toggle_star(context);
        let message = app.mail.selected_message().unwrap();
        assert_eq!(message.folder, Folder::Inbox);
        assert!(message.unread && !message.starred);
    });

    // A snapshot replaces the list; nothing local is left to revert.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true)],
        )),
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.mail.visible("").len(), 1);
        assert_eq!(app.mail.selected.as_deref(), Some(key.as_str()));
    });
}

#[gpui::test]
fn account_states_decide_between_the_list_the_grant_button_and_the_reconnect_banner(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = world(context);
    for (state, gmail, active, reconnect) in [
        (MailAccountState::NotGranted, false, false, false),
        (MailAccountState::Ready, true, true, false),
        (MailAccountState::NeedsReconnect, true, true, true),
        (
            MailAccountState::Failed("offline".into()),
            true,
            true,
            false,
        ),
    ] {
        send(
            &feed,
            context,
            Update::Snapshot(snapshot(state.clone(), gmail, vec![message("a", true)])),
        );
        app.update(context, |app, _| {
            app.module = Module::Mail;
            let account = app.mail.account(ACCOUNT).unwrap();
            assert_eq!(account.active, active, "{state:?}");
            assert_eq!(account.needs_reconnect, reconnect, "{state:?}");
            assert_eq!(account.state, state);
        });
        draw(&app, context, 960.0, 600.0);
    }
}

#[gpui::test]
fn a_clicked_toast_opens_its_message_once_the_cache_lists_it(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    let key = brief_model::mail_message_key(ACCOUNT, "late");
    app.update_in(context, |app, window, context| {
        app.launch(
            &Launch {
                mail_message: Some(key.clone()),
                ..Launch::default()
            },
            window,
            context,
        );
    });
    app.read_with(context, |app, _| {
        assert_eq!(app.module, Module::Mail);
        assert_eq!(app.mail.selected, None);
    });

    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("late", true)],
        )),
    );
    app.read_with(context, |app, _| {
        assert_eq!(app.mail.selected.as_deref(), Some(key.as_str()));
        assert_eq!(app.mail.pending_open, None);
    });
}

fn compose_world(
    context: &mut TestAppContext,
) -> (Entity<Model>, Entity<Shell>, &mut VisualTestContext) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true)],
        )),
    );
    app.update_in(context, |app, window, context| {
        app.module = Module::Mail;
        app.open_compose(None, window, context);
        let compose = app.mail.compose.as_ref().unwrap();
        compose.to.update(context, |state, context| {
            state.set_value("friend@example.com", window, context)
        });
        compose.subject.update(context, |state, context| {
            state.set_value("Hello", window, context)
        });
    });

    (feed, app, context)
}

fn in_flight(app: &Entity<Shell>, context: &mut VisualTestContext) -> Option<String> {
    app.read_with(context, |app, _| {
        app.mail
            .compose
            .as_ref()
            .and_then(|compose| compose.in_flight.clone())
    })
}

#[gpui::test]
fn an_unknown_send_stays_in_the_form_and_the_next_send_is_a_new_attempt(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = compose_world(context);
    app.update(context, |app, context| app.compose_send(context));
    let first = in_flight(&app, context).expect("a send is in flight");
    // A second click while one is in flight does nothing.
    app.update(context, |app, context| app.compose_send(context));
    assert_eq!(in_flight(&app, context).as_deref(), Some(first.as_str()));

    mail_event(
        &feed,
        context,
        MailEvent::Sent(SendOutcome {
            operation_id: first.clone(),
            outcome: Err(SendError::Unknown),
        }),
    );
    app.read_with(context, |app, _| {
        let compose = app.mail.compose.as_ref().expect("the form stays open");
        assert!(compose.in_flight.is_none() && compose.unknown_send);
        assert!(compose.notice.as_deref().unwrap().contains("Check Sent"));
    });

    app.update(context, |app, context| app.compose_send(context));
    let second = in_flight(&app, context).expect("a new attempt is in flight");
    assert_ne!(
        first, second,
        "an unknown send is never retried with its id"
    );

    mail_event(
        &feed,
        context,
        MailEvent::Sent(SendOutcome {
            operation_id: second,
            outcome: Ok(SendReceipt {
                message_key: brief_model::mail_message_key(ACCOUNT, "sent"),
                thread_id: "thread".into(),
            }),
        }),
    );
    app.read_with(context, |app, _| {
        assert!(app.mail.compose.is_none());
        assert!(
            app.mail
                .notice
                .as_deref()
                .unwrap()
                .starts_with("Message sent")
        );
    });
}

#[gpui::test]
fn a_failed_send_keeps_the_text_and_says_why_and_a_late_answer_is_not_lost(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = compose_world(context);
    app.update(context, |app, context| app.compose_send(context));
    let operation_id = in_flight(&app, context).unwrap();
    mail_event(
        &feed,
        context,
        MailEvent::Sent(SendOutcome {
            operation_id,
            outcome: Err(SendError::Invalid(brief_mail::ComposeError::InvalidAddress)),
        }),
    );
    app.read_with(context, |app, _| {
        let compose = app.mail.compose.as_ref().unwrap();
        assert!(!compose.unknown_send);
        assert_eq!(
            compose.notice.as_deref(),
            Some("One of the addresses is not valid.")
        );
    });

    // The form was closed before the answer came: the answer still reaches the user.
    app.update(context, |app, context| app.compose_send(context));
    let operation_id = in_flight(&app, context).unwrap();
    app.update(context, |app, _| app.mail.compose = None);
    mail_event(
        &feed,
        context,
        MailEvent::Sent(SendOutcome {
            operation_id,
            outcome: Err(SendError::Unknown),
        }),
    );
    app.read_with(context, |app, _| {
        assert!(app.mail.notice.as_deref().unwrap().contains("Check Sent"));
    });
}

#[gpui::test]
fn sending_is_switched_off_in_this_build_and_the_buttons_stay_disabled(
    context: &mut TestAppContext,
) {
    const { assert!(!super::settings::SENDING_ENABLED) };
    let (_, app, context) = compose_world(context);
    draw(&app, context, 960.0, 600.0);
    app.read_with(context, |app, _| {
        assert!(app.mail.compose.is_some());
    });
}

#[gpui::test]
fn demo_mail_keeps_local_actions_and_demo_never_sends(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    let today = Utc::now().with_timezone(&crate::demo::ZONE).date_naive();
    send(
        &feed,
        context,
        Update::Snapshot(crate::demo::snapshot_for(
            crate::demo::Variant::Healthy,
            today,
            false,
        )),
    );
    app.update_in(context, |app, window, context| {
        app.launch(
            &Launch {
                demo: true,
                module: Module::Mail,
                ..Launch::default()
            },
            window,
            context,
        );
        let newest = app.mail.visible("")[0].message_key.clone();
        app.mail.select(&newest, true);
        assert!(!app.mail.selected_message().unwrap().unread);
        assert!(matches!(app.mail.body, Some(BodyState::Ready(_))));
        app.mail_archive(context);
        assert!(app.mail.selected.as_ref() != Some(&newest));
    });
}

#[gpui::test]
fn settings_pages_that_describe_mail_and_the_tray_draw_at_the_minimum_size(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(MailAccountState::NotGranted, false, Vec::new())),
    );
    for page in [
        "notifications",
        "tray",
        "mail",
        "privacy",
        "account:account",
    ] {
        app.update_in(context, |app, window, context| {
            app.open_settings(page, window, context)
        });
        draw(&app, context, 960.0, 600.0);
    }
}

fn typed(app: &Entity<Shell>, context: &mut VisualTestContext, text: &str) {
    app.update_in(context, |app, window, context| {
        let compose = app.mail.compose.as_ref().unwrap();
        compose.body.update(context, |state, context| {
            state.set_value(text, window, context)
        });
    });
}

#[gpui::test]
fn escape_closes_one_layer_and_never_drops_a_typed_draft_unasked(context: &mut TestAppContext) {
    let (feed, app, context) = compose_world(context);
    typed(&app, context, "important text");
    draw(&app, context, 960.0, 600.0);

    // Settings is above the draft: the first Escape closes only Settings.
    app.update_in(context, |app, window, context| {
        app.settings_open = true;
        app.escape_topmost(window, context);
        assert!(!app.settings_open && app.mail.composing());
    });

    // The first Escape on a draft with text asks; the second discards.
    app.update_in(context, |app, window, context| {
        app.escape_topmost(window, context);
        assert!(app.mail.composing());
        assert!(app.mail.compose.as_ref().unwrap().confirm_discard);
        app.escape_topmost(window, context);
        assert!(!app.mail.composing());
    });

    // An empty form closes at once; then the search text goes before the open message.
    app.update_in(context, |app, window, context| {
        app.open_compose(None, window, context);
        app.escape_topmost(window, context);
        assert!(!app.mail.composing());
        let key = brief_model::mail_message_key(ACCOUNT, "a");
        app.mail.select(&key, false);
        app.mail.search.update(context, |state, context| {
            state.set_value("abc", window, context)
        });
        app.escape_topmost(window, context);
        assert_eq!(app.mail.search.read(context).value().to_string(), "");
        assert!(app.mail.selected.is_some());
        app.escape_topmost(window, context);
        assert!(app.mail.selected.is_none());
    });
    drop(feed);
}

#[gpui::test]
fn compose_explains_instead_of_doing_nothing_and_a_reply_never_changes_the_sender(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = world(context);
    // No account can send yet.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(MailAccountState::NotGranted, false, Vec::new())),
    );
    app.update_in(context, |app, window, context| {
        app.module = Module::Mail;
        app.open_compose(None, window, context);
        assert!(!app.mail.composing());
        assert!(
            app.mail
                .notice
                .as_deref()
                .unwrap()
                .contains("No account can send")
        );
    });

    // A reply to a message of an account that needs reconnect is refused, not re-addressed.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::NeedsReconnect,
            true,
            vec![message("a", true)],
        )),
    );
    let key = brief_model::mail_message_key(ACCOUNT, "a");
    app.update_in(context, |app, window, context| {
        app.mail.select(&key, false);
        app.compose_reply(false, window, context);
        assert!(!app.mail.composing());
        assert!(
            app.mail
                .notice
                .as_deref()
                .unwrap()
                .contains("Reconnect me@example.com")
        );
    });
}

#[gpui::test]
fn reply_all_waits_for_the_body_so_the_cc_list_is_never_dropped(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true)],
        )),
    );
    let key = brief_model::mail_message_key(ACCOUNT, "a");
    app.update_in(context, |app, window, context| {
        app.module = Module::Mail;
        app.mail.select(&key, false);
        // Body still loading.
        app.compose_reply(true, window, context);
        assert!(!app.mail.composing());
        assert!(
            app.mail
                .notice
                .as_deref()
                .unwrap()
                .contains("still loading")
        );
        app.compose_forward(window, context);
        assert!(!app.mail.composing());
    });
    let mut with_cc = body("a");
    with_cc.cc = "x@example.com, y@example.com".into();
    mail_event(
        &feed,
        context,
        MailEvent::Body {
            message_key: key,
            result: Ok(Some(with_cc)),
        },
    );
    app.update_in(context, |app, window, context| {
        app.compose_reply(true, window, context);
        let draft = app.mail.draft(context).unwrap();
        assert_eq!(draft.cc, ["x@example.com", "y@example.com"]);
    });
}

#[gpui::test]
fn a_toast_request_for_a_message_that_never_appears_is_given_up(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    app.update(context, |app, _| {
        app.mail.pending_open = Some(brief_model::mail_message_key(ACCOUNT, "gone"));
    });
    // Synced accounts without that message: the request ends.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true)],
        )),
    );
    app.read_with(context, |app, _| assert_eq!(app.mail.pending_open, None));

    // Opening another message first also ends it.
    app.update(context, |app, _| {
        app.mail.pending_open = Some(brief_model::mail_message_key(ACCOUNT, "later"));
        app.mail
            .select(&brief_model::mail_message_key(ACCOUNT, "a"), false);
        assert_eq!(app.mail.pending_open, None);
    });
}

#[gpui::test]
fn the_setup_guide_round_trip_keeps_what_was_typed(context: &mut TestAppContext) {
    let (_, app, context) = world(context);
    app.update_in(context, |app, window, context| {
        // Already on the Google page: no reload from disk happens.
        app.settings_open = true;
        app.settings_section = "google".into();
        app.client_form.client_id.update(context, |state, context| {
            state.set_value("typed.apps.googleusercontent.com", window, context)
        });
        app.select_settings_section("google-guide", window, context);
        app.select_settings_section("google", window, context);
        assert_eq!(
            app.client_form.client_id.read(context).value().to_string(),
            "typed.apps.googleusercontent.com"
        );
    });
}

#[gpui::test]
fn the_tray_flyout_draws_calendar_only_while_mail_is_frozen(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let model = context.new(|_| Model::default());
    let feed = model.clone();
    let (app, context) = context.add_window_view(|window, context| {
        Shell::new(
            window,
            context,
            true,
            model,
            Handle::disconnected(),
            Preferences::default(),
        )
    });
    let today = Utc::now().with_timezone(&crate::demo::ZONE).date_naive();
    send(
        &feed,
        context,
        Update::Snapshot(crate::demo::snapshot_for(
            crate::demo::Variant::Healthy,
            today,
            false,
        )),
    );
    app.update(context, |app, _| {
        app.use_demo_mail();
        assert!(app.agenda_only);
    });
    // The flyout size: 300 wide, scrolls inside when the content is taller.
    draw(&app, context, 300.0, 620.0);
    // Calendar only: the surface is exactly its content, shorter than the window (which
    // `fit_flyout` shrinks to it), and nothing of Mail is listed.
    let surface = context
        .debug_bounds("agenda-surface")
        .expect("flyout surface");
    assert!(surface.size.height < px(620.0), "{:?}", surface.size);
    assert!(context.debug_bounds("agenda-mail-demo").is_none());
    draw(&app, context, 300.0, 400.0);

    // Without Gmail the mail part says so instead of staying empty.
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(MailAccountState::NotGranted, false, Vec::new())),
    );
    draw(&app, context, 300.0, 620.0);
}

#[gpui::test]
fn the_twelve_hour_clock_draws_in_the_week_view_and_the_event_popover(
    context: &mut TestAppContext,
) {
    let (_, app, context) = world(context);
    app.update(context, |app, _| {
        app.preferences.clock = super::preferences::ClockFormat::Hours12;
        app.selected = Some(super::tests::event_at(app, app.date, 14 * 60 + 30));
    });
    draw(&app, context, 960.0, 600.0);
    app.update(context, |app, _| {
        app.selected = None;
        app.preferences.clock = super::preferences::ClockFormat::Hours24;
    });
    draw(&app, context, 960.0, 600.0);
}

#[gpui::test]
fn unread_filter_and_position_follow_the_visible_list(context: &mut TestAppContext) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true), message("b", false)],
        )),
    );
    let key = brief_model::mail_message_key(ACCOUNT, "b");
    app.update(context, |app, _| {
        app.module = Module::Mail;
        assert_eq!(app.mail.position(""), (None, 2));
        app.mail.select(&key, false);
        assert_eq!(app.mail.position("").1, 2);
        assert!(app.mail.position("").0.is_some());
        app.mail.unread_only = true;
        assert_eq!(app.mail.visible("").len(), 1);
    });
}

fn ready_inbox(
    context: &mut TestAppContext,
) -> (Entity<Model>, Entity<Shell>, &mut VisualTestContext) {
    let (feed, app, context) = world(context);
    send(
        &feed,
        context,
        Update::Snapshot(snapshot(
            MailAccountState::Ready,
            true,
            vec![message("a", true), message("b", false)],
        )),
    );
    app.update(context, |app, _| {
        app.demo = true; // never writes preferences.json
        app.module = Module::Mail;
    });

    (feed, app, context)
}

#[gpui::test]
fn search_draws_its_field_in_the_three_pane_layout_and_keeps_letters_as_text(
    context: &mut TestAppContext,
) {
    let (_, app, context) = ready_inbox(context);
    app.update_in(context, |app, window, context| {
        app.preferences.mail_layout = super::preferences::MailLayout::ThreePane;
        app.open_search(window, context);
    });
    draw(&app, context, 1050.0, 680.0);
    assert!(
        context.debug_bounds("mail-search-bar").is_some(),
        "an open search must be visible"
    );
    // The letters typed into the search are text, never the n (compose) or j/k commands.
    context.simulate_keystrokes("n");
    app.read_with(context, |app, _| assert!(!app.mail.composing()));
}

#[gpui::test]
fn a_long_title_truncates_before_the_reader_actions_and_window_controls(
    context: &mut TestAppContext,
) {
    let (feed, app, context) = world(context);
    let mut long = snapshot(
        MailAccountState::Ready,
        true,
        vec![message("a", true), message("b", false)],
    );
    long.accounts[0].email =
        "a.very.long.mailbox.name.that.never.fits@a-very-long-domain-name.example.com".into();
    send(&feed, context, Update::Snapshot(long));
    app.update(context, |app, _| {
        app.module = Module::Mail;
        app.preferences.mail_layout = super::preferences::MailLayout::ThreePane;
        app.mail.scope = brief_mail::Scope::Inbox {
            account_id: ACCOUNT.into(),
        };
        app.mail
            .select(&brief_model::mail_message_key(ACCOUNT, "a"), false);
    });
    draw(&app, context, 960.0, 600.0);
    let title = context.debug_bounds("header-title").expect("title");
    let controls = context.debug_bounds("window-controls").expect("controls");
    assert!(
        title.right() <= controls.left(),
        "title {title:?} reaches the window controls {controls:?}"
    );
}

#[gpui::test]
fn a_second_press_on_the_more_button_closes_its_menu(context: &mut TestAppContext) {
    let (_, app, context) = ready_inbox(context);
    app.update(context, |app, _| {
        app.preferences.mail_layout = super::preferences::MailLayout::Focused;
        app.mail
            .select(&brief_model::mail_message_key(ACCOUNT, "a"), false);
        app.mail.more_open = true;
    });
    draw(&app, context, 1050.0, 680.0);
    let button = context.debug_bounds("mail-more").expect("More button");
    context.simulate_click(button.center(), Modifiers::default());
    app.read_with(context, |app, _| {
        assert!(!app.mail.more_open, "the press must not reopen the menu");
    });
}

#[gpui::test]
fn compose_ignores_module_shortcuts_clears_the_header_band_and_escape_closes_it(
    context: &mut TestAppContext,
) {
    let (_, app, context) = compose_world(context);
    app.update(context, |app, _| app.demo = true);
    draw(&app, context, 960.0, 600.0);
    let dialog = context.debug_bounds("compose-dialog").expect("dialog");
    assert!(f32::from(dialog.top()) >= crate::theme::HEADER_HEIGHT);
    assert!(
        context.debug_bounds("window-controls").is_some(),
        "the window controls are drawn above the scrim"
    );
    context.simulate_keystrokes("ctrl-1");
    context.simulate_keystrokes("ctrl-k");
    app.read_with(context, |app, _| {
        assert_eq!(app.module, Module::Mail);
        assert!(app.mail.composing() && !app.mail.search_open);
    });
    context.simulate_keystrokes("escape escape");
    app.read_with(context, |app, _| assert!(!app.mail.composing()));
}

/// The window opens at the height computed from the data alone; the drawn surface must be exactly
/// that tall (the part of a window the surface does not cover is what showed as a white block).
#[gpui::test]
fn the_flyout_height_estimate_equals_the_drawn_surface(context: &mut TestAppContext) {
    context.update(gpui_kit::init);
    let model = context.new(|_| Model::default());
    let feed = model.clone();
    let preferences = Preferences::default();
    let shown = Preferences::default();
    let (app, context) = context.add_window_view(|window, context| {
        Shell::new(window, context, true, model, Handle::disconnected(), shown)
    });
    let mut snapshot = crate::demo::snapshot_for(
        crate::demo::Variant::Healthy,
        Utc::now().with_timezone(&crate::demo::ZONE).date_naive(),
        false,
    );
    snapshot
        .events
        .extend(crate::demo::flyout_events(Utc::now()));

    for (label, update) in [
        (
            "empty",
            Update::Snapshot(crate::demo::snapshot_for(
                crate::demo::Variant::Empty,
                Utc::now().date_naive(),
                false,
            )),
        ),
        ("busy", Update::Snapshot(snapshot)),
    ] {
        send(&feed, context, update);
        let estimate = feed.read_with(context, |model, _| {
            crate::app::flyout_height_for(model, &preferences)
        });
        draw(&app, context, 300.0, 620.0);
        let surface = context
            .debug_bounds("agenda-surface")
            .expect("flyout surface");
        assert_eq!(f32::from(surface.size.height), estimate, "{label}");
    }
}
