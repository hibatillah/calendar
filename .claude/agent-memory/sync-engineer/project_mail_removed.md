---
name: mail-removed
description: Mail/Gmail was removed entirely (2026-12-09); what stayed on purpose and which cleanup is still in the code
metadata:
  type: project
---

Brief is a Google Calendar client only since 2026-12-09: `crates/mail`, `google/src/gmail`, the Gmail scope and grant check, the incremental consent, `store/mail.rs`, `sync/mail*`, `service/mail.rs`, `ConsentAttemptId`/`ConsentUpdate`, `Module` and the mail message key are deleted.

Left on purpose:
- `Store::open` runs `drop_mail_tables` (DROP TABLE IF EXISTS, children first) inside `add_missing_columns`; remove it once no old cache is left.
- `Error::AccessWouldShrink` stays for a lost Calendar permission; an old stored `gmail.modify` grant is ignored and never revoked.
- Consent no longer sends `include_granted_scopes` (its only purpose was keeping a Gmail grant).
- `brief_model::Account`/`Grants`/`AccountState` have no users outside model (they predate this); not deleted.

**Why:** the owner dropped Mail. **How to apply:** do not reintroduce mail types or frozen stubs; git history has the old code.
