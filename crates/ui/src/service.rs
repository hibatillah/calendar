//! Bridge between the UI and background work. The UI never touches the network, SQLite or the
//! credential vault: it sends commands through a [`Handle`] and renders the [`Snapshot`]s that
//! arrive on the update channel.
//!
//! Threads: one sync thread (the `brief-sync` scheduler loop) for the process lifetime, plus a
//! short-lived thread per sign-in or disconnect, because both block on the network. Each thread
//! opens its own `Store`; SQLite runs in WAL mode so they do not block each other.

use async_channel::{Receiver, Sender};
use brief_calendar::CalendarEvent;
use brief_google::{CancelHandle, Config, Google, Permissions, SignIn, open_in_browser};
use brief_model::{CalendarPreferences, EventReminders};
use brief_platform::{
    calendar_preferences,
    paths::data_directory,
    settings::{Settings, is_client_id},
    vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, GOOGLE_SERVICE, Secret, Vault},
};
use brief_sync::{
    AccountOutcome, CACHE_PAST, Error, EventExtras, MoveRequest, Store, Syncer, WriteError,
    WriteRequest, Written, align_cache_zone, google_config, migrate_legacy_data,
    scheduler::{self, Message, Mode},
    system_zone,
};
use chrono::{DateTime, Utc};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
};

mod avatars;
pub mod calendar_settings;
mod event_fields;
pub mod snapshot;
#[cfg(test)]
mod tests;
mod upcoming;

pub use avatars::AccountAvatar;
use avatars::KeptAvatar;
pub use brief_sync::Reachability;
pub use calendar_settings::CalendarColorResult;
use calendar_settings::ColorJob;
use event_fields::SeriesJob;
pub use event_fields::{EventFieldExtras, SeriesRepeat};
use snapshot::build_snapshot;
pub use snapshot::{AccountView, Snapshot};
pub use upcoming::UpcomingEvents;
use upcoming::{UpcomingJob, UpcomingTracker};

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub enum SignInState {
    #[default]
    Idle,
    /// The browser consent page is open; cancel or finish it there.
    Waiting,
    /// How the last attempt ended, for display.
    Message(String),
}

/// How one write ended, matched to the request by `operation_id`.
pub struct WriteResult {
    pub operation_id: String,
    /// `WriteError::Unknown` means the write may have been saved: keep it pending, do not retry.
    /// The snapshot sent just before this result already includes a confirmed write.
    pub outcome: Result<Written, WriteError>,
}

pub enum Update {
    Snapshot(Snapshot),
    Write(WriteResult),
    Syncing(bool),
    SignIn(SignInState),
    /// How a calendar colour write ended ([`Handle::set_calendar_color`]).
    CalendarColor(CalendarColorResult),
    /// The cache itself could not be read or written.
    Error(String),
}

/// What the GPUI entity holds; views copy from it when it changes.
#[derive(Default)]
pub struct Model {
    pub snapshot: Arc<Snapshot>,
    /// A snapshot read from the cache has arrived: before it, `snapshot` is only the empty start
    /// value and says nothing about accounts or a saved client.
    pub snapshot_loaded: bool,
    pub syncing: bool,
    pub sign_in: SignInState,
    pub error: Option<String>,
    /// Results the views have not handled yet; take them with `std::mem::take`.
    pub finished_writes: Vec<WriteResult>,
    /// Calendar colour results the views have not handled yet; take them with `std::mem::take`.
    pub finished_calendar_colors: Vec<CalendarColorResult>,
}

impl Model {
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Snapshot(snapshot) => {
                self.snapshot_loaded = true;
                self.snapshot = Arc::new(snapshot);
                self.error = None;
            }
            Update::Write(result) => self.finished_writes.push(result),
            Update::CalendarColor(result) => self.finished_calendar_colors.push(result),
            Update::Syncing(syncing) => self.syncing = syncing,
            Update::SignIn(state) => self.sign_in = state,
            Update::Error(message) => self.error = Some(message),
        }
    }
}

