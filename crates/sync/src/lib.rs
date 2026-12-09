//! Local cache, `syncToken` sync and the polling schedule.
//!
//! Blocking by design: the caller owns one background thread that runs the [`scheduler`] loop.
//! No GUI and no async runtime. Tokens never reach SQLite or logs.

mod connectivity;
mod migrate;
pub mod scheduler;
mod store;
mod sync;
mod zone;

use std::fmt;

pub use brief_platform::migrate::{MigrateError, Outcome as MigrationOutcome};
pub use connectivity::Reachability;
pub use migrate::migrate_legacy_data;
pub use store::{
    AttendeeSuggestion, CachedEvent, CachedMail, CalendarDefaultReminders, ENCRYPTED_BUILD,
    Encryption, LocationSuggestion, MailCursor, Operation, OperationKind, OperationState,
    SendRecord, SendState, SeriesRecord, Store, SyncState, UpcomingCache, UpcomingState,
};
pub use sync::{
    AccountOutcome, CalendarColorRequest, Change, EditOutcome, EventColorRequest, EventExtras,
    FUTURE as CACHE_FUTURE, MAIL_WINDOW, MailOutcome, MailReport, MoveRequest, PAST as CACHE_PAST,
    SendError, SendReceipt, SendRequest, Syncer, UPCOMING_CAP, UPCOMING_HORIZON, UPCOMING_MAX_AGE,
    UpcomingRefresh, WriteError, WriteRequest, Written,
};
pub use zone::{align_cache_zone, system_zone};

/// Messages are safe to show: they never contain provider data, tokens or SQL values.
#[derive(Debug)]
pub enum Error {
    Google(brief_google::Error),
    Storage(rusqlite::Error),
    /// No refresh token is available for the account (never stored, deleted, or the vault failed).
    Vault,
    /// The key that protects the cache could not be created or stored.
    Key(brief_platform::key::KeyError),
    /// The cache file was made by a build that encrypts it, and this build cannot read it. Nothing
    /// was changed; use the encrypting build, or move the file away in the data folder.
    CacheEncrypted,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Google(error) => error.fmt(formatter),
            Self::Storage(_) => formatter.write_str("The local calendar cache is unavailable."),
            Self::Vault => {
                formatter.write_str("Google credentials are unavailable. Reconnect the account.")
            }
            Self::Key(error) => error.fmt(formatter),
            Self::CacheEncrypted => formatter.write_str(
                "The local cache is encrypted by another build of Brief. Use that build, or move calendar.db out of the data folder to start fresh.",
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<brief_google::Error> for Error {
    fn from(error: brief_google::Error) -> Self {
        Self::Google(error)
    }
}

impl From<brief_platform::vault::VaultError> for Error {
    fn from(_: brief_platform::vault::VaultError) -> Self {
        Self::Vault
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error)
    }
}

pub use brief_platform::paths::data_directory;

/// The OAuth client the user pasted in Settings: the id from `settings.json`, the secret from the
/// credential vault. `None` until both exist and look valid, so nothing can sign in or refresh.
pub fn google_config() -> Option<brief_google::Config> {
    use brief_platform::{
        settings::Settings,
        vault::{CLIENT_SECRET_KEY, CLIENT_SERVICE, Vault},
    };

    let settings = Settings::load();
    let secret = Vault::new(CLIENT_SERVICE)
        .load_text(CLIENT_SECRET_KEY)
        .ok()??;

    brief_google::Config::new(&settings.google_client_id, &secret)
}
