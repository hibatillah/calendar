//! Sync engine: calendar list, a bounded full sync per calendar, then `syncToken` increments.
//!
//! Google forbids `timeMin`/`timeMax` together with `syncToken`, so the window is applied to the
//! full sync only. Incremental syncs return whatever changed, and `Store::prune_ended_before`
//! trims what fell out of the past edge. Once the window no longer reaches `AHEAD` into the future
//! (also the case for a window an older build stored), the next sync is a fresh full sync with a
//! new window. See docs/google.md.

use crate::{Error, Store, SyncState, align_cache_zone, system_zone};
use brief_google::{AccessToken, Calendar, EventQuery, Google};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use std::collections::HashMap;

mod avatar;
mod color;
mod upcoming;
mod write;

pub use color::CalendarColorRequest;
pub use upcoming::{UPCOMING_CAP, UPCOMING_HORIZON, UPCOMING_MAX_AGE, UpcomingRefresh};
pub use write::{
    Change, EditOutcome, EventColorRequest, EventExtras, MoveRequest, WriteError, WriteRequest,
    Written,
};

/// How far back the full-sync window starts; the cache holds nothing older.
pub const PAST: Duration = Duration::days(365);
const AHEAD_DAYS: i64 = 365;
/// How long one window serves: a full sync with a fresh window runs about this often per calendar.
const REBOUND_DAYS: i64 = 90;
/// The cache always reaches at least this far ahead of the current time.
const AHEAD: Duration = Duration::days(AHEAD_DAYS);
/// How far ahead the full-sync window ends. The extra `REBOUND_DAYS` keep `AHEAD` covered until the
/// next full sync.
pub const FUTURE: Duration = Duration::days(AHEAD_DAYS + REBOUND_DAYS);
/// How long finished writes stay in the journal.
const FINISHED_WRITES: Duration = Duration::days(7);

/// One account's result. An `Err` means the fetch failed and its cache was kept as it was; it is
/// never the same as an account with no events.
pub struct AccountOutcome {
    pub account_id: String,
    pub result: Result<(), Error>,
}

/// Holds the HTTP client and the in-memory access tokens. Own it on the sync thread.
pub struct Syncer {
    google: Google,
    /// Per account: a fingerprint of the refresh token the access token came from, and the token.
    /// A changed stored refresh token (reconnect) never reuses the old access token.
    access_tokens: HashMap<String, (u64, AccessToken)>,
    /// Read at the start of every sync run; the system zone can change while the process runs.
    zone_source: fn() -> Option<Tz>,
    /// Accounts whose photo could not be fetched, and when to try again. In memory only.
    avatar_backoff: HashMap<String, avatar::AvatarBackoff>,
}

impl Syncer {
    pub fn new(google: Google) -> Self {
        Self {
            google,
            access_tokens: HashMap::new(),
            zone_source: system_zone,
            avatar_backoff: HashMap::new(),
        }
    }

