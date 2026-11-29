---
paths:
  - "crates/ui/src/**/*.rs"
  - "assets/**/*"
---

# Desktop presentation

- The UI is Monochrome (`crates/ui/src/theme.rs`, oklch tokens, light and dark). Take every colour from the palette `p()`; the only literals are the Sunlight accent (`#F6B93B`), the window-close red and per-account colours. The brand-kit palettes in the design canvas are proposals only.
- Use the Windows system font (`Segoe UI Variable`); no font is bundled. Keep the UI compact.
- Layout follows the approved canvas ("Option 6"): no title bar; the sidebar and the content column both run to the top edge; window controls float top-right; the logo button at the sidebar's top-left opens Settings; icon-only Calendar | Mail tabs sit at the sidebar's top-right (Ctrl+1, Ctrl+2; Ctrl+, opens Settings). Every empty part of a top row drags the window and every interactive element stops that drag.
- Settings is one dialog with left navigation and right content for both modules. Account connection, consent, disconnect and the Google OAuth client live there. The dialog and the event popover isolate scrolling and pointer events from the screen underneath.
- Calendar: events and calendars use their account's colour; the sidebar groups calendars by account with an account checkbox. Mail: All inboxes plus one inbox per account, sender tiles in the list, remote images always blocked.
- Mail renders the block/span model from `crates/mail`, never raw HTML. Sending stays disabled behind `SENDING_ENABLED` until the first-release checks pass.
- Every screen must be reachable without Google through `brief-ui --demo` (also `--demo=reconnect`, `--first-run`, `--mail`, `--settings=<page>`). Keep demo data in `demo.rs` only.
- Start the main window centred and windowed; verify layout at the minimum size (960 x 600) as well as after resizing.
- Preserve Windows tray behaviour. Report platform verification separately.
