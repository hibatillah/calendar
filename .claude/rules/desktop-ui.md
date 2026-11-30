---
paths:
  - "crates/ui/src/**/*.rs"
  - "assets/**/*"
---

# Desktop presentation

- The UI is Monochrome (`crates/ui/src/theme.rs`, oklch tokens, light and dark). Take every colour from the palette `p()`; the only literals are the Sunlight accent (`#F6B93B`), the window-close red and per-account colours. The brand-kit palettes in the design canvas are proposals only.
- Type is bundled Geist (400 body, 500 labels, 600 headings, `fonts::SANS`) and Geist Mono (`fonts::MONO`, shortcuts and micro-labels only), registered at start-up from `assets/fonts/` (SIL OFL, licence kept in `OFL.txt`). Take the family from `crates/ui/src/fonts.rs`, never a literal name or a 700 weight. Keep the UI compact.
- The logo is the "Corner sun" mark (`assets/brand/`, Ink and Paper from the palette, Sunlight `#F6B93B`). Use `brand::mark`; regenerate icons with `uv run scripts/build-brand-assets.py` after editing a master SVG. Sizes of 24 px and below use the small cut.
- Layout follows the approved canvas ("Option 6"): no title bar; the sidebar and the content column both run to the top edge; window controls float top-right; the logo button at the sidebar's top-left opens Settings; icon-only Calendar | Mail tabs sit at the sidebar's top-right (Ctrl+1, Ctrl+2; Ctrl+, opens Settings). Every empty part of a top row drags the window and every interactive element stops that drag.
- Settings is one dialog with left navigation and right content for both modules. Account connection, consent, disconnect and the Google OAuth client live there. The dialog and the event popover isolate scrolling and pointer events from the screen underneath.
- Calendar: events and calendars use their account's colour; the sidebar groups calendars by account with an account checkbox. Mail: All inboxes plus one inbox per account, sender tiles in the list, remote images always blocked.
- Mail renders the block/span model from `crates/mail`, never raw HTML. Sending and saving drafts stay disabled behind `SENDING_ENABLED` (`app/settings.rs`) until the first-release checks pass. Reader actions with no Gmail write path (read, archive, trash, star) are disabled for Gmail mail, never applied in memory only. A send is one attempt with its own `operation_id`; `SendError::Unknown` is shown and never retried with the same id.
- Every screen must be reachable without Google through `brief-ui --demo` (also `--demo=reconnect`, `--first-run`, `--mail`, `--settings=<page>`). Keep demo data in `demo.rs` only.
- Start the main window centred and windowed; verify layout at the minimum size (960 x 600) as well as after resizing.
- Preserve Windows tray behaviour. Report platform verification separately.
