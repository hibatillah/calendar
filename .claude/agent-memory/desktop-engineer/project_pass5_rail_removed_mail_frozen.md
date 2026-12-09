---
name: pass5-rail-removed-mail-frozen
description: Pass 5 removed the rail and moved the window to the V4 board layout; Mail was later deleted entirely (Dec 2026); flyout is Calendar only
metadata:
  type: project
---

Rail is gone; sidebar is 268 px on the window edge with search, New event (id `new-event`), Settings (`sidebar-settings`) and help in the footer; the avatar (`account-avatar`) and view dropdown (`view-button`, `view-menu`) are in the top bar. `rail_locked` is now `setup_locked`. On 2026-12-09 the owner had Mail deleted entirely: no Mail code, `modules.rs`, `Module` enum or `switch_module` remain (`Shell::show_calendar` replaced it), and the Gmail scope is no longer requested.

**Why:** the user saw no visual change after Pass 4 because features were added onto the rail layout.

**How to apply:** Brief is calendar-only; do not reintroduce Mail or an app switcher; test selectors `rail-*` no longer exist. The tray flyout (`agenda.rs`) has no Mail section, paints its own popover surface at the root (the white block came from unpainted window area while the window was taller than the content) and exposes `agenda-surface` for height tests.