struct Inner {
    /// The OAuth client pasted in Settings. `None` until one is saved; nothing can connect or sync.
    config: Mutex<Option<Config>>,
    /// Bumped whenever `config` changes so the sync thread rebuilds its HTTP client.
    config_generation: AtomicU64,
    directory: Option<PathBuf>,
    vault_service: String,
    updates: Sender<Update>,
    /// Last refresh error per account id; cleared by the next successful refresh.
    errors: Mutex<HashMap<String, String>>,
    connecting: AtomicBool,
    cancel: Mutex<Option<CancelHandle>>,
    /// Writes wait here for the sync thread, which owns the HTTP client and the access tokens.
    writes: Mutex<VecDeque<QueuedWrite>>,
    /// Colour writes wait here for the same thread, after the event writes.
    color_jobs: Mutex<VecDeque<ColorJob>>,
    /// Series-rule reads wait here for the same thread, after the colour writes.
    series_jobs: Mutex<VecDeque<SeriesJob>>,
    /// Why each occurrence's last series read failed, by event view key.
    series_errors: Mutex<HashMap<String, String>>,
    /// The event sheet asked for the guests and places of past events (one read for any number of
    /// asks while it waits for the sync thread).
    suggestions_wanted: AtomicBool,
    /// What the last read of the cached past events suggested, by account id.
    suggestions: Mutex<HashMap<String, Arc<event_fields::AccountSuggestions>>>,
    /// The photo of each account as the last snapshot carried it, by account id.
    avatars: Mutex<HashMap<String, KeptAvatar>>,
    /// Upcoming-event reads wait here for the same thread, after the colour writes.
    upcoming_jobs: Mutex<VecDeque<UpcomingJob>>,
    /// Which calendars' upcoming lists go into the snapshot, and how their reads are doing.
    upcoming: Mutex<UpcomingTracker>,
    /// The choices of `calendar-preferences.json`, changed in memory first and saved after.
    calendar_preferences: Mutex<CalendarPreferences>,
    /// Held while the choices are written, so saves cannot land out of order.
    preferences_save: Mutex<()>,
    /// False while `calendar-preferences.json` exists but could not be read or moved aside: saving
    /// the defaults over it would destroy the user's choices, so nothing is written this run.
    preferences_may_save: AtomicBool,
    /// Held while a snapshot is built and sent, so a snapshot built earlier by one thread (a
    /// preference edit, a sign-in) can never reach the UI after a newer one or after a write result.
    publish_order: Mutex<()>,
    /// What the last sync run that could tell says about reaching Google (see [`snapshot::Connectivity`]).
    reachability: Mutex<Reachability>,
    /// A [`Handle::retry_sync`] is queued and no sync has started since; more clicks add nothing.
    retry_queued: AtomicBool,
}

/// One write for the sync thread.
enum QueuedWrite {
    /// A create, update or delete, with what an update or create carries besides its fields.
    Edit {
        request: WriteRequest,
        extras: Box<EventExtras>,
    },
    /// A move to another calendar of the account.
    #[allow(
        dead_code,
        reason = "queued by Handle::move_event, which the event sheet calls next"
    )]
    Move(MoveRequest),
}

/// Commands from the UI. Cheap to clone; every send ignores a stopped worker.
#[derive(Clone)]
pub struct Handle {
    inner: Arc<Inner>,
    sync: mpsc::Sender<Message>,
}

/// Starts the sync thread. First it runs the one-time move of the data of the app's former name
/// (a no-op once done or when there is nothing to move); that happens here, before the first
/// window exists, so the OAuth client, preferences and cache it brings over are in place when the
/// rest of start-up reads them.
pub fn start() -> (Handle, Receiver<Update>) {
    if let Err(error) = migrate_legacy_data() {
        tracing::warn!(action = "legacy_migration_failed", ?error);
    }
    let (updates, receiver) = async_channel::unbounded();
    let inner = Inner::new(
        google_config(),
        data_directory(),
        GOOGLE_SERVICE.into(),
        updates,
    );
    let (sync, messages) = mpsc::channel();
    let worker = inner.clone();
    std::thread::Builder::new()
        .name("brief-sync".into())
        .spawn(move || worker.run_sync(&messages))
        .expect("spawn sync thread");

    (Handle { inner, sync }, receiver)
}

