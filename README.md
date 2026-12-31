# Simple Time Tracker in Rust

A local web and desktop time tracker that ports [Simple Time Tracker](https://github.com/Razeeman/Android-SimpleTimeTracker) (Android, Kotlin) to Rust. The server, API, tracking logic, statistics and storage are Rust: Axum serves the routes, rusqlite stores data in SQLite, and an embedded single-page frontend written in plain JavaScript renders the interface. The same binary runs as a web app and, with the `desktop` feature, opens the same interface in a native Tauri window.

![Timers screen with a running activity](docs/screenshots/timers-running-dark.png)

## Screenshots

| Records | Statistics | Statistics detail |
| --- | --- | --- |
| ![Records](docs/screenshots/records-dark.png) | ![Statistics](docs/screenshots/statistics-dark.png) | ![Detail](docs/screenshots/statistics-detail-dark.png) |

| Goals | Pomodoro | Settings |
| --- | --- | --- |
| ![Goals](docs/screenshots/goals-dark.png) | ![Pomodoro](docs/screenshots/pomodoro-dark.png) | ![Settings](docs/screenshots/settings-dark.png) |

| Light theme | Mobile |
| --- | --- |
| ![Timers in light theme](docs/screenshots/timers-light.png) | ![Mobile timers](docs/screenshots/mobile-timers.png) |

The native desktop window on its first run:

![Desktop window](docs/screenshots/desktop-window.png)

## Run the web app

```bash
cargo run
```

Open <http://localhost:3000>.

| Option | Environment | Default | Meaning |
| --- | --- | --- | --- |
| `--host` | `HOST` | `127.0.0.1` | Address to listen on |
| `--port` | `PORT` | `3000` | Port to listen on |
| `--db` | `STT_DB` | `simple-time-tracker.db` | SQLite database file |
| `--open` | | off | Open the app in the default browser |
| `--version` | | | Print the version |

The UI is a PWA: when served from localhost or HTTPS, browsers can install it and the service worker keeps the app shell available offline. Tracking data always comes from the server.

## Run the desktop app

```bash
cargo run --features desktop
```

The desktop build embeds a Tauri 2 webview. It starts the local server on an ephemeral loopback port and loads that address in a native window. Pass `--web` to a desktop build to run it as a server-only web app. On Debian and Ubuntu, the desktop build needs:

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

## First run

The app starts empty. The main screen offers three ways to get going: add an activity, add the 20 default activity presets, or load sample data (default activities, categories, tags, goals and two weeks of generated records). Sample data is also available from Settings > Data, and the default presets can be added again at any time without duplicating existing activities.

## Features

- **Activities**: name, Material icon or emoji/text, solid color or gradient, categories, note, default duration (instant tracking on a single click), hidden from the main screen, default tags, goals, manual/name/color ordering, reordering, archiving and deletion.
- **Timers**: start and stop with one click, multiple running activities when multitasking is allowed, automatic stop of other timers when it is not, tag and comment dialog for activities that accept tags, repeat button (last record or record before last), instant activities, editing a running timer (comment, tags, stop, remove without saving), daily goal checkmarks and limit markers on cards.
- **Records**: day view with a seven-day strip, previous/next/today/date picker, untracked time between records, running records, manual add, edit, delete with Undo, duplicate, continue (removes the record and starts tracking its activity now), comments, tags with optional numeric values, untracked settings (ignore short gaps, weekdays, time-of-day window including overnight, ignore short records, shifted start of the day).
- **Statistics**: ranges for day, week, month, year, all time, last N days and a custom range, with previous/next navigation; group by activity, category or tags; hide items from the chart and list; donut chart with icons and a bar list with durations and shares; total tracked; goals.
- **Statistics detail**: bar chart per day, week, month or year with 10, 50 or 100 periods for all-time statistics, hover tooltip on highlighted bars, averages per period (whole range and non-empty periods), total, record count, shortest/average/longest record, first and last record, longest streak, current streak and days tracked.
- **Goals**: duration or count goals and limits for activities, categories and tags, for a daily, weekly, monthly, yearly or overall period, optionally limited to selected weekdays. Goals appear on the main screen, in statistics or on their own tab.
- **Pomodoro**: focus, break and long break durations, periods until long break, pause and resume, restart the current cycle, previous/next cycle, stop, and automatic start/stop tied to selected activities.
- **Settings**: theme (system, light, dark), 24-hour time, seconds, duration format (hours and minutes, proportional hours, minutes, days), first day of week, cards per row, activity sort order, start-of-day shift, multitasking, repeat button and mode, Pomodoro button and settings, ignore short records, untracked display options, goals tab, keeping the statistics range, and the statistics filter.
- **Data**: JSON backup with or without records, restore with an option to restore settings, CSV export and import, ICS export, deleting all records or all data, sample data.
- **Interface**: dark, light and system themes following the Android app's palette, a responsive layout with a sidebar on wide screens and a bottom navigation bar on narrow screens, PWA manifest and service worker.

## Not ported

The port keeps the tracking, records, statistics, goals, Pomodoro and data features. The parts below belong to Android and are not in this version:

- Android widgets, Wear OS, notifications and reminders (inactivity, activity, goal and scheduled reminders).
- Complex rules, activity suggestions, retroactive tracking mode and record shortcuts.
- Activity filters on the main screen and favourite record filters.
- Calendar view, favourite colors, icons and comments, and the per-type favourite comment list.
- Android automation broadcast intents and the Android text backup format (CSV import and export use the Android app's columns; JSON backup is specific to this port).
- Translations and the Persian calendar.

## Architecture

```
src/
  main.rs        CLI: web server and desktop entry point
  api.rs         Axum routes, JSON handlers, embedded static files
  db.rs          Schema, migrations, repositories for SQLite
  records.rs     Start/stop, repeat, continue, untracked time, day view
  stats.rs       Statistics aggregation, detail chart buckets, streaks
  goals.rs       Goal progress for days and weeks
  pomodoro.rs    Pomodoro cycle state machine
  ranges.rs      Range resolution (day/week/month/year/all/last/custom)
  presets.rs     Default activities and sample data
  transfer.rs    CSV, JSON backup, ICS, data clearing
  timeutil.rs    Time zones, day boundaries, formatting helpers
  desktop.rs     Tauri window (behind the `desktop` feature)
static/
  index.html, app.css
  js/            Frontend modules (api, store, format, ui, views/*)
  icons/, fonts/, manifest.webmanifest, sw.js
tests/api.rs     HTTP integration tests
```

The JSON API lives under `/api`:

- `GET /api/state`, `PUT /api/settings`
- `POST|PUT|DELETE /api/record-types...`, `/api/record-types/{id}/start|stop|archive|restore`, `POST /api/record-types/reorder`
- `POST|PUT|DELETE /api/categories...`, `/api/tags...`, `/api/tags/{id}/archive|restore`
- `PUT|DELETE /api/running/{type_id}`, `POST /api/running/stop-all`, `POST /api/repeat`
- `GET|POST /api/records`, `PUT|DELETE /api/records/{id}`, `POST /api/records/{id}/duplicate|continue`
- `GET /api/statistics`, `GET /api/statistics/detail`, `GET /api/range`
- `GET|POST /api/goals`, `PUT|DELETE /api/goals/{id}`
- `GET /api/pomodoro`, `POST /api/pomodoro/{start|stop|pause|resume|next|prev|restart}`
- `GET /api/archive`, `GET /api/backup`, `POST /api/backup/restore`
- `GET /api/export/csv`, `POST /api/import/csv`, `GET /api/export/ics`
- `POST /api/data/delete-records`, `POST /api/data/clear`, `POST /api/presets/default`, `POST /api/demo`

All range endpoints take `tz` (IANA time zone name, default UTC) and read timestamps in epoch milliseconds. The frontend sends the browser's time zone so records, goals and statistics follow local days, including daylight saving changes. Days can be shifted with the start-of-day setting.

Times are stored with second precision. The Android app truncates durations to minutes when seconds are hidden; this port stores exact seconds and only hides them in the display, so switching "Show seconds" never changes stored data.

## Tests

```bash
cargo test
```

The suite has 16 unit tests and 34 HTTP integration tests. Integration tests run the Axum router against an in-memory SQLite database with a fixed clock, covering timer start/stop, instant activities, multitasking, untracked gaps and their settings, statistics grouping and clipping, detail buckets and streaks, goals, Pomodoro actions and auto start/stop, archiving, CSV import and export, JSON backup and restore, ICS export, data clearing and sample data.

## License

GPL-3.0-only, matching the upstream application. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
