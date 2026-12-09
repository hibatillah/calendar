---
name: account-avatars
description: Account profile photos (2026-12-09): where the URL and bytes live, how they reach the snapshot, what the desktop-engineer must wire and what is unverified
metadata:
  type: project
---

Picture URL: `accounts.picture` (set at sign-in, kept when a later sign-in reports none). Bytes: BLOB in `account_avatars` (own table, cascades with the account, encrypted with the cache). Fetched by `Syncer::refresh_avatars` after a sync round on the sync thread (service `Inner::refresh_avatars`), not part of the poll; one request and one account per call (8 s timeout, skipped while a job is queued); userinfo is re-asked daily (picture removed/changed shows without a reconnect); failures back off 1 h, 4 h, 24 h in memory; image header size must be <= 1024 px. UI API: `Snapshot::account_avatar(id) -> Option<&AccountAvatar { format: brief_google::ImageFormat, bytes: Arc<[u8]> }>`, data in `SnapshotExtras::avatars`.

**Why:** cheapest for GPUI and the privacy rule (cache is encrypted, a file under the data dir would not be); the UI still has to build `gpui::Image::from_bytes` once per `Arc` (use `Arc::ptr_eq`) and replace the "H" initial in Settings > account detail.

**How to apply:** `account_avatar` carries `cfg_attr(not(test), expect(dead_code))`; the desktop-engineer removes it when wiring. Fake servers in google and sync tests serve images through `serve_replies`/`Reply::Image`. `SignedIn::picture_known` decides whether a sign-in may replace the stored URL (no profile grant / foreign host: keep). Unverified against real Google: `=s128-c` suffix, no-redirect image hosts. See [[ui-struct-literals]].
