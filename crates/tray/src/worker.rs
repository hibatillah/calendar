//! The tray's one background thread: polls Calendar and Gmail while the window is closed,
//! refreshes what the menu shows and fires event-reminder toasts at their time.
//!
//! It blocks on a channel with a timeout equal to the time until the next poll or the next
//! reminder, so there is no timer and no busy loop. `brief-sync`'s scheduler cannot wake for a
//! reminder, so this loop applies the same rules itself: a poll every five minutes, a trigger
//! within five seconds of a finished sync is skipped, and nothing polls while the window is open
//! (it syncs by itself then and this process only re-reads the cache).

use crate::{
    SharedSummary, launch_ui,
    preferences::TrayPreferences,
    reminders::{ShownReminders, due_reminders, next_reminder_at, remindable_events},
    summary::{Summary, summarize},
    toast::{self, NewMessage},
};
use brief_google::{Google, gmail_granted};
use brief_platform::{
    instance::{self, UI_INSTANCE},
    paths::data_directory,
    vault::{GOOGLE_SERVICE, Vault},
};
use brief_sync::{Store, Syncer, google_config, scheduler::Message};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use std::{
    sync::mpsc,
    time::{Duration as StdDuration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP},
};

/// How far ahead the "Next" item and the reminders look into the cache.
const LOOKAHEAD: Duration = Duration::days(14);
/// The longest reminder lead (28 days), so an event that starts beyond `LOOKAHEAD` but whose
/// reminder is due now is still queried.
const MAX_LEAD: Duration = Duration::minutes(brief_model::MAX_REMINDER_MINUTES as i64);
/// Poll interval while only the tray runs.
const IDLE_POLL: StdDuration = StdDuration::from_secs(300);
/// A trigger this soon after a finished sync is skipped.
const MIN_GAP: StdDuration = StdDuration::from_secs(5);
/// A reminder wake never sleeps less than this, so a clock quirk cannot spin the thread.
const SHORTEST_SLEEP: StdDuration = StdDuration::from_secs(1);

/// The time of the last sync in which an account succeeded, recorded by whichever process synced.
/// A run in which every account failed leaves it as it was.
fn last_successful_sync(store: &Store) -> Option<DateTime<Utc>> {
    store.last_successful_sync().ok().flatten()
}

/// The UI process syncs while it is open; polling too would double the requests.
pub fn should_poll(ui_running: bool, configured: bool) -> bool {
    configured && !ui_running
}

/// Time until the next poll is due; zero when nothing has synced yet or the poll is overdue.
fn poll_remaining(last_synced: Option<Instant>, now: Instant) -> StdDuration {
    last_synced.map_or(StdDuration::ZERO, |finished| {
        (finished + IDLE_POLL).saturating_duration_since(now)
    })
}

/// How long to block: until the poll or, if sooner, the next reminder.
fn sleep_for(poll: StdDuration, reminder: Option<StdDuration>) -> StdDuration {
    match reminder {
        Some(reminder) => poll.min(reminder.max(SHORTEST_SLEEP)),
        None => poll,
    }
}

fn trigger_is_useful(last_synced: Option<Instant>, now: Instant) -> bool {
    last_synced.is_none_or(|finished| now.saturating_duration_since(finished) >= MIN_GAP)
}

