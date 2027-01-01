# Simple Time Tracker in Rust

A local web and desktop time tracker that ports [Simple Time Tracker](https://github.com/Razeeman/Android-SimpleTimeTracker) (Android, Kotlin) to Rust. The server, API, tracking logic, statistics and storage are Rust: Axum serves the routes, rusqlite stores data in SQLite, and an embedded single-page frontend written in plain JavaScript renders the interface. The same binary runs as a web app and, with the `desktop` feature, opens the same interface in a native Tauri window.

![Timers screen with a running activity](docs/screenshots/timers-running-dark.png)

## Screenshots

| Records | Statistics |
| --- | --- |
| ![Records](docs/screenshots/records-dark.png) | ![Statistics](docs/screenshots/statistics-dark.png) |

| Statistics detail | Goals |
| --- | --- |
| ![Statistics detail](docs/screenshots/statistics-detail-dark.png) | ![Goals](docs/screenshots/goals-dark.png) |

| Pomodoro | Activity editor |
| --- | --- |
| ![Pomodoro](docs/screenshots/pomodoro-dark.png) | ![Activity editor](docs/screenshots/activity-editor-dark.png) |

| Running record editor | Statistics filter |
| --- | --- |
| ![Running record editor](docs/screenshots/record-editor-dark.png) | ![Statistics filter](docs/screenshots/statistics-filter-dark.png) |

| Settings | Backup and data |
| --- | --- |
| ![Settings](docs/screenshots/settings-dark.png) | ![Backup and data settings](docs/screenshots/settings-data-dark.png) |

| Light theme | Statistics in light theme |
| --- | --- |
| ![Timers in light theme](docs/screenshots/timers-light.png) | ![Statistics in light theme](docs/screenshots/statistics-light.png) |

| Mobile timers | Mobile records | Mobile statistics | Mobile detail |
| --- | --- | --- | --- |
| ![Mobile timers](docs/screenshots/mobile-timers.png) | ![Mobile records](docs/screenshots/mobile-records.png) | ![Mobile statistics](docs/screenshots/mobile-statistics.png) | ![Mobile statistics detail](docs/screenshots/mobile-detail.png) |

The same interface in the native Tauri desktop window:

![Desktop window](docs/screenshots/desktop-window.png)

## Run the web app

```bash
cargo run
```

Open <http://localhost:3000>.

Prebuilt binaries for Linux, macOS (arm64), and Windows are attached to [Releases](https://github.com/TomzxCode/simple-time-tracker-rs/releases). Each one is a single binary built with the `desktop` feature: run it with no arguments to open the desktop window, or with `--web` to run it as a local web server. On Linux the binary needs WebKitGTK 4.1 and GTK 3 (`libwebkit2gtk-4.1-0` and `libgtk-3-0` on Debian and Ubuntu) for both modes.

| Option | Environment | Default | Meaning |
| --- | --- | --- | --- |
| `--host` | `HOST` | `127.0.0.1` | Address to listen on |
| `--port` | `PORT` | `3000` | Port to listen on |
| `--db` | `STT_DB` | `simple-time-tracker.db` | SQLite database file |
| `--open` | | off | Open the app in the default browser |
| `--version` | | | Print the version |

The UI is a PWA: when served from localhost or HTTPS, browsers can install it and the service worker keeps the app shell available offline. App code is fetched network-first and the server marks HTML, JavaScript, CSS, the manifest and the service worker `no-cache` with ETag revalidation, so a new version shows up on the first reload instead of being served from cache; fonts and icons are cached for a day. Tracking data always comes from the server.

## Run the desktop app

```bash
cargo run --features desktop
```

The `desktop` feature compiles the same application into one binary that embeds a Tauri 2 webview. With no arguments it opens the native window, which loads the local server on an ephemeral loopback port; with `--web` the same binary runs as a server-only web app. There is no separate web binary in the release assets.

On Debian and Ubuntu, the binary needs `libwebkit2gtk-4.1-0` and `libgtk-3-0` at runtime, and building from source needs:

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
- **Data**: backup and restore in the Android app's own backup file format, with or without records, with an option to restore settings; CSV export and import; ICS export; deleting all records or all data; sample data.
- **Interface**: dark, light and system themes following the Android app's palette, a responsive layout with a sidebar on wide screens and a bottom navigation bar on narrow screens, PWA manifest and service worker.

## Not ported

The port keeps the tracking, records, statistics, goals, Pomodoro and data features. The parts below belong to Android and are not in this version:

- Android widgets, Wear OS, notifications and reminders (inactivity, activity, goal and scheduled reminders).
- Complex rules, activity suggestions, retroactive tracking mode and record shortcuts.
- Activity filters on the main screen and favourite record filters.
- Calendar view, favourite colors, icons and comments, and the per-type favourite comment list.
- Android automation broadcast intents.
- Translations and the Persian calendar.

## Backup compatibility

Settings > Data > Save backup writes the same text backup format as the Android app, so a backup saved here restores in Simple Time Tracker on Android, and a backup saved on Android restores here.

The file starts with the line `app simple time tracker`, followed by one tab-separated row per item:

| Row | Fields |
| --- | --- |
| `recordType` | id, name, icon, color id, hidden, (old goal), color int, (old daily goal), (old weekly goal), (old monthly goal), default duration, note, gradient end color id, gradient end color int, gradient angle |
| `record` | id, activity id, start ms, end ms, comment, (old tag id) |
| `category` | id, name, color id, color int, note |
| `typeCategory` | activity id, category id |
| `recordTag` | id, (old activity id), name, archived, color id, color int, icon, icon color source, note, value type, value suffix |
| `recordToRecordTag` | record id, tag id, numeric value |
| `typeToRecordTag` | activity id, tag id |
| `typeToDefaultTag` | activity id, tag id |
| `recordTypeGoal` | id, activity id, range, type, value, category id, weekdays, subtype, tag id |
| `prefs` | key, value |

Names, notes and comments keep newlines as `␤` and replace tabs with spaces. Colors are a palette index (`0` to `18`, defined by `ANDROID_PALETTE` in `src/android_backup.rs`) or a signed 32-bit ARGB integer in decimal. Icons are `ic_<name>_24px` for Android drawables and raw text for emoji. Weekdays are seven characters starting with Sunday.

Details worth knowing:

- Import keeps ids, and new rows continue above the restored ids. Running timers and Pomodoro state are cleared. The Android app's migrations for old backups are included: a tag that used to belong to one activity takes that activity's icon and color, records with a single legacy tag id become tagged records, and goal times embedded in old activity rows become session, daily, weekly and monthly goals.
- Export writes archived activities with the hidden flag so the Android app accepts their records. Custom colors become ARGB integers and palette colors stay palette indexes. Material icons use the Android drawable name, with substitutes for the few icons Android does not bundle (for example `headphones` becomes `ic_headset_24px` and `coffee` becomes `ic_local_cafe_24px`). Emoji and text icons are written as text.
- Restoring with "Also restore settings" applies the Android `prefs` rows this port implements: theme, 24-hour time, seconds, duration format, first day of week, start-of-day shift, repeat button, untracked options, multitasking, short record and untracked thresholds, Pomodoro settings, goals tab, cards per row, activity order, statistics range and filter type, and manual sort orders. Missing keys fall back to defaults, like the Android app after a settings restore. Restoring without that checkbox keeps the current settings.
- Android-only rows (shortcuts, activity filters, complex rules, reminders, favourite comments, colors and icons, activity suggestions) are skipped on import and not written on export. Their preferences are not transferred. Unknown rows and preferences from newer Android versions are skipped without failing the restore.
- A file whose first line is not `app simple time tracker` is rejected and current data is kept. Once the header matches, a faulty file is restored row by row like the Android app does, skipping invalid rows and counting them in the restore report.
- Save backup downloads `stt_<date>_<time>.backup` as a regular server response with `Content-Disposition` and `Content-Length`, using the same file name, extension and binary content type as the Android app, so Android's backup picker (which filters on `application/*`) offers it. CSV and ICS exports download the same way as `stt_records_<date>_<time>.csv` and `.ics`. The restore and CSV import file pickers in this app do not filter by extension or MIME type, so files received from other apps or browsers on Android Chrome can always be selected; the contents are validated after selection.
- A backup saved by the original Android app can show as 0 bytes to Android file pickers on some devices until it is copied or renamed; when restore reports an empty file, copy the backup to a new file and restore the copy.
- Restore tolerates common editor and transport variations: a UTF-8 byte order mark, LF, CRLF or CR line endings, leading blank lines, files re-saved as UTF-16, and backups larger than 2 MB. When the first line is not the header, the error names the line that was found (escaping non-ASCII and control characters), and restore errors appear inside the restore dialog as well as in toasts.
- Backups saved earlier by this port in its JSON format still restore from the same dialog; `GET /api/backup?format=json` still writes that format.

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
  transfer.rs    CSV, legacy JSON backup, ICS, data clearing
  android_backup.rs  Android backup file format reader and writer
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
- `GET /api/archive`, `GET /api/backup` (Android text format by default, `format=json` for the legacy JSON format), `POST /api/backup/restore` (accepts either format)
- `GET /api/export/csv`, `POST /api/import/csv`, `GET /api/export/ics`
- `POST /api/data/delete-records`, `POST /api/data/clear`, `POST /api/presets/default`, `POST /api/demo`

All range endpoints take `tz` (IANA time zone name, default UTC) and read timestamps in epoch milliseconds. The frontend sends the browser's time zone so records, goals and statistics follow local days, including daylight saving changes. Days can be shifted with the start-of-day setting.

Times are stored with second precision. The Android app truncates durations to minutes when seconds are hidden; this port stores exact seconds and only hides them in the display, so switching "Show seconds" never changes stored data.

## Tests

```bash
cargo test
```

The suite has 22 unit tests and 41 HTTP integration tests. Integration tests run the Axum router against an in-memory SQLite database with a fixed clock, covering timer start/stop, instant activities, multitasking, untracked gaps and their settings, statistics grouping and clipping, detail buckets and streaks, goals, Pomodoro actions and auto start/stop, archiving, CSV import and export, Android backup export and import (including legacy rows, unknown rows, BOM and line-ending variants, and files over 2 MB), the legacy JSON backup, ICS export, data clearing and sample data.

## License

GPL-3.0-only, matching the upstream application. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
