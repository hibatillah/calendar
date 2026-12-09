# Architecture

Calendar is a Windows desktop application made of two processes, a small tray process and a GPUI UI process, talking to the Google Calendar REST API directly. There is no backend service, no web client and no mobile client.

## Status

The app reads and writes Google Calendar through `brief-google` (blocking `ureq`) and `brief-sync` (SQLite cache, no async runtime). **Implemented, not verified against a real Google account**: everything is tested against fake HTTP only. Reminders, new-mail toasts, start with Windows and close-to-tray are built in the tray and UI but have not been checked on a real desktop.

Mail (Gmail history sync, bodies, send, new-mail events, encrypted cache, data migration) is implemented in `brief-google`, `brief-sync` and `service.rs` and tested against fakes only; the Mail screens read `Snapshot::mail` through a Gmail `MailSource` (`crates/ui/src/mail/mod.rs`): the list comes from the snapshot, a body is requested with `load_message_body` when a message opens, an account without the Gmail grant offers Add Gmail access (`connect_mail`) and an ended grant offers Reconnect. Compose is wired to `send_mail` and `save_mail_draft`, each click a new `operation_id`; `SendError::Unknown` keeps the form open and the next send is a new attempt, never a retry of the same id. Sending and saving drafts stay off behind `SENDING_ENABLED` in `app/settings.rs` (flip that one constant after a real-account test). Read, archive, trash and star have no Gmail write path yet, so for Gmail mail the buttons and shortcuts are off and opening a message does not mark it read; only the demo source keeps them in memory.

What the desktop does today: `service.rs` starts one sync thread (the `brief-sync` scheduler, always in `WindowOpen` mode because the process exists only while its window is open) and publishes cached events to the UI before the first network call, then after every sync. Settings connect an account (browser consent on a short-lived thread, five-minute timeout, cancel, duplicate account refreshes the stored credential) and disconnect it (credential, cached rows, then a best-effort revoke). The views write through `Handle::write` (create, edit, move, resize, delete; the write path is in `brief-sync`, tested against fakes only). Edits are overlaid on the snapshot at render time (`app/writes.rs`), so a background snapshot never overwrites a pending edit and a failure just drops the overlay. Avatars are initials.

