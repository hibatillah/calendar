---
name: pass9-sheet-pickers-logo
description: Pass 9 event sheet pickers/guests/send prompt, where they live, test traps, and the b-logo asset layout
metadata:
  type: project
---

Event sheet extras live in `app/sheet_extras.rs` (state, pick logic, save plumbing), `sheet_blocks.rs` (guest/call/link/scope rows), `sheet_popover.rs` (floating cards at window level), `sheet_pick.rs` (pure helpers), tests in `sheet_tests.rs`.

**Why:** the sheet card is clipped, so pickers render as a sibling layer in `shell.rs` (backdrop closes on outside click; Esc handled first in `escape_topmost`; Up/Down via `picker_key` before `event_menu_key`).

**How to apply:**
- Save goes through `submit_with_extras` (replaces `submit_with_reminders`); a calendar change on an existing event is `submit_move`, chained after the update by `start_pending_move` in `finish_write` (revision re-read from the snapshot; unverified against real Google).
- The sheet is now ~610 px tall: in 1050x680 tests a dragged card clamps to y <= 70, so drag tests use small y.
- Python edits: write script files with the Write tool; rtk-mangled heredocs corrupt long scripts. Use raw triple-quoted strings for Rust text.
- Logo: `assets/brand/mark.svg` is the master (white b on #202020 tile); tray icons are the b alone (dark/light), the tile vanishes on a dark taskbar. `brand.rs` was deleted; main.rs uses `gpui_kit::assets::AllAssets`.
