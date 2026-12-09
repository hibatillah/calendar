//! Google OAuth (authorization code + PKCE, loopback redirect) and the Calendar REST client.
//!
//! Blocking by design: callers run these methods on a background thread. No GUI, storage or async runtime.
//! Types that hold secrets deliberately do not implement `Debug`, so they cannot be logged by accident.

mod api;
mod auth;
mod avatar;
mod mapping;
mod sign_in;
#[cfg(test)]
mod tests;

use chrono_tz::Tz;
use serde_json::Value;
use std::{fmt, time::Duration};

pub use api::{EventQuery, EventSync, EventWindow};
pub use auth::{
    AccessToken, Account, Credentials, Permissions, SignedIn, calendar_list_editable,
    profile_granted,
};
#[cfg(any(test, feature = "test-support"))]
pub use avatar::test_png;
pub use avatar::{
    AVATAR_PIXELS, AvatarImage, ImageFormat, MAX_AVATAR_BYTES, MAX_AVATAR_PIXELS, sized_avatar_url,
};
pub use mapping::{
    Calendar, CalendarEntry, EventChange, EventParts, GoogleEvent, SeriesPatch, created_event_id,
    event_id_for, local_day_start,
};
pub use sign_in::{CancelHandle, SignIn, open_in_browser};

/// OAuth client credentials the user pasted at runtime. A Desktop-app client secret is not
/// confidential; PKCE protects the code. Nothing is compiled in.
#[derive(Clone)]
pub struct Config {
    client_id: String,
    client_secret: String,
}

impl Config {
    /// The client the user pasted in Settings. `None` unless the id looks like a Desktop-app client
    /// id and the secret is not empty; Google judges the rest at sign-in.
    pub fn new(client_id: &str, client_secret: &str) -> Option<Self> {
        let client_id = client_id.trim();
        let client_secret = client_secret.trim();
        if !client_id.ends_with(".apps.googleusercontent.com") || client_secret.is_empty() {
            return None;
        }

        Some(Self {
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
        })
    }
}

/// Everything that can go wrong; messages are safe to show and never contain provider data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No answer from Google: a connection failure, a failed name lookup or a timeout. A failed
    /// fetch, never an empty result. This (and only this) counts as offline.
    Unreachable,
    /// The request could not be made or secured: a TLS, certificate, proxy or request-setup problem,
    /// or a redirect Brief refuses to follow. The network may be fine, so this is not "offline",
    /// and for a write it is a certain failure: no request reached Google's handlers.
    RequestFailed,
    InvalidResponse,
    Unauthorized,
    InsufficientPermissions,
    ApiDisabled,
    RateLimited,
    ServerUnavailable,
    NotFound,
    /// 410: the sync token expired; drop the calendar's token and run a full sync.
    Gone,
    /// 412: the event changed since its ETag was read.
    PreconditionFailed,
    /// 409: the event identifier is already taken by a different operation.
    Conflict,
    Rejected(u16),
    ReadOnly,
    InvalidEvent,
    ListenerUnavailable,
    SignInDenied,
    SignInTimedOut,
    SignInCancelled,
    TokenRejected,
    MissingRefreshToken,
    /// The browser signed in a different Google account than the one whose access is being changed.
    AccountMismatch,
    /// The new consent would leave the account with less Calendar access than it already has;
    /// nothing was stored.
    AccessWouldShrink,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::Unreachable => "Google is unreachable. Try again online.".into(),
            Self::RequestFailed => {
                "The request to Google could not be made securely. Check the proxy, certificate and security software settings.".into()
            }
            Self::InvalidResponse => "Google returned an unreadable response.".into(),
            Self::Unauthorized => {
                "Google rejected the access token. Reconnect your account.".into()
            }
            Self::InsufficientPermissions => {
                "Google did not grant the required permission. Reconnect and approve access in Settings.".into()
            }
            Self::ApiDisabled => {
                "The Google Calendar API is disabled for your OAuth project. Enable it in Google Cloud > APIs & Services > Library, wait a few minutes, then reconnect.".into()
            }
            Self::RateLimited => {
                "Google rate limit reached. Wait a few minutes and try again.".into()
            }
            Self::ServerUnavailable => {
                "Google is temporarily unavailable. Try again later.".into()
            }
            Self::NotFound => "Google could not find this calendar or event.".into(),
            Self::Gone => "Google invalidated the sync state. A full refresh is needed.".into(),
            Self::PreconditionFailed => {
                "Event changed in Google. Refresh before saving again.".into()
            }
            Self::Conflict => "Event identifier already exists.".into(),
            Self::Rejected(status) => {
                format!("Google rejected the request (HTTP {status}).")
            }
            Self::ReadOnly => "This calendar is read-only.".into(),
            Self::InvalidEvent => "Invalid event identifier.".into(),
            Self::ListenerUnavailable => "Unable to start the local sign-in callback.".into(),
            Self::SignInDenied => "Google sign-in was cancelled or denied.".into(),
            Self::SignInTimedOut => "Google sign-in timed out. Try connecting again.".into(),
            Self::SignInCancelled => "Sign-in cancelled. Existing accounts kept.".into(),
            Self::TokenRejected => {
                "Google rejected the authorization. Reconnect the account.".into()
            }
            Self::MissingRefreshToken => {
                "Google did not grant offline access. Reconnect and approve access.".into()
            }
            Self::AccessWouldShrink => {
                "Google returned less access than this account already had. Nothing was changed. Disconnect the account and add it again to reset its access.".into()
            }
            Self::AccountMismatch => {
                "Google signed in a different account. Choose the account you are updating.".into()
            }
        };

        formatter.write_str(&message)
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Maps a non-success Google response to an error without keeping any provider text.
    fn from_status(status: u16, body: &Value) -> Self {
        let reasons: Vec<&str> = ["errors", "details"]
            .into_iter()
            .filter_map(|field| body["error"][field].as_array())
            .flatten()
            .filter_map(|entry| entry["reason"].as_str())
            .collect();
        let has = |expected: &[&str]| reasons.iter().any(|reason| expected.contains(reason));

        match status {
            404 => Self::NotFound,
            409 => Self::Conflict,
            410 => Self::Gone,
            412 => Self::PreconditionFailed,
            _ if has(&["SERVICE_DISABLED", "accessNotConfigured", "serviceDisabled"]) => {
                Self::ApiDisabled
            }
            _ if has(&["ACCESS_TOKEN_SCOPE_INSUFFICIENT", "insufficientPermissions"]) => {
                Self::InsufficientPermissions
            }
            401 => Self::Unauthorized,
            _ if status == 429
                || has(&[
                    "rateLimitExceeded",
                    "userRateLimitExceeded",
                    "quotaExceeded",
                    "RATE_LIMIT_EXCEEDED",
                ]) =>
            {
                Self::RateLimited
            }
            500.. => Self::ServerUnavailable,
            _ => Self::Rejected(status),
        }
    }
}

