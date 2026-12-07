---
name: pass6-notion-panel-form
description: Pass 6 (Dec 2026) Notion-style palette, events panel, anchored form; non-obvious GPUI facts
metadata:
  type: project
---

Pass 6 added `app/upcoming.rs` (docked 300 px events panel), `app/form_place.rs` (event form anchored beside its block, header drag, edge dock), `theme.today`/`on_today`/`faint`, 240 px sidebar, week view up to 14 days with `MIN_DAY_COLUMN` 84, `Shell::dismiss_floating` as the one dropdown dismissal.

- A card with `.occlude()` hides the root's `on_mouse_move`/`on_mouse_up` from the pointer; a drag that starts inside it needs `window.on_mouse_event` (Capture phase) registered from a `canvas` paint closure while dragging.
- The event block reports its bounds to the form through a `canvas` prepaint writing an `Rc<Cell<Option<Bounds>>>` read next frame (`window.refresh()` only when it moved).
- Native screenshots (PowerShell PrintWindow of a spawned demo window) were denied again by the auto classifier; do not retry, list captures as unchecked.
- Primary-zone swap is drawn off: needs a stored primary zone in the service (sync-engineer).

**How to apply:** reuse these patterns for any new drag or anchored floating card.