impl Handle {
    /// Window opened or focused. The scheduler skips it right after a sync.
    pub fn sync_now(&self) {
        let _ = self.sync.send(Message::SyncNow);
    }

    /// Syncs now, also right after a sync that just finished (which [`Handle::sync_now`] skips),
    /// for a Retry button on the offline notice. Repeated calls before that sync starts count
    /// once, and a sync already running is not doubled: this one follows it. The result is the
    /// next `Update::Syncing(false)` and snapshot; [`snapshot::Connectivity`] says whether Google answered.
    pub fn retry_sync(&self) {
        if !self.inner.retry_queued.swap(true, Ordering::SeqCst) {
            let _ = self.sync.send(Message::Run);
        }
    }

    /// Queues a create, update or delete. It runs on the sync thread ahead of the next poll; the
    /// outcome arrives as `Update::Write`. Reuse `operation_id` to retry an unknown outcome.
    pub fn write(&self, request: WriteRequest) {
        self.write_with_reminders(request, None);
    }

    /// [`Handle::write`] for a create or an update that also sets the event's reminders, in the
    /// same request and the same journaled operation: `Some(UseCalendarDefaults)` follows the
    /// calendar's defaults, `Some(Custom(list))` is the event's own list (empty means none),
    /// `None` leaves them as they are. More than 5 reminders or one beyond 40320 minutes is
    /// answered as `WriteError::Invalid` with nothing sent; check `EventReminders::validate`
    /// first to say so in the form. A delete ignores reminders.
    pub fn write_with_reminders(&self, request: WriteRequest, reminders: Option<EventReminders>) {
        self.write_event(
            request,
            EventExtras {
                reminders,
                ..EventExtras::default()
            },
        );
    }

    fn queue_write(&self, queued: QueuedWrite) {
        if self.inner.config().is_none() {
            // No OAuth client, so there is no credential to write with.
            return self.inner.send(Update::Write(WriteResult {
                operation_id: queued.operation_id().to_owned(),
                outcome: Err(Error::Vault.into()),
            }));
        }

        self.inner.writes.lock().unwrap().push_back(queued);
        let _ = self.sync.send(Message::Run);
    }

    /// Saves the OAuth client pasted in Settings: the id to `settings.json`, the secret to the
    /// credential vault. Changing to a different client id drops every stored refresh token,
    /// because tokens are bound to the client; those accounts then show "Reconnect Google".
    pub fn save_google_client(&self, client_id: &str, client_secret: &str) -> Result<(), String> {
        if !is_client_id(client_id) {
            return Err("The client ID must end in .apps.googleusercontent.com.".into());
        }
        let Some(config) = Config::new(client_id, client_secret) else {
            return Err("Paste the client secret as well.".into());
        };
        let mut settings = Settings::load();
        let changed =
            !settings.google_client_id.is_empty() && settings.google_client_id != client_id.trim();
        Vault::new(CLIENT_SERVICE)
            .save_text(CLIENT_SECRET_KEY, client_secret.trim())
            .map_err(|error| error.to_string())?;
        settings.google_client_id = client_id.trim().to_owned();
        settings
            .save()
            .map_err(|_| "The settings file could not be written.".to_owned())?;
        if changed {
            self.inner.forget_account_tokens();
        }
        *self.inner.config.lock().unwrap() = Some(config);
        self.inner.config_generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.sync.send(Message::SyncNow);
        tracing::info!(action = "google_client_saved", changed);

        Ok(())
    }