pub fn run(messages: &mpsc::Receiver<Message>, summary: &SharedSummary, main_thread: u32) {
    let Some(directory) = data_directory() else {
        return stopped(summary, main_thread, "no data folder");
    };
    let mut store = match Store::open(&directory) {
        Ok(store) => store,
        Err(error) => {
            tracing::error!(action = "tray_cache_unavailable", %error);
            return stopped(summary, main_thread, "cache unavailable");
        }
    };
    let vault = Vault::new(GOOGLE_SERVICE);
    let mut syncer = google_config().map(|config| Syncer::new(Google::new(config)));
    let shown_path = directory.join("reminders-shown.json");
    let mut shown = ShownReminders::load(&shown_path);
    let mut last_poll: Option<Instant> = None;
    let mut due = true;
    let mut preferences = TrayPreferences::default();
    let mut calendar_preferences = brief_model::CalendarPreferences::default();

    loop {
        // A file that cannot be read right now (the UI is replacing it) keeps the last values.
        preferences = TrayPreferences::load().unwrap_or(preferences);
        calendar_preferences =
            brief_platform::calendar_preferences::load().unwrap_or(calendar_preferences);
        if due {
            if should_poll(instance::is_running(UI_INSTANCE), syncer.is_some())
                && let Some(syncer) = syncer.as_mut()
            {
                poll(syncer, &mut store, &vault, &preferences);
            }
            last_poll = Some(Instant::now());
        }

        // Also runs while the UI is open, because the UI's sync changed the cache.
        let now = Utc::now();
        let next_reminder = match store.events_between(now, now + LOOKAHEAD + MAX_LEAD) {
            Ok(events) => {
                // The zone recorded by whichever process synced last, so the tray and the window agree.
                let zone = store.zone().ok().flatten().unwrap_or(Tz::UTC);
                *summary.lock().unwrap() =
                    summarize(&events, now, last_successful_sync(&store), &zone);
                // SAFETY: posts a plain thread message; a closed queue only makes it fail.
                let _ = unsafe { PostThreadMessageW(main_thread, WM_APP, WPARAM(0), LPARAM(0)) };

                let mut changed = shown.prune(now);
                // No connected account left: nothing of the old reminders is worth keeping.
                if store.accounts().is_ok_and(|accounts| accounts.is_empty()) {
                    changed |= shown.clear();
                }
                let reminder_events = remindable_events(&events, &calendar_preferences);
                let defaults = store.default_reminders().unwrap_or_default();
                if preferences.reminders {
                    for reminder in due_reminders(&reminder_events, &defaults, now, &shown) {
                        // Only a toast Windows accepted counts as shown; a refused one is tried
                        // again at the next wake while the reminder is still due.
                        if toast::show(&toast::reminder_toast(&reminder, &zone), launch_ui) {
                            tracing::info!(action = "reminder_shown");
                            shown.insert(&reminder);
                            changed = true;
                        }
                    }
                }
                if changed && let Err(error) = shown.save(&shown_path) {
                    tracing::warn!(action = "reminders_state_not_saved", %error);
                }

                preferences
                    .reminders
                    .then(|| next_reminder_at(&reminder_events, &defaults, now, &shown))
                    .flatten()
            }
            Err(error) => {
                tracing::warn!(action = "tray_cache_read_failed", %error);
                None
            }
        };

        let until_reminder = next_reminder.map(|at| (at - Utc::now()).to_std().unwrap_or_default());
        let wait = sleep_for(poll_remaining(last_poll, Instant::now()), until_reminder);
        due = match messages.recv_timeout(wait) {
            Ok(Message::SyncNow) => trigger_is_useful(last_poll, Instant::now()),
            Ok(Message::Run) => true,
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                poll_remaining(last_poll, Instant::now()).is_zero()
            }
        };
    }
}

/// The worker cannot run: say so in the menu and the tooltip instead of looking healthy.
fn stopped(summary: &SharedSummary, main_thread: u32, reason: &str) {
    *summary.lock().unwrap() = Summary {
        next_item: format!("Brief is not syncing: {reason}"),
        tooltip: format!("Brief\nNot syncing: {reason}"),
        last_synced_item: "Sync stopped".into(),
    };
    // SAFETY: posts a plain thread message; a closed queue only makes it fail.
    let _ = unsafe { PostThreadMessageW(main_thread, WM_APP, WPARAM(0), LPARAM(0)) };
}