The cache covers at least now-365 days to now+365 days (the window ends up to 90 days further, see `docs/google.md`); the calendar events list (a calendar row's panel) goes further with `Handle::load_upcoming`, a bounded on-demand read of one calendar from today to five years ahead (see [Google](google.md#upcoming-events-of-one-calendar-syncerrefresh_upcoming-handleload_upcoming)), stored apart from the sync cache. When the displayed week or month reaches outside that range the view says so ("Only X to Y is downloaded. An empty day outside it is unknown, not free."); it never shows an unsynced date as an empty, healthy one. Refresh failures keep the saved events and name the account and the reason; a build without OAuth credentials says "Sign-in is not configured in this build."

`brief-sync` layout: `store.rs` (rusqlite cache: accounts, calendars with `sync_token` and covered window, events with ETag, operation journal in `store/journal.rs`), `store/cipher.rs` (open, SQLCipher key, plaintext upgrade, rebuild, legacy import), `store/mail.rs` (labels, history cursor, message rows, bodies, send journal), `sync.rs` (`Syncer`: calendar list, bounded full sync, incremental sync, 410 resync), `sync/write.rs` and `sync/write/edit.rs` (event create, update, delete, move: journal, `If-Match`, settling unknown outcomes; the extra fields a save carries and whole-series edits; see [Google](google.md#writes-brief-syncsyncwrite) and [Event fields](google.md#event-fields-brief-syncsyncwriteedit-handlewrite_event)), `store/event_edits.rs` (kept series rules, journaled move destinations) and `store/suggestions.rs` (guests and places of past events), `sync/upcoming.rs` and `store/upcoming.rs` (the on-demand long-range read of one calendar and its own cache tables; no sync token, no schedule), `sync/mail.rs` and `sync/mail/send.rs` (Gmail history sync, bodies, send and drafts; see [Google](google.md#gmail)), `migrate.rs` (the one-time move from the former `Calendar` folder), `scheduler.rs` (`run`: poll interval and trigger rules on one thread). The Credential Manager vault, the DPAPI cache key (`key.rs`) and the migration rules (`migrate.rs`) are in `brief-platform`. It uses `rusqlite` 0.43 with the `bundled` feature (no system SQLite is available to link on Windows; about 1.1 MB added to the release binary, measured on a probe executable with the repository's release profile); the `sqlcipher` feature (on for the whole workspace) swaps in bundled SQLCipher and OpenSSL (size not measured). The cache window and `syncToken` design is in [Google](google.md#cache-window-and-sync-tokens-brief-sync).

`brief-google` layout: `lib.rs` (config, errors, blocking client), `sign_in.rs` (PKCE, loopback listener, browser launch, Calendar and incremental Gmail consent), `auth.rs` (token exchange, refresh, revoke, permissions, Gmail grant check), `api.rs` (calendar list, `syncToken` event reads, conditional writes), `mapping.rs` (Google ↔ `CalendarEvent`), `gmail/` (Gmail REST calls and Gmail ↔ `brief-mail` mapping), `tests/` (fake HTTP server and flows). It uses `ureq` 3 (`rustls`, `json`; blocking, no async runtime), so the sync engine runs on one plain background thread; no async runtime is a direct dependency (`tokio` is in the lockfile only through GPUI).

## Target runtime shape

```text
UI process: GPUI window ◄── snapshots (async channel → Model entity) ──┐   tray process: tray icon + menu
     │ commands (Handle)                                    │        │ starts the UI with an argument
     ▼                                                      │        ▼
 service.rs (Handle + sync thread) ─────────────────────────┴──► sync engine (one plain background thread, blocking HTTP)
                                      │            │
                          brief-google      store (SQLite cache, sync tokens, journal)
                          REST + OAuth         Credential Manager (refresh tokens)
```

- OAuth 2.0 authorization-code flow with PKCE and a loopback redirect on `127.0.0.1`. Refresh tokens live in Windows Credential Manager, access tokens in memory only.
- Reads use `events.list` with `syncToken` after the first full sync. A `410 Gone` clears that calendar's token and triggers a full resync. Writes use stable event IDs, operation ids and ETags (`If-Match`); they run on the sync thread (`Handle::write` queues a request and wakes the scheduler with `Message::Run`), the result arrives as `Update::Write`, and unknown outcomes appear in `Snapshot::pending` until the next sync settles them.
- `events.watch` is not used: it needs a public HTTPS endpoint. Sync is polled.
- The UI never performs network or database I/O. It shows cached data first and re-renders when a sync result arrives.

### Sync triggers

| State                         | Behavior                                              |
| ----------------------------- | ----------------------------------------------------- |
| Window open                   | Poll every 30–60 s                                    |
| Window closed, tray process only | Tray polls every 5 min; skipped while the UI process runs |
| Window opened, window focused, tray "Sync now" | One immediate sync                          |
| Sync finished a few seconds ago | Skip the trigger                                    |
| Sync already running          | Join it; never start a second one                     |
| Event write queued            | Runs on the same thread at once, ahead of the next poll |

Intervals are initial values to tune against measured request volume and battery impact.

### Two processes

`brief.exe` is always running: tray icon, menu, one worker thread and no GPUI, no async runtime and no timers. The worker blocks until the next poll (every 5 minutes while the window is closed; it applies the scheduler's rules itself because `brief-sync`'s scheduler cannot wake for a reminder) or the next reminder, polls Calendar and then Gmail, and refreshes the menu from the cache. It starts `brief-ui.exe` next to itself on demand: `--agenda` (left click), no argument (Open Brief), `--new-event`, `--new-message`, `--settings`. The right-click menu is Open Brief, New event, New message, the next event, Sync now with the last sync time, Settings and Quit Brief; Pause notifications of the design has no backend and is left out. The UI process owns syncing while it runs and exits when its last window closes, which releases all GPUI memory; GPUI does not hide windows on Windows, so close-to-tray was not an option. Each process holds a named mutex (`brief-sync::instance`): a second UI process only focuses the first one's window, and before every poll the tray checks the UI's mutex and skips the sync (it still re-reads the cache for the "Next" item and tooltip). Cross-process safety is SQLite WAL with short transactions; there is no other IPC. A UI started by hand without the tray works the same; nothing then shows a tray icon until `brief.exe` runs. Memory numbers are under [Measured memory](#measured-memory).

**Tray click.** A left click opens the flyout, a right click the plain menu (`tray-icon` and muda). `tray-icon` drops every mouse event of an icon whose position Windows cannot report, which is the case while the icon sits in the hidden overflow area (the Windows 11 default for a new icon), so a left click there did nothing. The tray therefore subclasses the icon's hidden window (`SetWindowSubclass`, the crate is pinned because the message number `WM_USER_TRAYICON` is private) and starts `brief-ui.exe --agenda` on `WM_LBUTTONUP` itself, after `AllowSetForegroundWindow` so the flyout can take focus. The flyout (`app/agenda.rs`, the canvas "Tray flyout", 340 px wide, near the cursor) is the shell in `agenda_only` mode in a pop-up window: the date and week strip, today's events from the cache only (all-day events follow the tray preference, "+N more" past four), the three newest unread Inbox messages across accounts from `Snapshot::mail`, then New event and Open. The window takes its content's height (at most 620 px, kept above the tray; `platform::fit_flyout`). It closes once it has been active and loses focus (not in the demo, so it can be captured), and with a UI process already running the request is forwarded and the flyout opens in that process; it never ends the tray. `brief-ui --demo --agenda` shows it with sample data.

**Toasts.** The tray shows them through WinRT `ToastNotificationManager` under the AppUserModelID `app.brief.Brief`: the process sets it on itself, writes the display name under `HKCU\Software\Classes\AppUserModelId\app.brief.Brief`, and the installer's Start-menu shortcut carries the same id as the `System.AppUserModel.ID` shortcut property (icon and name). Clicks arrive in the running tray, which starts the UI: a mail toast with `--mail-message=<message_key>` (the UI opens that message once the cache lists it), a burst of more than three messages with `--mail`, a reminder with no argument. Only those launch arguments are accepted. A UI process that is already running (a main window or only the agenda popup) does not start a second one: the new process sends its allow-listed arguments to the running one in a `WM_COPYDATA` message to a hidden message-only window (class `app.brief.UiControl`), which shows the main window and opens Settings, Mail or the message. The toast icon is `brief.ico` next to the executable (the `IconUri` value), and the tray's Quit item reads "Quit tray (window stays open)" while the window is open. The tray reads `preferences.json` (`reminders`, `mail_toasts`, `start_with_windows`) each time it wakes. Reminders fire from the cache at a fixed 10 minutes before timed events (the cache does not carry Google's per-event reminder settings yet) until 5 minutes after the start, once each: shown reminders are kept in `reminders-shown.json` so a restart does not repeat them. New-mail toasts come from the tray's own Gmail poll, so they appear only while the window is closed (the window syncs by itself while it is open and shows the new mail in the list instead). The first sync of an account never toasts.

**Start with Windows and close-to-tray.** The preference writes or removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Brief` (the quoted path of `brief.exe`, so only the tray starts). The UI asks the tray executable to do it (`brief.exe --autostart=on|off`), and the tray reconciles the value with the preference when it starts. Closing the UI window always ends the UI process (the tray keeps running, which is close-to-tray); with *Keep running in the tray* off the UI also runs `brief.exe --quit`, which posts a quit message to a hidden message-only window of the tray (class `app.brief.TrayControl`). The tray's own agenda popup never ends the tray.

## Repository layout

```text
calendar/
├── Cargo.toml                  workspace: members = ["crates/*"], release profile
├── crates/
│   ├── tray/                   brief.exe: tray icon, menu, idle sync (no GPUI)
│   ├── ui/                     brief-ui.exe: the GPUI UI
│   │   └── src/
│   │       ├── main.rs         startup, single instance, launch flags (--demo, --settings, ...)
│   │       ├── app.rs, app/    Shell: chrome, sidebar, settings, accounts, setup, mailbox,
│   │       │                   compose, calendar views, gestures, editor, write overlay
│   │       ├── mail/           mail view state, MailSource trait (empty and demo sources)
│   │       ├── theme.rs, widgets.rs   Monochrome palette, shared elements
│   │       ├── demo.rs         sample accounts, events and mail for --demo
│   │       ├── platform.rs     window placement, focus an existing window, Windows-only APIs
│   │       └── service.rs      channel bridge between UI and sync engine
│   ├── calendar/               domain types, time rules and event layout (no GPUI/HTTP/storage)
│   ├── mail/                   mail domain and reader render model (no GPUI/HTTP/storage)
│   ├── model/                  shared account, module and colour types
│   ├── platform/               data folder, settings.json, logging, instance mutexes, credential vault
│   ├── google/                 Google REST client, OAuth/PKCE, token refresh,
│   │                           Google ↔ core mapping. No GPUI, no storage.
│   └── sync/                   SQLite cache, sync tokens, operation journal,
│                               sync engine and scheduler
├── assets/brand/               logo masters (SVG), generated .ico files
├── assets/fonts/               bundled Geist and Geist Mono subsets, OFL licence
├── installer/windows/          WiX MSI authoring + Run-Calendar.cmd launcher
├── scripts/                    plain Bash only (cargo, start, dev-desktop, package-*, test-*)
├── docs/                       architecture, google setup
├── .github/workflows/          ci.yml, release.yml
├── .claude/                    rules and agents
└── AGENTS.md
```

`brief-google` and `brief-sync` are separate from `crates/ui` so they test with a fake HTTP server and in-memory SQLite, and so the calendar, mail and model crates stay free of GPUI, HTTP and storage.

## Measured memory

Release build, 60 s after start, median of 3, no Google account, `scripts/measure-memory.sh`, 2026-11-27:

| State | Working set | Private |
| --- | --- | --- |
| Tray process idle | 11.1 MiB | 1.9 MiB |
| UI process, window open, idle | 55.3 MiB | 68.9 MiB |

Not measured yet: the UI after a sync with real data (now including a mail cache of up to a few hundred message rows and the SQLCipher page cache when that feature is on), and the tray after the UI window was closed. Mail adds no thread and no timer: it runs on the existing sync thread after each calendar poll.

## Remaining work

Verify connect, sync, writes and disconnect with a real Google account (checklists in [Google](google.md) and [Contributing](../CONTRIBUTING.md)), then Gmail read, send and drafts, then the toast, Start with Windows and close-to-tray checks below. The cache now holds each event's `reminders` and each calendar's default reminders (see [Google](google.md#reminders-and-the-offline-state)), but the tray still toasts at a fixed 10 minutes until it reads them (`CalendarDefaultReminders::lead_minutes` is the one call it needs), and Gmail needs write paths for read, archive, trash and star.

## Calendar settings kept by Brief

`calendar-preferences.json` (data folder, `brief-platform::calendar_preferences`, types in `brief-model::CalendarPreferences`) holds what Google does not: the ordered extra display zones (IANA id and label; the primary zone stays the Windows zone), each account's default calendar, the calendars whose reminders are off (absent means on) and the colours chosen in Brief. It is a file of its own because the UI rewrites the whole of `preferences.json` and would drop fields it does not know. `service/calendar_settings.rs` changes it in memory at once, a short-lived thread writes it (temporary file, rename; one lock keeps saves in order) and publishes a snapshot; the tray only reads it. The snapshot carries it as `Snapshot::extra_zones`, `calendar_extras`, `account_extras` and `event_color_ids`, kept off `CalendarView` and `AccountView` so those types keep their shape. Disconnecting an account removes its entries.

## Diagnostics

Nothing leaves the machine except calls to Google; there is no remote logging or analytics. `crates/platform/src/logging.rs` (used by both processes) writes `tracing` events to a size-capped local file under `%LOCALAPPDATA%\Brief\logs` (`BRIEF_LOG_DIR` overrides it). Logs never contain tokens, consent URLs or event content.

## Time and identifiers

Calendar types use Chrono + chrono-tz. Named-zone conversion is explicit; nonexistent and ambiguous local times produce errors. Events store UTC instants and a named zone. All-day values use midnight boundaries in the display zone (the Windows system zone, recorded in the cache and shared by the window and the tray; see docs/google.md) with an all-day flag, preserving Google's exclusive end dates. Account-prefixed identifiers keep shared calendars from different accounts separate.

## UI module map

`app.rs` owns state and lifecycle; `app/shell.rs` composes the window as sidebar and content column (no rail). `app/modules.rs` is the app registry: each app (Calendar, Mail) is one `AppModule` entry with its sidebar, header (`AppHeader`: title, meta, controls, primary action) and content functions, so a new app adds a file and one entry (plus a `brief_model::Module` variant) without touching the others. `app/chrome.rs` draws the 50 px header and the window controls and owns the drag rules; `app/calendar_page.rs` is the Calendar header and column header, `app/mailbox.rs` and `reader.rs` the Mail pages. Settings is a page of the same window, not a dialog: while `settings_open` the shell swaps the open app's sidebar, header and content for `settings.rs`'s menu (224 px: search, App, Calendar, Mail, Accounts with colour dots and a sign-in mark, Google access, a plus to add one), the section title and description, and a centred 680 px column of grouped cards (`setting_group` and `setting_row` in `widgets.rs`). Two- and three-value choices are segmented controls; no setting needs a dropdown yet. Rows that need a backend (cache size limit) are drawn disabled with a reason. Mail is frozen and has no entry point. The Turn on Mail step (`consent.rs`) is a modal over the page. First launch (`setup.rs`) is the same page in setup mode: when no account exists and `first_run_done` is unset (decided after the first real snapshot, never from the empty start value), the window opens on Google access with a "Welcome to Brief" card and three steps (client, sign in, apps) derived from the snapshot and the sign-in state; `Shell::setup_locked` keeps the calendar behind the dialog and `switch_module` refuses until an account exists. Draft requests from the tray menu also wait for that first snapshot. The tray flyout (`agenda.rs`) shows the date with the Calendar sync status, Today and Tomorrow with colour bars, New event and Open Brief (no Mail section while Mail is frozen); it paints its own surface over the whole window and `fit_flyout` shrinks the window to the content. `app/navigation.rs`, `details.rs` (event popover), `editor.rs` (create and edit form), `gestures.rs` (drag to move, resize, create), `writes.rs` (pending placement and write outcomes), `notices.rs` (empty, stale and outside-the-cache messages), `timeline.rs`, `sidebar.rs`, `settings.rs`, `working_hours.rs` (the Working hours page, stored in `preferences.json`, and the gutter bar that marks them in the week grid), `accounts.rs` and `agenda.rs` own their interactions and rendering. `service.rs` (commands, sync and sign-in threads, `Model`), `service/snapshot.rs` (cache to view types) and `service/event_fields.rs` (event-sheet reads and the series, move and extra-field writes) sit below the views; the views copy the shared `Model` entity when it changes and send commands through `service::Handle`. Shared element builders live in `controls.rs`; headless interaction tests are in `app/tests.rs`, `app/write_tests.rs` and `app/working_hours_tests.rs`.