    /// Opens browser consent and waits for it on its own thread. One attempt at a time. Requests
    /// Calendar access only.
    pub fn connect(&self) {
        self.run_consent(|inner, config| inner.connect(config));
    }

    /// Reconnects one connected account (the "Reconnect Google" action): browser consent for
    /// Calendar with that account preselected. A browser that signs in a different Google account
    /// is refused with Google's "different account" message and nothing is stored, so a reconnect
    /// can neither add a second account nor move a credential to another one. A grant that would
    /// leave the account with less access than it has is refused as well. The outcome arrives like
    /// [`Handle::connect`]'s: `Update::SignIn`, then a snapshot.
    pub fn reconnect(&self, account_id: String) {
        self.run_consent(move |inner, config| inner.reconnect(config, &account_id));
    }

    fn run_consent(
        &self,
        flow: impl FnOnce(&Inner, Config) -> Result<&'static str, String> + Send + 'static,
    ) {
        // Refused silently when there is no client or another sign-in is running; the UI disables
        // the buttons in both cases.
        let Some(config) = self.inner.config() else {
            return;
        };
        if self.inner.connecting.swap(true, Ordering::SeqCst) {
            return;
        }

        let (inner, sync) = (self.inner.clone(), self.sync.clone());
        std::thread::spawn(move || {
            let message = match flow(&inner, config) {
                Ok(notice) => {
                    let _ = sync.send(Message::SyncNow);
                    notice.to_owned()
                }
                Err(error) => error,
            };
            *inner.cancel.lock().unwrap() = None;
            inner.connecting.store(false, Ordering::SeqCst);
            inner.send(Update::SignIn(SignInState::Message(message)));
        });
    }

    pub fn cancel_connect(&self) {
        if let Some(cancel) = self.inner.cancel.lock().unwrap().as_ref() {
            cancel.cancel();
        }
    }

    /// Removes the credential and every cached row of the account, then revokes at Google.
    pub fn disconnect(&self, account_id: String) {
        let inner = self.inner.clone();
        std::thread::spawn(move || inner.disconnect(&account_id));
    }

    /// A handle whose worker never runs: view tests and `--demo`, where nothing may touch disk or
    /// the network. Writes answer at once that no credential is available.
    pub fn disconnected() -> Self {
        let (updates, _) = async_channel::unbounded();
        let (sync, _) = mpsc::channel();

        Self {
            inner: Inner::new(None, None, "brief.test.unused".into(), updates),
            sync,
        }
    }
}

impl Inner {
    fn new(
        config: Option<Config>,
        directory: Option<PathBuf>,
        vault_service: String,
        updates: Sender<Update>,
    ) -> Arc<Self> {
        // An unreadable file is never silently replaced by the defaults: a damaged one is set
        // aside as a copy, one that cannot be read at all stops saving (`preferences_may_save`).
        let start = directory
            .as_deref()
            .map(calendar_preferences::start_writer)
            .unwrap_or_else(|| calendar_preferences::WriterStart {
                preferences: CalendarPreferences::default(),
                may_save: true,
            });

        Arc::new(Self {
            config: Mutex::new(config),
            config_generation: AtomicU64::new(0),
            directory,
            vault_service,
            updates,
            errors: Mutex::default(),
            connecting: AtomicBool::new(false),
            cancel: Mutex::default(),
            writes: Mutex::default(),
            color_jobs: Mutex::default(),
            series_jobs: Mutex::default(),
            series_errors: Mutex::default(),
            suggestions_wanted: AtomicBool::new(false),
            suggestions: Mutex::default(),
            avatars: Mutex::default(),
            upcoming_jobs: Mutex::default(),
            upcoming: Mutex::default(),
            calendar_preferences: Mutex::new(start.preferences),
            preferences_save: Mutex::default(),
            preferences_may_save: AtomicBool::new(start.may_save),
            publish_order: Mutex::default(),
            reachability: Mutex::default(),
            retry_queued: AtomicBool::new(false),
        })
    }