    /// For tests, here and in dependants (`test-support`): the system zone is whatever `zone_source` says.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_zone_source(google: Google, zone_source: fn() -> Option<Tz>) -> Self {
        Self {
            zone_source,
            ..Self::new(google)
        }
    }

    /// Syncs every cached account. `refresh_token` reads the account's token from the vault.
    /// One account or calendar failing never stops the others.
    pub fn sync_all(
        &mut self,
        store: &mut Store,
        now: DateTime<Utc>,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<Vec<AccountOutcome>, Error> {
        // A changed zone drops every sync token, so this run does full syncs and rebuilds all-day rows.
        let zone = align_cache_zone(store, (self.zone_source)())?;
        self.google.set_display_zone(zone);
        let accounts = store.accounts()?;
        self.access_tokens.retain(|account_id, _| {
            accounts
                .iter()
                .any(|account| &account.account_id == account_id)
        });

        let mut outcomes = Vec::new();
        for account in accounts {
            let result = self.sync_account(store, now, &account.account_id, &refresh_token);
            if let Err(error) = &result {
                self.forget_token_after(&account.account_id, error);
            }
            tracing::info!(
                action = "sync_account",
                account_id = %account.account_id,
                outcome = result.as_ref().map_or_else(|error| error.to_string(), |_| "ok".into())
            );
            outcomes.push(AccountOutcome {
                account_id: account.account_id,
                result,
            });
        }
        store.prune_ended_before(now - PAST)?;
        store.prune_operations_before(now - FINISHED_WRITES)?;
        if outcomes.iter().any(|outcome| outcome.result.is_ok()) {
            store.record_successful_sync(now)?;
        }

        Ok(outcomes)
    }

    fn sync_account(
        &mut self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<(), Error> {
        self.settle_unfinished(store, account_id, refresh_token)?;
        let access_token = self.access_token(account_id, refresh_token)?;
        let entries = self.google.list_calendars(&access_token)?;
        let calendars: Vec<Calendar> = entries.iter().map(|entry| entry.calendar.clone()).collect();
        store.replace_calendars(account_id, &calendars)?;
        store.set_default_reminders(account_id, &entries)?;

        // Calendars are independent: keep going after a failure and report the first one.
        let mut first_error = None;
        for calendar in &calendars {
            if let Err(error) = self.sync_calendar(store, now, account_id, &access_token, calendar)
            {
                first_error.get_or_insert(error);
            }
        }

        first_error.map_or(Ok(()), Err)
    }

    fn sync_calendar(
        &self,
        store: &mut Store,
        now: DateTime<Utc>,
        account_id: &str,
        access_token: &str,
        calendar: &Calendar,
    ) -> Result<(), Error> {
        let state = store.sync_state(account_id, &calendar.id)?;
        // A window that no longer reaches `AHEAD` (it ran down, or an older build stored a narrower
        // one) cannot be widened by an increment: Google forbids bounds with a token, so it is
        // re-listed in full. The window start moves with the end, so this widens the past as well.
        if let Some(state) = state.filter(|state| state.window_end - now > AHEAD) {
            let query = EventQuery::Incremental {
                sync_token: &state.sync_token,
            };
            match self.google.sync_events(access_token, calendar, query) {
                Ok(sync) => {
                    return store.store_incremental_sync(
                        account_id,
                        &calendar.id,
                        &sync.changes,
                        &sync.next_sync_token,
                    );
                }
                Err(brief_google::Error::Gone) => {
                    store.clear_sync_token(account_id, &calendar.id)?;
                    tracing::info!(action = "sync_token_expired");
                }
                Err(error) => return Err(error.into()),
            }
        }

        let window = (now - PAST, now + FUTURE);
        let query = EventQuery::Full {
            time_min: Some(window.0),
            time_max: Some(window.1),
        };
        let sync = self.google.sync_events(access_token, calendar, query)?;
        let state = SyncState {
            sync_token: sync.next_sync_token,
            window_start: window.0,
            window_end: window.1,
        };

        store.store_full_sync(account_id, &calendar.id, &sync.changes, &state)
    }

    /// The cached token while it is fresh and was made from the refresh token that is stored now,
    /// otherwise a new one. The vault is read on every call (cheap), so a credential replaced by a
    /// reconnect takes effect at once instead of after the old token expires.
    fn access_token(
        &mut self,
        account_id: &str,
        refresh_token: &impl Fn(&str) -> Option<String>,
    ) -> Result<String, Error> {
        let refresh_token = refresh_token(account_id).ok_or(Error::Vault)?;
        let fingerprint = fingerprint(&refresh_token);
        if let Some((_, token)) = self
            .access_tokens
            .get(account_id)
            .filter(|(cached_for, token)| *cached_for == fingerprint && token.is_fresh())
        {
            return Ok(token.value().to_owned());
        }

        let token = self.google.refresh_access_token(&refresh_token)?;
        let value = token.value().to_owned();
        self.access_tokens
            .insert(account_id.to_owned(), (fingerprint, token));

        Ok(value)
    }

    /// Drops the cached access token when Google said it is not good enough: rejected, or lacking
    /// a permission (a token cached before the permission was granted must not be reused).
    fn forget_token_after(&mut self, account_id: &str, error: &Error) {
        if matches!(
            error,
            Error::Google(
                brief_google::Error::Unauthorized | brief_google::Error::InsufficientPermissions
            )
        ) {
            self.access_tokens.remove(account_id);
        }
    }
}

/// A non-cryptographic fingerprint: enough to tell two refresh tokens apart in memory.
fn fingerprint(refresh_token: &str) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    refresh_token.hash(&mut hasher);

    hasher.finish()
}

#[cfg(test)]
pub(crate) mod tests;
