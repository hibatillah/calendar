---
name: pass5-rail-removed-mail-frozen
description: Pass 5 removed the rail, froze Mail (code compiles, no UI entry) and moved the window to the V4 board layout; flyout is Calendar only
metadata:
  type: project
---

Rail is gone; sidebar is 268 px on the window edge with search, New event (id `new-event`), Settings (`sidebar-settings`) and help in the footer; the avatar (`account-avatar`) and view dropdown (`view-button`, `view-menu`) are in the top bar. Mail stays in MODULES but `switch_module` refuses it; `rail_locked` is now `setup_locked`.

**Why:** the user saw no visual change after Pass 4 because features were added onto the rail layout.

**How to apply:** do not add Mail entry points; test selectors `rail-*` no longer exist. The tray flyout (`agenda.rs`) has no Mail section, paints its own popover surface at the root (the white block came from unpainted window area while the window was taller than the content) and exposes `agenda-surface` for height tests.