    /// A write or another job waits for the sync thread.
    fn has_queued_jobs(&self) -> bool {
        !self.writes.lock().unwrap().is_empty()
            || !self.color_jobs.lock().unwrap().is_empty()
            || !self.series_jobs.lock().unwrap().is_empty()
            || !self.upcoming_jobs.lock().unwrap().is_empty()
            || self.suggestions_wanted.load(Ordering::SeqCst)
    }

    fn config(&self) -> Option<Config> {
        self.config.lock().unwrap().clone()
    }

    fn send(&self, update: Update) {
        let _ = self.updates.send_blocking(update);
    }

    fn open_store(&self) -> Result<Store, String> {
        let directory = self
            .directory
            .as_deref()
            .ok_or("No data directory: LOCALAPPDATA is not set.")?;

        Store::open(directory).map_err(|error| error.to_string())
    }

    /// Sends the current cache contents to the UI.
    fn publish(&self, store: &Store, vault: &Vault) {
        // Build and send under one lock: the order of sends is then the order of builds.
        let _in_order = self
            .publish_order
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let errors = self.errors.lock().unwrap().clone();
        let preferences = self.calendar_preferences.lock().unwrap().clone();
        match build_snapshot(
            store,
            vault,
            &errors,
            &preferences,
            self.config().is_some(),
            Utc::now(),
        ) {
            Ok(mut snapshot) => {
                snapshot.extras.connectivity.reachability = *self.reachability.lock().unwrap();
                self.attach_upcoming(&mut snapshot, store, Utc::now());
                self.attach_series_errors(&mut snapshot);
                self.attach_suggestions(&mut snapshot);
                self.attach_avatars(&mut snapshot, store);
                self.send(Update::Snapshot(snapshot));
            }
            Err(error) => {
                tracing::warn!(action = "snapshot_failed", error = %error);
                self.send(Update::Error(error.to_string()));
            }
        }
    }

    /// Cached events go out before the first network call, then every sync result follows.
    fn run_sync(&self, messages: &mpsc::Receiver<Message>) {
        let mut store = match self.open_store() {
            Ok(store) => store,
            Err(error) => return self.send(Update::Error(error)),
        };
        let vault = Vault::new(&self.vault_service);
        // The first snapshot already carries the zone the system uses now.
        if let Err(error) = align_cache_zone(&mut store, system_zone()) {
            self.send(Update::Error(error.to_string()));
        }
        self.publish(&store, &vault);

        // Rebuilt when the user saves a different OAuth client in Settings.
        let mut syncer: Option<(u64, Syncer)> = None;
        scheduler::run(Mode::WindowOpen, messages, || {
            let generation = self.config_generation.load(Ordering::SeqCst);
            if syncer
                .as_ref()
                .is_none_or(|(built, _)| *built != generation)
            {
                syncer = self
                    .config()
                    .map(|config| (generation, Syncer::new(Google::new(config))));
            }
            // A read of the local cache needs no Google client, so it runs first and in any case.
            if self.suggestions_wanted.load(Ordering::SeqCst) {
                self.run_suggestions_job(&store, &vault);
                return;
            }
            let Some((_, syncer)) = syncer.as_mut() else {
                // No client yet: a queued write cannot run, so answer it instead of leaving it
                // pending.
                if let Some(queued) = self.writes.lock().unwrap().pop_front() {
                    self.send(Update::Write(WriteResult {
                        operation_id: queued.operation_id().to_owned(),
                        outcome: Err(Error::Vault.into()),
                    }));
                } else if let Some(job) = self.color_jobs.lock().unwrap().pop_front() {
                    self.reject_color_job(job);
                } else if let Some(job) = self.series_jobs.lock().unwrap().pop_front() {
                    self.reject_series_job(job);
                } else if let Some(job) = self.upcoming_jobs.lock().unwrap().pop_front() {
                    self.reject_upcoming_job(job);
                }
                self.publish(&store, &vault);
                return;
            };

            // Each `Message::Run` queued one write: do it instead of a poll.
            let queued = self.writes.lock().unwrap().pop_front();
            if let Some(queued) = queued {
                self.run_write(queued, syncer, &mut store, &vault);
                return;
            }
            let queued_color = self.color_jobs.lock().unwrap().pop_front();
            if let Some(job) = queued_color {
                self.run_color_job(job, syncer, &mut store, &vault);
                return;
            }
            let queued_series = self.series_jobs.lock().unwrap().pop_front();
            if let Some(job) = queued_series {
                self.run_series_job(job, syncer, &mut store, &vault);
                return;
            }
            let queued_upcoming = self.upcoming_jobs.lock().unwrap().pop_front();
            if let Some(job) = queued_upcoming {
                self.run_upcoming_job(job, syncer, &mut store, &vault);
                return;
            }

            self.sync_round(syncer, &mut store, &vault, Utc::now());
        });
    }

