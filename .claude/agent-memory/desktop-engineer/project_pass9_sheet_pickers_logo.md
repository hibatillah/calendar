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
- Logo (Dec 2026): owner wants the FULL calendar tile (red "Tue", white "6") at every size incl. tray; only `mark.svg` exists. `build-brand-assets.py` renders ALL ico frames full-bleed (viewBox cropped to tile 16..240; owner said icon looked small) and 16-48 px from `small_variant()` (bigger Tue, per-size strokes, 4x box-filter downsample; Lanczos caused dark halos); the tray reuses icon resource 1 (no light/dark glyphs). package-windows.sh honours CARGO_TARGET_DIR. `brand.rs` was deleted; main.rs uses `gpui_kit::assets::AllAssets`.
