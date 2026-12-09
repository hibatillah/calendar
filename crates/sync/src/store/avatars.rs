//! Each account's profile photo, kept beside the profile in the (encrypted) cache. A row is
//! removed with its account, so a disconnect leaves no picture behind.

use super::Store;
use crate::Error;
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};

/// What the cache knows about an account's photo, without reading the image itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarStatus {
    /// The picture URL the image was downloaded from; empty when userinfo was asked and reported
    /// no picture.
    pub source_url: String,
    pub has_image: bool,
    /// When the account's picture was last confirmed: downloaded, or checked against userinfo.
    pub fetched_at: DateTime<Utc>,
}

impl Store {
    /// `None` until a photo, or the answer that there is none, was recorded for the account.
    pub fn avatar_status(&self, account_id: &str) -> Result<Option<AvatarStatus>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT source_url, image IS NOT NULL, fetched_at FROM account_avatars
                 WHERE account_id = ?1",
                [account_id],
                |row| {
                    Ok(AvatarStatus {
                        source_url: row.get(0)?,
                        has_image: row.get(1)?,
                        fetched_at: super::seconds(row, 2)?,
                    })
                },
            )
            .optional()?)
    }

    /// The stored image of the account and the URL it came from.
    pub fn avatar_image(&self, account_id: &str) -> Result<Option<(String, Vec<u8>)>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT source_url, image FROM account_avatars
                 WHERE account_id = ?1 AND image IS NOT NULL",
                [account_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Records the photo downloaded from `source_url`, or with `image` `None` the answer that the
    /// account has no picture. Replaces what was there.
    pub fn set_avatar(
        &self,
        account_id: &str,
        source_url: &str,
        image: Option<&[u8]>,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        self.connection.execute(
            "INSERT INTO account_avatars (account_id, source_url, image, fetched_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET source_url = ?2, image = ?3, fetched_at = ?4",
            params![account_id, source_url, image, now.timestamp()],
        )?;

        Ok(())
    }

    /// Records that the stored photo was confirmed again at `now`.
    pub fn touch_avatar(&self, account_id: &str, now: DateTime<Utc>) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE account_avatars SET fetched_at = ?2 WHERE account_id = ?1",
            params![account_id, now.timestamp()],
        )?;

        Ok(())
    }

    /// Stores the picture URL userinfo reported for an account that was saved without one.
    pub fn set_account_picture(&self, account_id: &str, picture: &str) -> Result<(), Error> {
        self.connection.execute(
            "UPDATE accounts SET picture = ?2 WHERE account_id = ?1",
            params![account_id, picture],
        )?;

        Ok(())
    }
}
