---
name: tray-flyout-white-block
description: Root cause and fix of the white block in the real tray flyout, plus the fixed-height flyout design
metadata:
  type: project
---

The real flyout process starts with `snapshot_loaded == false` (the demo preloads it), so the window opened at 620 px with only header and footer, the cache snapshot arrived a few ms later, the content grew and `fit_flyout` resized the HWND (deferred SetWindowPos). WM_SIZE only resizes the swap chain (gpui-fast-windows `handle_size_change`, `ResizeBuffers`); the new area holds nothing until a frame is drawn into it, which shows as white. GPUI's `bounds_changed` calls `refresh()`, but only when `invalidator.not_drawing()`, so a resize that lands in a drawing window can lose the redraw. Not reproduced natively (no live capture); this is read from the gpui-fast-windows source.

Fix: every flyout block has a fixed height (`app/agenda.rs`, `AgendaData::height`), `open_agenda` waits (at most 0.6 s) for the first snapshot and opens at `flyout_height_for`; any later resize goes through `fit_flyout`, which now calls `window.refresh()` and `RedrawWindow(RDW_INVALIDATE | RDW_UPDATENOW)` after SetWindowPos. Test: `the_flyout_height_estimate_equals_the_drawn_surface`.

**How to apply:** when adding a block to the flyout, give it a fixed `h()` and add it to `AgendaData::height`, or the estimate and the drawn surface diverge.
