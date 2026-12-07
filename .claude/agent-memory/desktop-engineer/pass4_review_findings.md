---
name: pass4-review-findings
description: How Pass 4 interaction-review fixes were verified (test window resize, selector tricks, layering) and where each lives
metadata:
  type: project
---

Dimmed layers: `modal_chrome()` is the last root child whenever settings, a dialog, consent or compose is up; cards are sized to stay below `HEADER_HEIGHT` (centred tests still hold). Settings height = min(620, viewport - 2*44).

**Why:** `centered_dialog` covers the full window, so the header controls were dead under it.

Testing: `VisualTestContext::simulate_resize(960x600)` makes `window.viewport_size()` real; `debug_bounds` needs `&'static str` (use `Box::leak(format!(..).into_boxed_str())` for dynamic names, or a dynamic `debug_selector(move || format!(..))` to assert text, as `mini-month-<Month Year>`). Review regressions live in `crates/ui/src/app/review_tests.rs`.

Tray: reminder keys are FNV-1a of event id|start|lead (stable on disk, no titles); `last_synced` comes from `Store::last_successful_sync`.

See [[project-settings-dialog-and-calendar-polish]] and [[feedback-gpui-deferred-in-tests]].
