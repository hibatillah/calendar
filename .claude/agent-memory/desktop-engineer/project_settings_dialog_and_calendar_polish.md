---
name: settings-dialog-and-calendar-polish
description: Settings is a centred dialog (not a page); where calendar polish pieces live and what is still undone
metadata:
  type: project
---

Settings is a centred dialog (max 900x620) over the open app since 2026-12-07 (`settings_dialog` in app/settings.rs). The scrim covers the rail too, so a rail click closes it and stays in the open app; Ctrl+1/2 still switch apps.

**Why:** coordinator decision for the Calendar polish pass.

**How to apply:** new Settings tests use `settings-dialog` / `settings-dialog-layer` selectors and the real viewport (1920x1080 in tests), not the drawn size. Zones live in app/zones.rs, colours/default/reminders in app/colors.rs, recurring delete confirm in app/delete_confirm.rs. Pass 3 added reminders (app/reminders.rs), offline banner, tray multi-lead reminders, multi-select/hover/drag ghost (app/selection.rs). Still undone: spanning all-day pills, tentative/declined event kinds (no response status in the model), past-event hatch on blocks, Settings nav kept wider than the board (Mail/Privacy/Tray sections hold real settings).
