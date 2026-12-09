# Contributing

Keep identifiers explicit: `event_id`, `calendar_id`, `operation_id`. Use Rust formatting and the checks below. Keep changes local unless publishing is explicitly requested.

After the initial repository bootstrap, make every change on a feature branch and open a pull request into `main`. Let CI finish and resolve failures before merging. Do not push changes directly to `main`. Creating a PR does not authorize merging it.

Brief is a Windows-only Google Calendar desktop app that talks to Google directly. There is no backend, web or mobile client. See [architecture](docs/architecture.md) for the layout. Sync and event writes are tested against fakes only; live behavior with a real Google account is not yet verified.

## Where changes belong

- `crates/model`: shared account, module and colour types, the Google event colour palette and the calendar preference rules (extra zones, default calendar, reminders). No GUI, HTTP or storage.
- `crates/calendar`: domain types, validation and time rules, plus `layout` (pure event placement and overlapping columns). No GUI, HTTP or database dependency.
- `crates/platform`: data folder, settings file, `calendar-preferences.json` (read by the tray, written by the window's service), local logger, instance mutexes, the credential vault (Windows Credential Manager, in-memory stand-in elsewhere), the DPAPI cache key and the rules of the one-time data migration. Keep Windows code behind target gates.
- `crates/ui/src/app.rs`: the root `Shell` (Settings dialog, first-launch setup); `crates/ui/src/app/`: one file per part (chrome, sidebar, settings, accounts, setup, calendar views, zones, colours, delete confirmation, event sheet, command bar, gestures, writes). `theme.rs`: Monochrome palette; `widgets.rs`: shared elements; `demo.rs`: sample data for `--demo`.
- `crates/tray`: the always-running `brief.exe` (tray icon, menu, idle Calendar sync, reminder toasts, the Start with Windows entry, quit on request). No GPUI. It starts the UI process, reads the cache and the few preference fields it needs.
- `crates/ui/src/platform.rs`: window placement and focusing an existing window. Keep Windows imports behind target gates.
- `crates/ui/src/service.rs` and `service/`: bridge between the UI and background work (commands, sync thread, sign-in and disconnect threads, snapshots). Network, database and credential-vault work never runs on the UI thread. Tests use an in-memory cache, a fake HTTP server and a test-owned Credential Manager service.
- `crates/platform/src/logging.rs`: local file logger shared by both processes. Nothing is sent anywhere except to Google.
- `crates/google`: Google OAuth (PKCE, loopback), token refresh, the Calendar REST client and the mapping to core models. Blocking HTTP; no GUI, storage or async runtime. Tests use a local fake HTTP server.
- `crates/sync`: SQLite cache (optionally SQLCipher), sync tokens and history ids, write and send journals, sync engine, poll schedule and the legacy-data import. Blocking; no GUI or async runtime. Tests use in-memory or temporary SQLite, a fake HTTP server and test-owned Credential Manager services. All storage code lives here.

## Testing

Use ordinary Rust tests for calendar mathematics and `#[gpui::test]` with `TestAppContext` for GUI state transitions. Tests must use isolated memory databases or test-owned files, never the running app's database. Provider tests use fake HTTP endpoints, not Google.

Add cases for behavior that can lose or misplace time: overlap clusters, midnight, leap dates, DST gaps/repeated hours, stale writes and repeated operation IDs. Test requested behavior rather than implementation details.

The tray flyout needs these manual checks at 100 %, 125 % and 150 % display scaling, with the icon in the overflow area and pinned to the taskbar, and a taskbar on each edge: a left click shows the flyout next to the icon with the sample or real events (and the quiet-day, nothing-planned and not-connected states from `--demo=quiet|empty|signed-out --agenda`, in light and dark), its refresh, Settings and Open Brief buttons work, a click elsewhere closes it, a right click shows the menu, and neither ends the tray. Only 125 % with the icon in the overflow area and pinned was checked.

Toasts, Start with Windows and close-to-tray need these manual checks on Windows (none done yet): an event 10 minutes away toasts once, not again after quitting and restarting `brief.exe`; a click on a reminder toast opens the window; the toast shows the Brief name and icon both from the installed shortcut and from a build run out of a folder; the Run value appears and disappears with the preference and starts only the tray at sign-in; closing the window with *Keep running in the tray* on leaves the tray icon, and off removes it; the tray's agenda popup closing never removes the tray.

Before declaring native UI work verified, check opaque header/sidebar colors, minimize/maximize/restore, resized layouts, drag/resize cancellation, offline event viewing, and tray activation/quit. Compilation and headless tests do not prove native appearance.

Event writes need these manual checks with a real account (none done yet): create by dragging an empty slot and with New; edit and delete from the event sheet; drag to move and resize (placement stays while saving, returns on failure, offline attempt shows the reason); a read-only calendar and a birthday refuse edits; one occurrence of a recurring event can be edited; the event sheet and its pickers scroll without moving the timeline, stay inside the grid and keep their buttons clickable at 960 x 600; date and time fields align with the grid; a write cut off by quitting shows as pending after restart.

## Logs and privacy

Log meaningful state changes with `action`, object/operation IDs and outcome. Never log OAuth credentials, tokens, full API requests, or event content. Logs go to `%LOCALAPPDATA%\Brief\logs\calendar.log` (one file plus one rotated predecessor, about 1 MB each); set `RUST_LOG` to one level (`error`, `warn`, `info`, `debug`, `trace`; default `info`) and `BRIEF_LOG_DIR` to select another local directory. Cache/journal files contain event content; logs are diagnostics, not an audit backup.

Nothing leaves the machine except calls to Google; there is no remote logging or analytics. Instrument async operations with `#[tracing::instrument(skip_all)]` so event bodies and tokens never become span attributes.

## Readability and formatting

Use one statement per line. Separate imports from declarations, and separate functions, validation, side effects, and returns with a blank line. Use explicit identifiers and extract coherent responsibilities rather than introducing one-line wrapper modules. Run `bash scripts/cargo.sh fmt --all` for Rust. Validate shell scripts with `bash -n scripts/<name>.sh`.

Keep formatting commits separate from behavior-preserving module extractions. Refactoring must preserve OAuth scopes, storage keys, event IDs and optimistic updates.

## Stack and project structure

Rust and GPUI for the app, SQLite for the local cache, Cargo for builds. See [architecture](docs/architecture.md) for the full layout.

```text
calendar/
|-- crates/
|   |-- ui/               GPUI app: Calendar, Settings (brief-ui.exe)
|   |-- tray/             tray icon, menu, idle sync and toasts (brief.exe)
|   |-- calendar/         Event and time rules, event layout
|   |-- model/            Shared account, colour and preference types
|   |-- platform/         Paths, settings, logging, instances, credential vault
|   |-- google/           Google OAuth, Calendar REST client, mapping
|   `-- sync/             SQLite cache, sync engine and schedule
|-- assets/brand/         Logo master SVGs and the generated .ico files
|-- assets/fonts/         Bundled Geist and Geist Mono (OFL)
|-- installer/windows/    WiX MSI authoring
|-- scripts/              Bash entry points (build, relaunch, watch, package)
|-- docs/                 Architecture, Google setup
|-- .github/workflows/    Checks and Windows packaging
|-- .claude/            Rules and agents
`-- AGENTS.md             Repository instruction entry point
```

## Run locally

Use Bash entry points from Git Bash on Windows. Builds require Rust's MSVC toolchain, Visual Studio C++ Build Tools and the Windows SDK. All scripts are plain Bash; there are no PowerShell helpers. `scripts/cargo.sh` selects the `stable-x86_64-pc-windows-msvc` toolchain explicitly so Git's `link.exe` is never used; run Cargo through it. Process control and ZIP creation call `cmd.exe`/`powershell.exe` inline.

WSL runs Linux binaries, not the Windows desktop build. The shared crates and `brief-ui` compile and `cargo check` on Linux (the vault and instance mutexes have in-memory stand-ins); the tray and anything native still needs Windows.

```bash
bash scripts/start.sh
```

For automatic GPUI rebuild/restart during development:

```bash
bash scripts/dev-desktop.sh
```

The watcher debounces changes to Rust sources, Cargo manifests and bundled assets, builds incrementally, keeps the last working app open when compilation fails, and restarts the app only when its binary changed. This is automatic rebuild/restart, not in-process hot reload: saved settings, accounts and caches survive, but unsaved forms and transient UI state reset. Run only one watcher per checkout. On Windows, Ctrl+C stops watching and leaves the app running; `--once` builds once.

Run commands from the repository root. State goes into ignored `.local/`; logs go to the directory above.

## Fonts and brand assets

The UI bundles Geist and Geist Mono (static Latin subsets in `assets/fonts/`, SIL Open Font License; `OFL.txt` ships in the portable ZIP and the MSI under `third-party-licenses`). Regenerate the subsets with `uv run scripts/subset-fonts.py <geist package dir>` (get the `geist` package with `bun add geist` in a scratch directory outside the repository). Fonts are registered in `crates/ui/src/fonts.rs` before the first window opens; use `fonts::SANS` and `fonts::MONO` only.

The logo (a calendar tile with a red "Tue" and a white "6") has one master, `assets/brand/mark.svg`. After editing it, run `uv run scripts/build-brand-assets.py` and commit the generated `brief.ico` (full-bleed mark at 16-256 px: the script crops the viewBox to the tile, and the frames up to 48 px come from a tuned copy with a larger "Tue" and per-size stroke weights) and the installer images (`installer/windows/banner.bmp`, `dialog.bmp`). `crates/ui/build.rs` and `crates/tray/build.rs` embed `brief.ico` in `brief-ui.exe` and `brief.exe`; the tray uses the same icon resource.

## Checks

```bash
bash scripts/cargo.sh fmt --all '--' --check
bash scripts/cargo.sh test --workspace --features brief-ui/ui-tests
bash scripts/cargo.sh clippy --workspace --all-targets --features brief-ui/ui-tests '--' '-D' warnings
```

The cache is encrypted: the workspace enables the `sqlcipher` feature of `brief-sync`, which compiles OpenSSL from source and therefore needs Strawberry Perl on `PATH` (Git for Windows' MSYS Perl is not enough: `Can't locate Locale/Maketext/Simple.pm`). `scripts/shell-common.sh` puts `C:\Strawberry\perlin` on `PATH` when it exists; `windows-latest` runners already have it. Install it with `winget install StrawberryPerl.StrawberryPerl`. The encrypted-cache tests: `bash scripts/cargo.sh test -p brief-sync`.

GPUI tests run against a test window, without operating your desktop. Native appearance, tray placement and pointer hit targets still need runtime inspection. Run `bash scripts/test-dev-desktop.sh` for watcher checks. Validate shell syntax with `bash -n scripts/<name>.sh`.

## Packaging and CI

GitHub Actions runs shell checks and Rust checks (format, tests including GPUI interactions, Clippy) on Windows for every pull request and every push to `main`. Pushes and PRs into `main` also build the release executable, a portable ZIP and an MSI, then install and uninstall the MSI on the disposable runner. The result is uploaded as `brief-windows-x64-<commit>` for 14 days.

The MSI installs `brief.exe` and `brief-ui.exe` side by side in Program Files (the tray starts the window from its own folder), creates Start-menu and desktop shortcuts that run `Run-Brief.cmd` (starts the tray, then opens the window; a second copy of either exits or focuses the first), and registers with Windows Settings → Apps. Install, upgrade and uninstall close a running tray or window first (WiX `CloseApplication`). Start with Windows is a per-user Run value written by the tray when the preference is on; an uninstall leaves that value behind (turn the preference off first), and it then points at a missing file, which Windows ignores. The Start-menu shortcut carries the AppUserModelID `app.brief.Brief` that Windows needs to show the tray's toasts. Data lives under `%LOCALAPPDATA%\Brief` (cache, `cache.key`, `preferences.json`, logs); uninstall preserves it and the Credential Manager entries, so disconnect accounts in Settings first to revoke access. The portable ZIP holds the same two executables and runs with `Run-Brief.cmd`. Both are unsigned previews and contain no calendar cache.

Google sign-in uses the user's own OAuth client, entered in Settings > Google access (client ID in `settings.json`, client secret in Windows Credential Manager). No credentials are compiled in, and CI needs no repository secrets for the build. See [setup](docs/google.md).

MSI authoring is in `installer/windows/Brief.wxs`. Install .NET SDK 8, then `dotnet tool install --global wix --version 6.0.2` and `wix extension add --global WixToolset.UI.wixext/6.0.2` and `wix extension add --global WixToolset.Util.wixext/6.0.2`. After building the executable, run `bash scripts/package-windows.sh` and `bash scripts/package-msi.sh --version 1.10.1`. Use increasing three-part MSI versions for upgrades; CI derives its version from UTC year/month/minute-of-month. `scripts/test-msi.sh` installs and uninstalls only in disposable CI runners.

CI also runs on every push to `main`, so direct merges are checked.

To release, bump `version` in the root `Cargo.toml`, merge to `main`, then run `git tag vX.Y.Z && git push origin vX.Y.Z`. `.github/workflows/release.yml` runs on the tag. It fails unless the commit is on `main` and the tag equals `v<workspace version>`. It then runs fmt, tests and Clippy, builds the ZIP and MSI, tests the MSI, and creates a GitHub Release with `brief-<tag>-windows-x64.msi` and `brief-<tag>-windows-x64.zip`, each with its own `.sha256` file. A suffix such as `v0.2.0-beta.1` makes a pre-release (the MSI version is still `0.2.0`). Release notes use GitHub's generated notes and the `.github/release.yml` categories.

The MSI version comes from the tag, so an installed local dev build (1.12.x) must be uninstalled before installing a 0.x release; Windows Installer treats it as a downgrade.

## Agent instructions

`AGENTS.md` routes agents to the relevant `.claude/rules/` documents; `.claude/agents/` holds the implementer and review subagents.
