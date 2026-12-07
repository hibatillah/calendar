---
name: ui-testing-notes
description: Non-obvious facts about GPUI headless tests and native capture in this repo
metadata:
  type: project
---

GPUI test windows are 1920x1080 regardless of the size passed to `context.draw`, so the week grid's 6 AM scroll offset is clamped when the grid is short. Position pointer events in tests from `app.scroll.bounds()` and `app.scroll.offset()`, never from a fixed row sum.

**Why:** the rail redesign shrank the hour (52 to 44 px) and a hard-coded y in `write_tests.rs` stopped hitting the event.

**How to apply:** any new geometry-dependent GPUI test reads the live scroll bounds first.

Screenshot capture of the running demo window (PowerShell PrintWindow) was denied by the auto-mode classifier in the phase 1 session, so native visual review stays a manual owner check unless the user allows it.
