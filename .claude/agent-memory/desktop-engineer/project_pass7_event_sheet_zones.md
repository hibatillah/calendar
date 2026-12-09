---
name: pass7-event-sheet-zones
description: Pass 7 (Dec 2026) event sheet, snap zones with spring, header/sidebar/settings restyle; test-window layout quirks
metadata:
  type: project
---

`app/event_sheet.rs` (`EventSheet`) replaced editor.rs and the details popover: one card for new and existing events; a selected event without a sheet gets one in `Shell::ensure_sheet` (called from render). Snap zones, spring and docking live in `app/form_place.rs` (`snap_zones`, `active_zone`, `spring`, `FormAnim`); previews are `snap-zone-left/right` drawn by `snap_zone_previews`.

- In a gpui test window `scroll.bounds()` and `window.viewport_size()` are 1920x1080 while `draw` lays out at the drawn size: tests that compare against zones must call `context.simulate_resize(size(px(1050.0), px(680.0)))` first, then everything agrees.
- `debug_bounds` needs `.debug_selector`; ids alone are not enough (add one to every button a test clicks).
- Python edits through `uv run python -c "..."` in bash: backticks and quotes inside the string get eaten, and `open()` defaults to cp1252 on Windows (non-ASCII literals like the middle dot got written as invalid UTF-8). Write scripts to the scratchpad and always pass `encoding="utf-8"`.
- The user's reference is Notion Calendar; the removed things: account avatar, 46 px title row, uppercase settings labels, button shadows.

**Why:** the user compared the app with Notion screenshots and asked for an exact match.
**How to apply:** extend the sheet by adding rows through the `inert` or `sheet_field` helpers inside `sheet_view`, never a second card.