    /// One poll: Calendar, then the snapshot. Records whether Google answered.
    fn sync_round(
        &self,
        syncer: &mut Syncer,
        store: &mut Store,
        vault: &Vault,
        now: DateTime<Utc>,
    ) {
        self.retry_queued.store(false, Ordering::SeqCst);
        self.send(Update::Syncing(true));
        match refresh(syncer, store, vault, &self.errors, now) {
            Ok(outcomes) => {
                let mut reachability = self.reachability.lock().unwrap();
                *reachability = reachability.after(&outcomes);
            }
            Err(error) => self.send(Update::Error(error.to_string())),
        }
        self.publish(store, vault);
        self.send(Update::Syncing(false));
        self.refresh_avatars(syncer, store, vault, now);
    }

    /// Does one account's photo work (one request, at most the short avatar timeout), after the
    /// round's results are already out. A slow image host therefore delays a write that is queued
    /// meanwhile by at most that timeout, and nothing is started while a job is already waiting.
    /// Skipped while Google is unreachable. Publishes again only when a stored photo changed.
    fn refresh_avatars(
        &self,
        syncer: &mut Syncer,
        store: &Store,
        vault: &Vault,
        now: DateTime<Utc>,
    ) {
        if *self.reachability.lock().unwrap() == Reachability::Offline || self.has_queued_jobs() {
            return;
        }
        match syncer.refresh_avatars(store, now, refresh_token(vault)) {
            Ok(true) => self.publish(store, vault),
            Ok(false) => {}
            Err(error) => tracing::warn!(action = "avatar_refresh_failed", error = %error),
        }
    }

    fn connect(&self, config: Config) -> Result<&'static str, String> {
        let google = Google::new(config);
        let sign_in = google.begin_sign_in().map_err(|error| error.to_string())?;
        *self.cancel.lock().unwrap() = Some(sign_in.cancel_handle());
        open_in_browser(sign_in.authorization_url()).map_err(|error| error.to_string())?;
        self.send(Update::SignIn(SignInState::Waiting));

        let store = self.open_store()?;
        let vault = Vault::new(&self.vault_service);
        let notice =
            finish_sign_in(&google, sign_in, &store, &vault).map_err(|error| error.to_string())?;
        self.publish(&store, &vault);

