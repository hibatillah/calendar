//! Whether Google can be reached, as far as the last sync run can tell. This is not the state of an
//! account's credential: a rejected token or a missing permission means Google answered, so the
//! network works and the account needs attention instead.

use crate::{AccountOutcome, Error};
use brief_google::Error as GoogleError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reachability {
    /// No sync run has told yet, or none got far enough to say (no account, no credential).
    #[default]
    Unknown,
    /// At least one account got an answer from Google, even a refusal.
    Reachable,
    /// Every account that tried got no answer at all (connection failure or timeout).
    Offline,
}

/// What one account's result says about the network: `Some(true)` when Google answered,
/// `Some(false)` when nothing answered, `None` when no request was made or the failure is not
/// about the connection (missing credential, storage, an unreadable answer).
fn evidence(result: &Result<(), Error>) -> Option<bool> {
    match result {
        Ok(()) => Some(true),
        Err(Error::Google(error)) => match error {
            GoogleError::Unreachable => Some(false),
            GoogleError::Unauthorized
            | GoogleError::InsufficientPermissions
            | GoogleError::ApiDisabled
            | GoogleError::RateLimited
            | GoogleError::ServerUnavailable
            | GoogleError::NotFound
            | GoogleError::Gone
            | GoogleError::Rejected(_)
            | GoogleError::TokenRejected => Some(true),
            _ => None,
        },
        Err(_) => None,
    }
}

impl Reachability {
    /// The state after a sync run. A run that says nothing keeps `self`, so a vault problem
    /// does not turn an offline notice into a healthy one or the other way round.
    #[must_use]
    pub fn after(self, outcomes: &[AccountOutcome]) -> Self {
        let evidence: Vec<bool> = outcomes
            .iter()
            .filter_map(|outcome| evidence(&outcome.result))
            .collect();

        if evidence.iter().any(|reached| *reached) {
            Self::Reachable
        } else if evidence.is_empty() {
            self
        } else {
            Self::Offline
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(result: Result<(), Error>) -> AccountOutcome {
        AccountOutcome {
            account_id: "a".into(),
            result,
        }
    }

    fn google(error: GoogleError) -> AccountOutcome {
        outcome(Err(Error::Google(error)))
    }

    #[test]
    fn nobody_answering_is_offline_but_any_answer_means_reachable() {
        let offline = Reachability::Unknown.after(&[google(GoogleError::Unreachable)]);
        assert_eq!(offline, Reachability::Offline);

        assert_eq!(
            offline.after(&[outcome(Ok(()))]),
            Reachability::Reachable,
            "back online after one good answer"
        );
        assert_eq!(
            Reachability::Offline.after(&[
                google(GoogleError::Unreachable),
                google(GoogleError::Unauthorized)
            ]),
            Reachability::Reachable,
            "a rejected token is an answer from Google"
        );
        assert_eq!(
            Reachability::Unknown.after(&[google(GoogleError::ServerUnavailable)]),
            Reachability::Reachable
        );
    }

    #[test]
    fn an_account_error_is_not_offline() {
        for error in [
            GoogleError::Unauthorized,
            GoogleError::InsufficientPermissions,
            GoogleError::TokenRejected,
            GoogleError::RateLimited,
        ] {
            assert_ne!(
                Reachability::Unknown.after(&[google(error)]),
                Reachability::Offline
            );
        }
    }

    #[test]
    fn a_run_that_made_no_request_keeps_the_previous_state() {
        let no_credential = outcome(Err(Error::Vault));
        assert_eq!(
            Reachability::Offline.after(&[no_credential]),
            Reachability::Offline
        );
        assert_eq!(
            Reachability::Reachable.after(&[google(GoogleError::InvalidResponse)]),
            Reachability::Reachable
        );
        assert_eq!(Reachability::Unknown.after(&[]), Reachability::Unknown);
        assert_eq!(Reachability::Offline.after(&[]), Reachability::Offline);
    }

    #[test]
    fn a_tls_or_proxy_fault_says_nothing_about_the_network() {
        assert_eq!(
            Reachability::Unknown.after(&[google(GoogleError::RequestFailed)]),
            Reachability::Unknown,
            "not offline: the request never got a chance to reach Google"
        );
        assert_eq!(
            Reachability::Reachable.after(&[google(GoogleError::RequestFailed)]),
            Reachability::Reachable
        );
    }
}
