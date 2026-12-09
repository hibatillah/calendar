---
name: upcoming-events-list
description: How the calendar events list (Handle::load_upcoming) is built and the test pitfalls hit while adding it (2026-12-07)
metadata:
  type: project
---

The calendar events list reads ONE calendar from the local start of today to +1826 days on demand (`Google::events_in_window`, cap 500, 8 pages, orderBy startTime), stores it in `upcoming_state`/`upcoming_events` (own tables, never `events`), and the snapshot joins the synced cache window with the read's far events (`service/upcoming.rs`, `Snapshot::extras.upcoming`). Far events are `read_only` because `write.rs` needs a row in `events`.

**Why:** the sync cache is only -365 days to at least +365 days (window ends at +455, widened from -30/+180 on 2026-12-08) and a syncToken sync cannot take timeMin/timeMax; a separate store keeps pending edits and tokens untouched.

**How to apply:** a write marks the calendar's copy dirty (`mark_upcoming_dirty` in `run_write` and the event-colour job); a new write path must do the same. In tests, record the zone first (`align_cache_zone(&mut store, Some(Jakarta))`) or the first `refresh_upcoming` drops the seeded sync token; `Store::sync_state` errors on a NULL window, so seed with `store_full_sync`. The service test fake cannot tell GET from POST (only path and query+body), and `Inner::disconnect` cannot be run in tests (no data directory). `service/upcoming.rs` has `#![allow(dead_code)]` until the desktop-engineer wires the panel; remove it then. See [[tooling-gotchas]].
