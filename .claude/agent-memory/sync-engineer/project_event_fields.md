---
name: event-fields-design
description: Design of the event sheet's extra fields (guests, repeat, Meet, move, suggestions) and what is only checked against fakes
metadata:
  type: project
---

Event sheet fields landed 2026-12-08 as one API (`EventExtras` + `Syncer::write_edit`, `MoveRequest`, `Syncer::read_series`); the docs are in `docs/google.md` under "Event fields".

Decisions that are not obvious from the code:
- A series master is never cached as an event (`write/edit.rs::Finishing::event`): its rule (with the master `etag`, which makes a whole-series write stale if Google's differs) goes to the `series` table and the calendar's sync token is dropped, both in the same transaction as the journal state (`finish_operation_across`); `EditOutcome::resync` makes the service run `sync_round` at once.
- After Google accepted a write, any storage error is `WriteError::Unknown` with the journal left open, never `Failed` (a retry would duplicate).
- A series patch sends only the text the user changed on the occurrence (`SeriesPatch`) and the guest change applied to the master's own list (`series_attendees`); an exception's own text never reaches the master.
- Organizer/self/room attendees (`Attendee::is_fixed`) are re-added by `merged_attendees` and never count as removed.
- A move is its own write (never combined with field edits), journaled with `operation_moves`, settled by reading both calendars.
- Details live in `events.details` JSON (NULL for the defaults); a missing column drops sync tokens once like reminders did.
- Suggestions are read on demand (`Handle::load_suggestions`, called when the sheet opens), not in `build_snapshot`; the snapshot shares them by `Arc`.

**Why:** UI types built by literal (`CalendarEvent`, `WriteRequest`, `Change`) could not grow, so everything new is beside them. See [[ui-struct-literals]].

**How to apply:** a new per-event field goes into `EventDetails` (model), the `fields` mask and `map_details` (google), and `EventParts`/`event_body`; keep `write/edit.rs` for checks that need no network. Unverified against real Google: Meet removal with `conferenceData: null`, the fields mask, the master patch without times, move source 404.
