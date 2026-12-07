---
name: gpui-deferred-in-tests
description: gpui `deferred()` elements panic ("ArenaRef after Arena cleared") when a test mixes context.draw with notify-driven redraws
metadata:
  type: feedback
---

Do not use `deferred(...)` for popovers in this app: a `#[gpui::test]` that calls `context.draw` and then triggers a click or notify panics with "attempted to dereference an ArenaRef after its Arena was cleared". Place floating layers as later absolute siblings (root-level overlay or the last child of the column) instead.

**Why:** hit in the Calendar polish pass; replacing `deferred` with last-child absolute layers fixed it.
**How to apply:** new popovers and menus go in `app/overlays.rs` style: transparent backdrop plus absolutely positioned card, drawn after the content. `debug_bounds` takes a `&'static str`, so test selectors must be literals.
