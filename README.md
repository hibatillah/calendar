<img src="assets/brand/mark.svg" alt="Brief logo" width="64">

# Brief

A lightweight Google Calendar client for Windows, built with Rust and GPUI.

Bring your Google calendars together, plan your week, and keep upcoming events close at hand from the system tray. The app talks to Google Calendar directly from your machine; there is no server component.

[Releases](https://github.com/hibatillah/calendar/releases)

## What you can do

- Connect multiple Google accounts and choose which calendars to display.
- Browse weeks and months, or scroll freely across dates.
- Create and edit events in one card: time and time zone, all-day, repeat, guests, Google Meet or a pasted link, location, links, description, calendar, colour, Busy or Free, visibility and reminders.
- Drag or resize events with immediate visual feedback.
- View events offline from one year back to one year ahead.
- Check upcoming events from the Windows tray.
- Windows toasts from the tray for event reminders (each event's own reminders, else its calendar's defaults, else 10 minutes before), Start with Windows, and Keep running in the tray. Toasts and the Windows entry have not been checked on a real desktop yet.

## Project status

Calendar is in active development and Windows is the only supported platform. It installs two small programs: `brief.exe` (tray icon and background sync, always running) and `brief-ui.exe` (the window, which exits when closed). Sync and event editing are tested against fake servers only and have not yet been verified with a real Google account; see [architecture](docs/architecture.md).

Sign-in needs a Google OAuth client of your own: create a Desktop app client and paste its ID and secret in Settings > Google access ([setup](docs/google.md)). Nothing is compiled in. To look at every screen without a Google account, run `brief-ui --demo` (or `--demo=reconnect`, `--demo --agenda`, `--setup=client`, `--settings=google`). Releases are unsigned. See [Contributing](CONTRIBUTING.md) for build, test and packaging instructions.

## Resource usage

Download and install size, from the 1.12.12035 release build (9 Dec 2026):

| Item | Size |
| --- | --- |
| MSI installer | 11.2 MB |
| `brief-ui.exe` (the window) | 20.8 MB |
| `brief.exe` (tray and background sync) | 8.3 MB |

Memory of the 1.12.12035 build on 9 Dec 2026, with a real Google account signed in and synced . Private bytes and working set are the median of 3 samples 20 s apart from `scripts/measure-memory.sh`. Private working set, the figure Task Manager's Memory column shows, is a single reading; the tray's varies as Windows trims it:

| Process | Private working set | Private bytes | Working set |
| --- | --- | --- | --- |
| `brief-ui.exe`, window open after a sync | 40.5 MiB | 55.1 MiB | 80.5 MiB |
| `brief.exe`, tray idle | 0.7 to 2.2 MiB | 3.9 MiB | 5.5 MiB |

The window process exits when you close it, so only the tray stays in memory. While the window is closed, the tray wakes only for its sync every 5 minutes and for the next reminder.

## License

[MIT](LICENSE). The UI bundles Geist and Geist Mono (SIL Open Font License 1.1, see `assets/fonts/OFL.txt`).
