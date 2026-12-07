---
name: sqlcipher-blocker
description: SQLCipher now builds on the owner's machine (workspace tests run it, checked 2026-12-07); the old Perl blocker no longer applies
metadata:
  type: project
---

Checked 2026-12-07: `bash scripts/cargo.sh test --workspace --features brief-ui/ui-tests` compiled bundled SQLCipher/OpenSSL and ran the encrypted-cache tests (log lines `sqlcipher_page_cipher: hmac check failed` come from the tests that open a damaged cache on purpose, not failures). The earlier blocker (only Git's MSYS Perl, `Can't locate Locale/Maketext/Simple.pm`, 2026-11-29) is gone on this host. A standalone `-p brief-sync` run does not unify the feature, so it still tests plaintext; use the workspace run for the encrypted path.

**Why:** the feature is on for the whole workspace through `brief-ui`.

**How to apply:** run the workspace test command, not only `-p brief-sync`, when a change touches the cache. See [[tooling-gotchas]].
