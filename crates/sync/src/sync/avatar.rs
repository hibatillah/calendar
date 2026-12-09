//! Profile photos: the picture URL of every account is downloaded once and kept in the cache, and
//! asked about again at most once a day.
//!
//! Not part of the poll. [`Syncer::refresh_avatars`] runs after a sync round, on the thread that
//! also writes events, so it is bounded: one account and one request per call (every request has
//! the short avatar timeout), and it does nothing for an account whose photo is stored for the URL
//! it has and was confirmed within a day. What one call may do for an account, in this order:
//!
//! 1. the account has no picture but a photo is stored: the photo is dropped (no request);
//! 2. the account has a URL without a stored photo for it: download it;
//! 3. the photo was last confirmed a day ago (or never asked about): one userinfo call. No
//!    picture there removes the stored one; a new URL is saved and downloaded by the next call.
//!
//! A failure leaves the stored photo (or none) as it was and the account is left alone for 1 h,
//! then 4 h, then 24 h after each further failure, until it succeeds or its picture URL changes.

use super::Syncer;
use crate::{Error, Store};
use brief_google::Account;
use chrono::{DateTime, Duration, Utc};

/// How long a confirmed photo is trusted before userinfo is asked again.
const REFRESH_AFTER: Duration = Duration::hours(24);
/// The wait after the first, second and every later failure of one account.
const RETRY_AFTER_HOURS: [i64; 3] = [1, 4, 24];

/// Why an account is being left alone.
pub(super) struct AvatarBackoff {
    /// The account's picture URL when the failure happened; a different URL ends the wait.
    picture: String,
    until: DateTime<Utc>,
    failures: u32,
}

impl Syncer {
    /// Does the next account's photo work, if any is due. Returns whether a stored photo changed,
    /// so the caller knows to publish a new snapshot. Failures are logged and remembered, never
    /// returned: a photo is never worth an error to the user.
    pub fn refresh_avatars(
        &mut self,
        store: &Store,
        now: DateTime<Utc>,
        refresh_token: impl Fn(&str) -> Option<String>,
    ) -> Result<bool, Error> {
        let accounts = store.accounts()?;
        self.avatar_backoff.retain(|account_id, backoff| {
            accounts.iter().any(|account| {
                &account.account_id == account_id && account.picture == backoff.picture
            })
        });

        let mut changed = false;
        for account in &accounts {
            let waiting = self
                .avatar_backoff
                .get(&account.account_id)
                .is_some_and(|backoff| now < backoff.until);
            if waiting {
                continue;
            }

            let mut requested = false;
            match self.refresh_avatar(store, now, account, &refresh_token, &mut requested) {
                Ok(stored) => {
                    self.avatar_backoff.remove(&account.account_id);
                    changed |= stored;
                }
                Err(error) => {
                    tracing::info!(
                        action = "avatar_refresh_failed",
                        account_id = %account.account_id,
                        outcome = %error
                    );
                    self.forget_token_after(&account.account_id, &error);
                    self.fail_avatar(account, now);
                }
            }
            if requested {
                // One request per call: the next account waits for the next round.
                break;
            }
        }

        Ok(changed)
    }

    fn fail_avatar(&mut self, account: &Account, now: DateTime<Utc>) {
        let failures = self
            .avatar_backoff
            .get(&account.account_id)
            .map_or(0, |backoff| backoff.failures)
            + 1;
        let step = (failures as usize - 1).min(RETRY_AFTER_HOURS.len() - 1);
        self.avatar_backoff.insert(
            account.account_id.clone(),
            AvatarBackoff {
                picture: account.picture.clone(),
                until: now + Duration::hours(RETRY_AFTER_HOURS[step]),
                failures,
            },
        );
    }

    /// Whether this call changed what the snapshot shows. `requested` is set just before a
    /// network call is made, also when that call then fails.
    fn refresh_avatar(
        &mut self,
        store: &Store,
        now: DateTime<Utc>,
        account: &Account,
        refresh_token: &impl Fn(&str) -> Option<String>,
        requested: &mut bool,
    ) -> Result<bool, Error> {
        let account_id = &account.account_id;
        let picture = account.picture.as_str();
        let status = store.avatar_status(account_id)?;
        let stored_for_picture = status
            .as_ref()
            .is_some_and(|status| status.has_image && status.source_url == picture);

        if picture.is_empty() && status.as_ref().is_some_and(|status| status.has_image) {
            // The account has no picture any more: show none. The empty row remembers when that
            // was settled, so userinfo is not asked again on every round.
            store.set_avatar(account_id, "", None, now)?;

            return Ok(true);
        }
        if !picture.is_empty() && !stored_for_picture {
            *requested = true;
            let image = self.google.download_avatar(picture)?;
            store.set_avatar(account_id, picture, Some(&image.bytes), now)?;
            tracing::info!(action = "avatar_stored", account_id = %account_id);

            return Ok(true);
        }

        let due = status
            .as_ref()
            .is_none_or(|status| now - status.fetched_at >= REFRESH_AFTER);
        if !due {
            return Ok(false);
        }

        let access_token = self.access_token(account_id, refresh_token)?;
        let can_read_profile = self
            .access_tokens
            .get(account_id)
            .is_some_and(|(_, token)| token.profile_granted());
        if !can_read_profile {
            // Without the profile grant userinfo omits the picture: that would not be "none".
            return Err(brief_google::Error::InsufficientPermissions.into());
        }
        *requested = true;
        let reported = self.google.fetch_picture_url(&access_token, account_id)?;

        if reported.is_empty() {
            store.set_account_picture(account_id, "")?;
            store.set_avatar(account_id, "", None, now)?;

            return Ok(stored_for_picture);
        }
        store.set_account_picture(account_id, &reported)?;
        if reported == picture {
            store.touch_avatar(account_id, now)?;
        }
        // A new URL is downloaded by the next call.

        Ok(false)
    }
}

#[cfg(test)]
mod tests;
