---
name: ui-struct-literals
description: Which shared types the UI builds with full struct literals, so adding a field breaks crates/ui files the sync-engineer may not edit
metadata:
  type: feedback
---

When a backend task must not touch other `crates/ui` files, do not add fields to these types (checked 2026-12-07): `CalendarView` (literals in demo.rs, tests), `AccountView` (demo.rs), `brief_google::Permissions` (demo.rs, tests), `CalendarEvent` (many UI files), `brief_google::GoogleEvent` (tray tests, only `color_id: None` style fixes), and the `brief_sync::Change` / `OperationKind` enums (UI matches them exhaustively in `app/writes.rs`).

Also `brief_google::Calendar` (literal in `app/writes.rs`): per-calendar data (default reminders) went into a new `CalendarEntry` returned by `list_calendars` instead. A new `GoogleEvent` field needs `field: None` in two tray test fixtures (`reminders.rs`, `summary.rs`) and the service test helpers; a one-line `Edit` there was allowed, but a Python script rewriting tray files was refused by the permission classifier, so bigger tray wiring is described for the desktop-engineer, not done.

**Why:** the desktop-engineer owns those files and the sync-engineer was told not to edit them; a new field breaks `brief-ui` compilation and with it every service test.

**How to apply:** put new view data on `Snapshot` (always built with `..Default`), boxed in `Snapshot::extras` because a bigger `Snapshot` trips `clippy::large_enum_variant` on `Update`. Add new request types and new `Handle` methods instead of new `Change` variants. Unused API for a later UI step needs `#[allow(dead_code, reason = ...)]` (bin crate, `-D warnings`). See [[tooling-gotchas]].

Update 2026-12-08: `GoogleEvent` gained `details: EventDetails` (5 fixtures got `details: Default::default()` by `sed` on line ranges: `sync/src/sync/tests.rs`, tray `reminders.rs`/`summary.rs`, two service test helpers). `service::QueuedWrite` became an enum (`Edit { request, extras }`, `Move`); the test literals in `service/tests/{reminders_and_offline,upcoming}.rs` were updated.
