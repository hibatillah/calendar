---
name: pass10-flyout-redesign
description: Tray flyout redesign (312 px, header buttons, no footer, empty states) where pieces live and what is unverified
metadata:
  type: project
---

Flyout redesign lives in `crates/ui/src/app/agenda.rs`: `AgendaData::body()` picks Loading/NotConnected/NothingPlanned/QuietDay/Busy, `height()` sums fixed blocks (test compares it with the drawn `agenda-surface`). `main.rs::open_settings(page)` serves the gear and Connect Google; demo flags `--demo=quiet|signed-out|empty` with `--agenda` (empty keeps healthy accounts, clears events).

**Why:** owner-approved artboard, both themes via `p()`.

**How to apply:** `debug_bounds` needs `.debug_selector` on elements (ids alone are not found). Native screenshot capture (PowerShell CopyFromScreen) was denied by the auto-mode classifier again, so visuals are unverified; no tabular-nums or letter-spacing in GPUI here.