struct Endpoints {
    token: String,
    userinfo: String,
    revoke: String,
    api: String,
    /// Where profile photos may come from. `None`: Google's image hosts. A fake server's origin
    /// in tests, which cannot serve `https`.
    avatar_origin: Option<String>,
}

impl Endpoints {
    fn google() -> Self {
        Self {
            token: "https://oauth2.googleapis.com/token".into(),
            userinfo: "https://openidconnect.googleapis.com/v1/userinfo".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/calendar/v3".into(),
            avatar_origin: None,
        }
    }

    fn allows_avatar_url(&self, url: &str) -> bool {
        match &self.avatar_origin {
            None => avatar::is_google_image_url(url),
            Some(origin) => url
                .strip_prefix(origin.as_str())
                .is_some_and(|rest| rest.starts_with('/')),
        }
    }
}

/// One blocking HTTP client plus the OAuth client credentials; keep it for the process lifetime.
pub struct Google {
    agent: ureq::Agent,
    config: Config,
    endpoints: Endpoints,
    /// All-day dates start at midnight in this zone and are written back as dates in it. UTC until
    /// the caller sets the cache's zone with [`Google::set_display_zone`].
    display_zone: Tz,
    /// The limit of one avatar request ([`avatar::AVATAR_TIMEOUT`]); tests shorten it.
    avatar_timeout: Duration,
}

impl Google {
    pub fn new(config: Config) -> Self {
        // Small buffers and few idle connections keep the resident footprint low.
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .input_buffer_size(16 * 1024)
            .output_buffer_size(16 * 1024)
            .max_idle_connections(2)
            .max_idle_connections_per_host(1)
            .build()
            .into();

        Self {
            agent,
            config,
            endpoints: Endpoints::google(),
            display_zone: Tz::UTC,
            avatar_timeout: avatar::AVATAR_TIMEOUT,
        }
    }

    /// The zone for all-day dates in the requests that follow. Callers set it from the cache's
    /// recorded zone, so every row and every written date uses the same one.
    pub fn set_display_zone(&mut self, display_zone: Tz) {
        self.display_zone = display_zone;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Google {
    /// For tests: how long one avatar request may take in all.
    pub fn set_avatar_timeout(&mut self, timeout: Duration) {
        self.avatar_timeout = timeout;
    }
}

#[cfg(feature = "test-support")]
impl Google {
    /// For other crates' tests: every endpoint points at `origin` (a local fake server).
    pub fn for_fake_server(origin: &str, display_zone: Tz) -> Self {
        let config = Config {
            client_id: "test.apps.googleusercontent.com".into(),
            client_secret: "test-secret".into(),
        };
        let mut google = Self::new(config);
        google.set_display_zone(display_zone);
        google.endpoints = Endpoints {
            token: format!("{origin}/token"),
            userinfo: format!("{origin}/userinfo"),
            revoke: format!("{origin}/revoke"),
            api: format!("{origin}/calendar/v3"),
            avatar_origin: Some(origin.to_owned()),
        };

        google
    }
}

type HttpResult = Result<ureq::http::Response<ureq::Body>, ureq::Error>;

/// What a failed call says. Only a missing answer is `Unreachable` (offline, and an unknown outcome
/// for a write); a malformed answer is `InvalidResponse`; everything that stops the request being
/// made or secured is `RequestFailed`, so a TLS or proxy fault never shows as "offline".
fn transport_error(error: &ureq::Error) -> Error {
    match error {
        ureq::Error::Timeout(_)
        | ureq::Error::ConnectionFailed
        | ureq::Error::HostNotFound
        | ureq::Error::Io(_) => Error::Unreachable,
        ureq::Error::Protocol(_) => Error::InvalidResponse,
        _ => Error::RequestFailed,
    }
}

/// Turns a transport failure or non-2xx status into an `Error`; 2xx responses are returned unread.
fn check(result: HttpResult) -> Result<ureq::http::Response<ureq::Body>, Error> {
    let mut response = result.map_err(|error| transport_error(&error))?;
    if response.status().is_success() {
        return Ok(response);
    }

    let status = response.status().as_u16();
    let body: Value = response.body_mut().read_json().unwrap_or_default();

    Err(Error::from_status(status, &body))
}

fn parse<T: serde::de::DeserializeOwned>(result: HttpResult) -> Result<T, Error> {
    check(result)?
        .body_mut()
        .read_json()
        .map_err(|_| Error::InvalidResponse)
}
