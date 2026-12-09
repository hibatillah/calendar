//! Account profile photos for the snapshot. The sync thread downloads them (`Syncer::refresh_avatars`)
//! into the cache; here they are read back and shared, so a snapshot costs one status read per
//! account and the image bytes are loaded again only when an account's photo changed.

use super::*;
use brief_google::ImageFormat;

/// An account's profile photo, ready for the UI to decode. Read it with
/// [`Snapshot::account_avatar`]; an account without one (not fetched yet, none, offline) answers
/// `None` and the view keeps the initial letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountAvatar {
    pub format: ImageFormat,
    /// The encoded picture (about 128 px square, a few kilobytes). The same allocation is shared
    /// by every snapshot until the photo changes, so `Arc::ptr_eq` tells an unchanged photo.
    pub bytes: Arc<[u8]>,
}

/// What `Inner` keeps between snapshots: the photo and the URL it was read for.
pub(super) struct KeptAvatar {
    source_url: String,
    avatar: AccountAvatar,
}

impl Snapshot {
    /// The profile photo of an account by `AccountView::account_id`.
    pub fn account_avatar(&self, account_id: &str) -> Option<&AccountAvatar> {
        self.extras.avatars.get(account_id)
    }
}

impl Inner {
    /// Adds the photos of the snapshot's accounts. A cache that cannot be read keeps what was
    /// shown before; an account that left the snapshot (disconnected) drops its photo.
    pub(super) fn attach_avatars(&self, snapshot: &mut Snapshot, store: &Store) {
        let mut kept = self.avatars.lock().unwrap();
        let mut current = HashMap::new();

        for account in &snapshot.accounts {
            let account_id = &account.account_id;
            let status = match store.avatar_status(account_id) {
                Ok(Some(status)) if status.has_image => status,
                Ok(_) => continue,
                Err(_) => {
                    if let Some(previous) = kept.remove(account_id) {
                        current.insert(account_id.clone(), previous);
                    }
                    continue;
                }
            };
            if let Some(previous) = kept.remove(account_id)
                && previous.source_url == status.source_url
            {
                current.insert(account_id.clone(), previous);
                continue;
            }

            let Ok(Some((source_url, bytes))) = store.avatar_image(account_id) else {
                continue;
            };
            let Some(format) = ImageFormat::sniff(&bytes) else {
                continue;
            };
            current.insert(
                account_id.clone(),
                KeptAvatar {
                    source_url,
                    avatar: AccountAvatar {
                        format,
                        bytes: bytes.into(),
                    },
                },
            );
        }

        snapshot.extras.avatars = current
            .iter()
            .map(|(account_id, kept)| (account_id.clone(), kept.avatar.clone()))
            .collect();
        *kept = current;
    }
}
