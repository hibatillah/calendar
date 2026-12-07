//! Calendar settings Brief keeps itself (extra time zones, the default calendar, reminders in the
//! tray) and the colour writes (a calendar's colour, an event's own colour).
//!
//! The settings live in `calendar-preferences.json` (`brief-platform`), are changed in memory at
//! once and written by a short-lived thread, and reach the views in the next snapshot. The colour
//! writes queue like event writes and run on the sync thread, because they need its access tokens.

use super::*;
use brief_model::{CalendarPreferences, PreferenceError};
use brief_platform::calendar_preferences;
use brief_sync::{CalendarColorRequest, EventColorRequest};
use chrono_tz::TZ_VARIANTS;

/// How a calendar colour write ended, matched to the request by `operation_id`.
pub struct CalendarColorResult {
    pub operation_id: String,
    pub account_id: String,
    pub calendar_id: String,
    /// `Ok` carries the colour Google confirmed (`0xRRGGBB`); the snapshot sent just before this
    /// result already shows it. `WriteError::Unknown` means the write may have been applied: there
    /// is no pending list for it, so show that it could not be confirmed and offer to try again
    /// (setting the same colour twice is harmless), or drop the optimistic colour.
    pub outcome: Result<u32, WriteError>,
}

/// A colour write waiting for the sync thread.
pub(super) enum ColorJob {
    Event(EventColorRequest),
    Calendar(CalendarColorRequest),
}

/// The IANA name for what the user typed, matched without regard to case.
fn canonical_zone(text: &str) -> Option<String> {
    TZ_VARIANTS
        .iter()
        .find(|zone| zone.name().eq_ignore_ascii_case(text))
        .map(|zone| zone.name().to_owned())
}

impl Handle {
    /// Appends a time zone to the extra display zones. An empty `label` takes the city name. The
    /// answer is immediate (the reason is safe to show); saving and the next snapshot follow.
    pub fn add_extra_zone(&self, zone_id: &str, label: &str) -> Result<(), String> {
        self.edit_preferences(|preferences| preferences.add_zone(zone_id, label, canonical_zone))
    }

    /// Gives a listed zone another label; an empty `label` restores the city name.
    pub fn rename_extra_zone(&self, zone_id: &str, label: &str) -> Result<(), String> {
        self.edit_preferences(|preferences| preferences.rename_zone(zone_id, label))
    }

    pub fn remove_extra_zone(&self, zone_id: &str) -> Result<(), String> {
        self.edit_preferences(|preferences| preferences.remove_zone(zone_id))
    }

    /// Points a listed zone at another time zone and keeps its place in the list.
    pub fn change_extra_zone(&self, old_zone_id: &str, new_zone_id: &str) -> Result<(), String> {
        self.edit_preferences(|preferences| {
            preferences.change_zone(old_zone_id, new_zone_id, canonical_zone)
        })
    }

    /// New events of the account start in this calendar. The snapshot ignores the choice once the
    /// calendar is gone or read-only and falls back to the primary writable calendar.
    pub fn set_default_calendar(&self, account_id: &str, calendar_id: &str) -> Result<(), String> {
        self.edit_preferences(|preferences| {
            preferences.set_default_calendar(account_id, calendar_id)
        })
    }

    /// Back to the primary writable calendar.
    pub fn clear_default_calendar(&self, account_id: &str) {
        let _ = self.edit_preferences(|preferences| {
            preferences.clear_default_calendar(account_id);

            Ok(())
        });
    }

    /// Whether events of this calendar toast a reminder from the tray (default on). The tray reads
    /// the saved choice the next time it wakes.
    pub fn set_calendar_reminders(
        &self,
        account_id: &str,
        calendar_id: &str,
        enabled: bool,
    ) -> Result<(), String> {
        self.edit_preferences(|preferences| {
            preferences.set_reminders_enabled(account_id, calendar_id, enabled)
        })
    }

    /// Sets or clears an event's own colour. Queued like [`Handle::write`] and answered the same
    /// way: `Update::Write` with this `operation_id`, `WriteError::Unknown` keeps the placement
    /// pending until a sync settles it, `Stale` shows the newer event, any other error means the
    /// colour was not saved. Reuse `operation_id` only to retry an unknown outcome.
    pub fn set_event_color(&self, request: EventColorRequest) {
        if self.inner.config().is_none() {
            return self.inner.reject_color_job(ColorJob::Event(request));
        }

        self.queue_color(ColorJob::Event(request));
    }