/// Calendar, then Gmail, then the toasts for new Inbox mail.
fn poll(syncer: &mut Syncer, store: &mut Store, vault: &Vault, preferences: &TrayPreferences) {
    let token = |account_id: &str| {
        vault
            .load(account_id)
            .ok()
            .flatten()
            .map(|secret| secret.refresh_token)
    };
    if let Err(error) = syncer.sync_all(store, Utc::now(), token) {
        tracing::warn!(action = "tray_sync_failed", %error);
    }

    let granted = |account_id: &str| {
        vault
            .load(account_id)
            .ok()
            .flatten()
            .is_some_and(|secret| gmail_granted(&secret.scope))
    };
    match syncer.sync_mail_all(store, Utc::now(), granted, token) {
        Ok(outcomes) => {
            let mut arrivals: Vec<(DateTime<Utc>, NewMessage)> = outcomes
                .into_iter()
                .filter_map(|outcome| outcome.result.ok())
                .flat_map(|report| report.new_inbox)
                .map(|message| {
                    let from = if message.from_name.trim().is_empty() {
                        message.from_address
                    } else {
                        message.from_name
                    };
                    (
                        message.received_at,
                        NewMessage {
                            message_key: message.message_key,
                            from,
                            subject: message.subject,
                        },
                    )
                })
                .collect();
            arrivals.sort_by_key(|(received_at, _)| std::cmp::Reverse(*received_at));
            let arrivals: Vec<NewMessage> =
                arrivals.into_iter().map(|(_, message)| message).collect();
            if !arrivals.is_empty() {
                tracing::info!(
                    action = "new_mail_arrived",
                    count = arrivals.len(),
                    toasts = preferences.mail_toasts
                );
            }
            if preferences.mail_toasts {
                for content in toast::mail_toasts(&arrivals) {
                    toast::show(&content, launch_ui);
                }
            }
        }
        Err(error) => tracing::warn!(action = "tray_mail_sync_failed", %error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_without_a_successful_account_does_not_move_the_last_synced_time() {
        let store = Store::in_memory();
        assert_eq!(last_successful_sync(&store), None);

        let finished = Utc::now();
        store.record_successful_sync(finished).unwrap();
        // A later run where every account failed records nothing, so the time stays.
        assert_eq!(
            last_successful_sync(&store).map(|time| time.timestamp()),
            Some(finished.timestamp())
        );
    }

    #[test]
    fn the_query_reaches_the_longest_reminder_lead() {
        assert!(LOOKAHEAD + MAX_LEAD >= Duration::days(42));
    }

    #[test]
    fn polling_waits_for_the_ui_to_close_and_for_a_configured_client() {
        assert!(should_poll(false, true));
        assert!(!should_poll(true, true));
        assert!(!should_poll(false, false));
    }

    #[test]
    fn the_thread_sleeps_until_the_poll_or_an_earlier_reminder() {
        let second = StdDuration::from_secs;
        let start = Instant::now();

        assert_eq!(poll_remaining(None, start), StdDuration::ZERO);
        assert_eq!(poll_remaining(Some(start), start + second(10)), second(290));
        assert_eq!(
            poll_remaining(Some(start), start + second(400)),
            StdDuration::ZERO
        );

        assert_eq!(sleep_for(second(290), None), second(290));
        assert_eq!(sleep_for(second(290), Some(second(40))), second(40));
        assert_eq!(sleep_for(second(290), Some(second(900))), second(290));
        assert_eq!(
            sleep_for(second(290), Some(StdDuration::ZERO)),
            SHORTEST_SLEEP
        );
    }

    #[test]
    fn a_trigger_right_after_a_sync_is_skipped() {
        let start = Instant::now();

        assert!(trigger_is_useful(None, start));
        assert!(!trigger_is_useful(
            Some(start),
            start + StdDuration::from_secs(4)
        ));
        assert!(trigger_is_useful(
            Some(start),
            start + StdDuration::from_secs(5)
        ));
    }
}