        Ok(notice)
    }

    /// Consent for one existing account again; see [`Handle::reconnect`].
    fn reconnect(&self, config: Config, account_id: &str) -> Result<&'static str, String> {
        let store = self.open_store()?;
        let vault = Vault::new(&self.vault_service);
        let email = connected_email(&store, account_id)?;
        let google = Google::new(config);
        let sign_in = google
            .begin_reconnect(account_id, &email)
            .map_err(|error| error.to_string())?;
        *self.cancel.lock().unwrap() = Some(sign_in.cancel_handle());
        open_in_browser(sign_in.authorization_url()).map_err(|error| error.to_string())?;
        self.send(Update::SignIn(SignInState::Waiting));

        let notice = finish_reconnect(&google, sign_in, &store, &vault, account_id)?;
        // The old failures belong to the old credential; the next sync reports the new state.
        self.errors.lock().unwrap().remove(account_id);
        self.publish(&store, &vault);

        Ok(notice)
    }

    /// Deletes every refresh token; the cached accounts stay and ask to reconnect.
    fn forget_account_tokens(&self) {
        let vault = Vault::new(&self.vault_service);
        if let Ok(store) = self.open_store()
            && let Ok(accounts) = store.accounts()
        {
            for account in accounts {
                let _ = vault.delete(&account.account_id);
            }
            self.publish(&store, &vault);
        }
    }

    /// Local state first, credential last. The cache rows (one transaction) go first: if that
    /// fails nothing has changed and the account stays whole and retryable. Then what Brief
    /// remembers for the account (errors, preferences), then the stored credential. A
    /// failure to delete the credential after that is reported and the grant is still revoked at
    /// Google, so no usable token is left behind either way.
    fn disconnect(&self, account_id: &str) {
        let vault = Vault::new(&self.vault_service);
        let removed = self.open_store().and_then(|store| {
            let token = remove_cached_account(&store, &vault, account_id)
                .map_err(|error| error.to_string())?;

            Ok((store, token))
        });
        let token = match removed {
            Ok((store, token)) => {
                self.errors.lock().unwrap().remove(account_id);
                self.forget_account_upcoming(account_id);
                self.forget_account_preferences(account_id);
                if let Err(error) = vault.delete(account_id) {
                    tracing::warn!(action = "credential_delete_failed", account_id, %error);
                    self.send(Update::Error(
                        "The account was removed, but its saved sign-in could not be deleted from Windows Credential Manager.".into(),
                    ));
                }
                self.publish(&store, &vault);

                token
            }
            Err(error) => {
                tracing::info!(action = "account_disconnected", account_id, removed = false);
                self.send(Update::Error(error));

                return;
            }
        };
        tracing::info!(action = "account_disconnected", account_id, removed = true);

        // Local data is already gone; revoking is best effort and may take a while.
        if let (Some(token), Some(config)) = (token, self.config()) {
            let outcome = Google::new(config).revoke(&token);
            tracing::info!(action = "account_revoked", succeeded = outcome.is_ok());
        }
    }
}

/// Reads an account's refresh token from the vault; `None` when it is missing or unreadable.
fn refresh_token(vault: &Vault) -> impl Fn(&str) -> Option<String> + '_ {
    |account_id| {
        vault
            .load(account_id)
            .ok()
            .flatten()
            .map(|secret| secret.refresh_token)
    }
}

/// Runs one sync of every cached account, records each account's outcome and returns them.
fn refresh(
    syncer: &mut Syncer,
    store: &mut Store,
    vault: &Vault,
    errors: &Mutex<HashMap<String, String>>,
    now: DateTime<Utc>,
) -> Result<Vec<AccountOutcome>, Error> {
    let outcomes = syncer.sync_all(store, now, refresh_token(vault))?;

    let mut errors = errors.lock().unwrap();
    for outcome in &outcomes {
        match &outcome.result {
            Ok(()) => errors.remove(&outcome.account_id),
            Err(error) => errors.insert(outcome.account_id.clone(), error.to_string()),
        };
    }

    Ok(outcomes)
}

/// Waits for the consent redirect and stores the account. Nothing is written when consent fails,
/// so existing accounts are untouched; a repeat sign-in updates the stored credential in place,
/// unless it would take away a Calendar permission the stored credential has,
/// or the stored credential cannot be read to compare, in which case it is kept as it is.
fn finish_sign_in(
    google: &Google,
    sign_in: SignIn,
    store: &Store,
    vault: &Vault,
) -> Result<&'static str, Error> {
    let signed_in = complete_sign_in_for(google, sign_in, store)?;

    keep_credentials(store, vault, signed_in)
}