    /// Sets the colour of a calendar (`0xRRGGBB`), here and in Google (`calendarList.patch`). The
    /// answer is `Update::CalendarColor`. It fails for an account connected before the wider
    /// scope was requested (`AccountExtras::can_edit_calendar_colors` is false; Reconnect Google).
    pub fn set_calendar_color(&self, request: CalendarColorRequest) {
        if self.inner.config().is_none() {
            return self.inner.reject_color_job(ColorJob::Calendar(request));
        }

        self.queue_color(ColorJob::Calendar(request));
    }

    fn queue_color(&self, job: ColorJob) {
        self.inner.color_jobs.lock().unwrap().push_back(job);
        let _ = self.sync.send(Message::Run);
    }

    fn edit_preferences(
        &self,
        change: impl FnOnce(&mut CalendarPreferences) -> Result<(), PreferenceError>,
    ) -> Result<(), String> {
        change(&mut self.inner.calendar_preferences.lock().unwrap())
            .map_err(|error| error.to_string())?;
        self.inner.save_preferences_in_background();

        Ok(())
    }
}

impl Inner {
    /// Writes the current choices to disk (a no-op without a data directory). The lock keeps two
    /// writers in order: whoever holds it saves the newest state, so an older state never lands
    /// last.
    pub(super) fn save_calendar_preferences(&self) {
        let _saving = self.preferences_save.lock().unwrap();
        let Some(directory) = &self.directory else {
            return;
        };
        if !self.preferences_may_save.load(Ordering::SeqCst) {
            tracing::warn!(action = "calendar_preferences_save_skipped");
            self.send(Update::Error(
                "Your calendar settings file could not be read, so changes are not saved. Close other programs that may hold it and restart Brief.".into(),
            ));
            return;
        }
        let preferences = self.calendar_preferences.lock().unwrap().clone();
        if let Err(error) = calendar_preferences::save_to(directory, &preferences) {
            tracing::warn!(action = "calendar_preferences_save_failed", %error);
            self.send(Update::Error(
                "Your calendar settings could not be saved.".into(),
            ));
        }
    }

    /// Saves on a short-lived thread, then publishes a snapshot that carries the change. The
    /// choices are already in memory, so nothing waits on the disk.
    fn save_preferences_in_background(self: &Arc<Self>) {
        let inner = self.clone();
        std::thread::spawn(move || {
            inner.save_calendar_preferences();
            if let Ok(store) = inner.open_store() {
                inner.publish(&store, &Vault::new(&inner.vault_service));
            }
        });
    }

    /// Answers a colour write that cannot run (no OAuth client, so no credential).
    pub(super) fn reject_color_job(&self, job: ColorJob) {
        match job {
            ColorJob::Event(request) => self.send(Update::Write(WriteResult {
                operation_id: request.operation_id,
                outcome: Err(Error::Vault.into()),
            })),
            ColorJob::Calendar(request) => self.send(Update::CalendarColor(CalendarColorResult {
                operation_id: request.operation_id,
                account_id: request.account_id,
                calendar_id: request.calendar_id,
                outcome: Err(Error::Vault.into()),
            })),
        }
    }

    /// One colour write on the sync thread. The snapshot goes out before the result, so a
    /// confirmed colour is already in it when the result arrives.
    pub(super) fn run_color_job(
        &self,
        job: ColorJob,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
    ) {
        match job {
            ColorJob::Event(request) => {
                let outcome = syncer.set_event_color(store, &request, refresh_token(vault));
                self.mark_upcoming_dirty(
                    store,
                    &request.account_id,
                    &request.calendar_id,
                    &outcome,
                );
                self.publish(store, vault);
                self.send(Update::Write(WriteResult {
                    operation_id: request.operation_id,
                    outcome,
                }));
            }
            ColorJob::Calendar(request) => {
                let outcome = syncer.set_calendar_color(store, &request, refresh_token(vault));
                // The account may have been disconnected while Google was answering.
                if let Ok(rgb) = &outcome
                    && account_exists(store, &request.account_id)
                {
                    self.calendar_preferences
                        .lock()
                        .unwrap()
                        .set_chosen_calendar_color(&request.account_id, &request.calendar_id, *rgb);
                    self.save_calendar_preferences();
                }
                self.publish(store, vault);
                self.send(Update::CalendarColor(CalendarColorResult {
                    operation_id: request.operation_id,
                    account_id: request.account_id,
                    calendar_id: request.calendar_id,
                    outcome,
                }));
            }
        }
    }

    /// Disconnect: nothing the user chose for the account stays behind.
    pub(super) fn forget_account_preferences(&self, account_id: &str) {
        self.calendar_preferences
            .lock()
            .unwrap()
            .forget_account(account_id);
        self.save_calendar_preferences();
    }
}