/// [`finish_sign_in`] for [`Handle::reconnect`]: the browser must sign in `account_id` (checked in
/// the sign-in itself), and the account must still exist when consent ends. If the user
/// disconnected it meanwhile, the new grant is revoked instead of stored for nobody.
fn finish_reconnect(
    google: &Google,
    sign_in: SignIn,
    store: &Store,
    vault: &Vault,
    account_id: &str,
) -> Result<&'static str, String> {
    let signed_in =
        complete_sign_in_for(google, sign_in, store).map_err(|error| error.to_string())?;
    if !account_exists(store, account_id) {
        let _ = google.revoke(&signed_in.credentials.refresh_token);

        return Err("That account was disconnected. Nothing was stored.".into());
    }

    keep_credentials(store, vault, signed_in).map_err(|error| error.to_string())
}

fn complete_sign_in_for(
    google: &Google,
    sign_in: SignIn,
    store: &Store,
) -> Result<brief_google::SignedIn, Error> {
    let existing: Vec<String> = store
        .accounts()?
        .into_iter()
        .map(|account| account.account_id)
        .collect();

    Ok(google.complete_sign_in(sign_in, &existing)?)
}

/// Stores a finished sign-in: the credential in the vault, the profile in the cache.
fn keep_credentials(
    store: &Store,
    vault: &Vault,
    signed_in: brief_google::SignedIn,
) -> Result<&'static str, Error> {
    keep_signed_in(
        store,
        vault,
        signed_in.credentials,
        signed_in.already_connected,
        signed_in.picture_known,
    )
}

/// [`keep_credentials`] on the parts of a finished sign-in. `picture_known` false means userinfo
/// could not say what the account's picture is, so the stored one stays; true replaces it,
/// including with none, which drops the stored photo at the next refresh.
fn keep_signed_in(
    store: &Store,
    vault: &Vault,
    credentials: brief_google::Credentials,
    already_connected: bool,
    picture_known: bool,
) -> Result<&'static str, Error> {
    if already_connected {
        match vault.load(&credentials.account.account_id) {
            Ok(Some(previous)) if loses_access(&previous.scope, &credentials.scope) => {
                return Err(brief_google::Error::AccessWouldShrink.into());
            }
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
    }
    vault.save(
        &credentials.account.account_id,
        &Secret {
            refresh_token: credentials.refresh_token,
            scope: credentials.scope,
        },
    )?;
    if picture_known {
        store.upsert_account(&credentials.account)?;
    } else {
        store.upsert_account_keeping_picture(&credentials.account)?;
    }

    Ok(if already_connected {
        "That account was already connected. Its access was refreshed."
    } else {
        "Account connected. Fetching calendars…"
    })
}

/// A new grant `after` that lacks a Calendar permission the stored grant `before` has.
fn loses_access(before: &str, after: &str) -> bool {
    let (before, after) = (
        Permissions::from_scope(before),
        Permissions::from_scope(after),
    );

    (before.calendar_list && !after.calendar_list)
        || (before.read_events && !after.read_events)
        || (before.write_events && !after.write_events)
}

/// The email of a connected account, for the consent page's `login_hint`.
fn connected_email(store: &Store, account_id: &str) -> Result<String, String> {
    store
        .accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|account| account.account_id == account_id)
        .map(|account| account.email)
        .ok_or_else(|| "That account is not connected.".to_owned())
}

fn account_exists(store: &Store, account_id: &str) -> bool {
    store.accounts().is_ok_and(|accounts| {
        accounts
            .iter()
            .any(|account| account.account_id == account_id)
    })
}

/// Removes the account's cached rows (calendars, events, journal; one transaction) and
/// returns its refresh token, still in the vault, for the caller to revoke and delete.
fn remove_cached_account(
    store: &Store,
    vault: &Vault,
    account_id: &str,
) -> Result<Option<String>, Error> {
    let secret = vault.load(account_id).ok().flatten();
    store.remove_account(account_id)?;

    Ok(secret.map(|secret| secret.refresh_token))
}
