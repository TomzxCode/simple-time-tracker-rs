use chrono::NaiveDate;
use chrono_tz::Tz;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::timeutil::{
    add_days, date_from_ymd, date_start_ms, floor_sec, ms_to_date, shifted_now_date, weekday_index,
};

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StartRequest {
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<TagValue>>,
    #[serde(default)]
    pub time_started: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StartOutcome {
    pub started: bool,
    /// Set when the activity has a default duration and was tracked instantly.
    pub instant_record: Option<Record>,
    /// Set when nothing was started, for example because the activity is already running.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StopOutcome {
    pub stopped: bool,
    pub record: Option<Record>,
    /// True when the timer was shorter than the ignore-short-records threshold.
    pub discarded: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StopRequest {
    #[serde(default)]
    pub time_ended: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateRunningRequest {
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<TagValue>>,
}

// ---------------------------------------------------------------------------
// Timer start / stop
// ---------------------------------------------------------------------------

/// Starts tracking an activity. Returns an outcome instead of failing when the
/// timer is already running.
pub fn start_timer(
    conn: &Connection,
    type_id: i64,
    request: &StartRequest,
    now_ms: i64,
) -> AppResult<StartOutcome> {
    let record_type = db::get_record_type(conn, type_id)?;
    if record_type.archived {
        return Err(AppError::bad("activity is archived"));
    }
    if db::get_running(conn, type_id)?.is_some() {
        return Ok(StartOutcome {
            started: false,
            instant_record: None,
            reason: Some("Already tracking this activity".to_string()),
        });
    }

    let now = floor_sec(now_ms);
    let started_at = floor_sec(request.time_started.unwrap_or(now)).min(now);
    let settings = db::get_settings(conn);

    if !settings.allow_multitasking {
        stop_other_running(conn, Some(type_id), now, &settings)?;
    }

    let tags = match &request.tags {
        Some(tags) => db::normalize_tags(conn, tags)?,
        None => db::merge_default_tags(conn, type_id, &[])?,
    };
    let comment = request.comment.as_deref().unwrap_or("").trim().to_string();

    // Activities with a default duration are tracked instantly instead of running.
    let outcome = if record_type.default_duration_secs > 0 {
        let record = db::create_record(
            conn,
            &RecordInput {
                type_id,
                time_started: started_at,
                time_ended: started_at + record_type.default_duration_secs * 1000,
                comment: comment.clone(),
                tags: tags.clone(),
            },
        )?;
        StartOutcome {
            started: true,
            instant_record: Some(record),
            reason: None,
        }
    } else {
        db::upsert_running(
            conn,
            &RunningRecord {
                type_id,
                time_started: started_at,
                comment,
                tags,
            },
        )?;
        StartOutcome {
            started: true,
            instant_record: None,
            reason: None,
        }
    };

    maybe_autostart_pomodoro(conn, type_id, &settings, now)?;
    Ok(outcome)
}

/// Stops a running timer and stores a record for the elapsed time.
pub fn stop_timer(
    conn: &Connection,
    type_id: i64,
    time_ended: Option<i64>,
    now_ms: i64,
) -> AppResult<StopOutcome> {
    let Some(running) = db::get_running(conn, type_id)? else {
        return Ok(StopOutcome {
            stopped: false,
            record: None,
            discarded: false,
        });
    };
    let settings = db::get_settings(conn);
    let end = floor_sec(time_ended.unwrap_or(now_ms)).max(running.time_started);
    let duration_secs = (end - running.time_started) / 1000;
    let ignore = settings.ignore_short_records_secs;
    // A timer stopped in the same second it started has nothing to save.
    let save = end > running.time_started && (ignore == 0 || duration_secs > ignore);

    let record = if save {
        Some(db::create_record(
            conn,
            &RecordInput {
                type_id,
                time_started: running.time_started,
                time_ended: end,
                comment: running.comment.clone(),
                tags: running.tags.clone(),
            },
        )?)
    } else {
        None
    };
    db::delete_running(conn, type_id)?;
    maybe_autostop_pomodoro(conn, type_id, &settings)?;

    Ok(StopOutcome {
        stopped: true,
        record,
        discarded: !save,
    })
}

/// Stops every running timer except `keep_type_id`, saving their records.
pub fn stop_other_running(
    conn: &Connection,
    keep_type_id: Option<i64>,
    now_ms: i64,
    _settings: &Settings,
) -> AppResult<Vec<Record>> {
    let running = db::list_running(conn)?;
    let mut stopped = Vec::new();
    for record in running {
        if Some(record.type_id) == keep_type_id {
            continue;
        }
        let outcome = stop_timer(
            conn,
            record.type_id,
            Some(floor_sec(now_ms)),
            floor_sec(now_ms),
        )?;
        if let Some(saved) = outcome.record {
            stopped.push(saved);
        }
    }
    Ok(stopped)
}

pub fn update_running(
    conn: &Connection,
    type_id: i64,
    request: &UpdateRunningRequest,
) -> AppResult<RunningRecord> {
    let Some(mut running) = db::get_running(conn, type_id)? else {
        return Err(AppError::not_found("running activity not found"));
    };
    if let Some(comment) = &request.comment {
        running.comment = comment.trim().to_string();
    }
    if let Some(tags) = &request.tags {
        running.tags = db::normalize_tags(conn, tags)?;
    }
    db::upsert_running(conn, &running)?;
    Ok(running)
}

// ---------------------------------------------------------------------------
// Pomodoro integration
// ---------------------------------------------------------------------------

fn maybe_autostart_pomodoro(
    conn: &Connection,
    type_id: i64,
    settings: &Settings,
    now_ms: i64,
) -> AppResult<()> {
    if !settings.enable_pomodoro {
        return Ok(());
    }
    if !settings.pomodoro.auto_start_type_ids.contains(&type_id) {
        return Ok(());
    }
    let started = db::get_meta_i64(conn, db::META_POMODORO_STARTED)?;
    if started == 0 {
        db::set_meta_i64(conn, db::META_POMODORO_STARTED, now_ms)?;
        db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    }
    Ok(())
}

fn maybe_autostop_pomodoro(conn: &Connection, type_id: i64, settings: &Settings) -> AppResult<()> {
    if !settings.enable_pomodoro {
        return Ok(());
    }
    let auto_ids = &settings.pomodoro.auto_start_type_ids;
    if !auto_ids.contains(&type_id) {
        return Ok(());
    }
    let any_running = db::list_running(conn)?
        .iter()
        .any(|r| auto_ids.contains(&r.type_id));
    if !any_running {
        db::set_meta_i64(conn, db::META_POMODORO_STARTED, 0)?;
        db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Record actions
// ---------------------------------------------------------------------------

pub fn duplicate_record(conn: &Connection, id: i64) -> AppResult<Record> {
    let record = db::get_record(conn, id)?;
    db::create_record(
        conn,
        &RecordInput {
            type_id: record.type_id,
            time_started: record.time_started,
            time_ended: record.time_ended,
            comment: record.comment,
            tags: record.tags,
        },
    )
}

/// Removes a record and starts tracking its activity from now, keeping its
/// comment and tags.
pub fn continue_record(conn: &Connection, id: i64, now_ms: i64) -> AppResult<StartOutcome> {
    let record = db::get_record(conn, id)?;
    let record_type = db::get_record_type(conn, record.type_id)?;
    if record_type.archived {
        return Err(AppError::bad("activity is archived"));
    }
    if db::get_running(conn, record.type_id)?.is_some() {
        // Refuse before deleting anything: the record would otherwise be lost.
        return Ok(StartOutcome {
            started: false,
            instant_record: None,
            reason: Some("Already tracking this activity".to_string()),
        });
    }
    db::delete_record(conn, id)?;
    start_timer(
        conn,
        record.type_id,
        &StartRequest {
            comment: Some(record.comment),
            tags: Some(record.tags),
            time_started: None,
        },
        now_ms,
    )
}

/// Starts tracking the activity of the last (or second to last) record.
pub fn repeat_last(conn: &Connection, before_last: bool, now_ms: i64) -> AppResult<StartOutcome> {
    let mut stmt =
        conn.prepare("SELECT id FROM records ORDER BY time_started DESC, id DESC LIMIT 2")?;
    let ids: Vec<i64> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let index = if before_last { 1 } else { 0 };
    let Some(id) = ids.get(index).copied() else {
        return Ok(StartOutcome {
            started: false,
            instant_record: None,
            reason: Some("No previous record to restart".to_string()),
        });
    };
    let record = db::get_record(conn, id)?;
    let record_type = db::get_record_type(conn, record.type_id)?;
    if record_type.archived {
        return Ok(StartOutcome {
            started: false,
            instant_record: None,
            reason: Some("Activity is archived".to_string()),
        });
    }
    start_timer(
        conn,
        record.type_id,
        &StartRequest {
            comment: Some(record.comment),
            tags: Some(record.tags),
            time_started: None,
        },
        now_ms,
    )
}

// ---------------------------------------------------------------------------
// Untracked time
// ---------------------------------------------------------------------------

/// Computes untracked gaps within a range.
///
/// `range` is `None` for all time, which spans from the first tracked record to
/// `now_ms`, matching the statistics screen in the Android app. Gaps are
/// uncovered intervals of tracked and running records, split along local
/// calendar days, filtered by the configured weekdays and time window, then
/// filtered by the ignore-short-untracked threshold.
pub fn untracked_ranges(
    conn: &Connection,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
    range: Option<(i64, i64)>,
    busy: &[(i64, i64)],
) -> AppResult<Vec<(i64, i64)>> {
    let Some(first_start) = db::first_record_start(conn)? else {
        return Ok(Vec::new());
    };
    let max_end = floor_sec(now_ms);
    let (range_start, range_end) = range.unwrap_or((first_start, max_end));
    let start = range_start.max(first_start);
    let end = range_end.min(max_end);
    if end <= start {
        return Ok(Vec::new());
    }

    // Clip and merge busy intervals, then collect uncovered gaps.
    let mut intervals: Vec<(i64, i64)> = busy
        .iter()
        .filter_map(|&(s, e)| {
            let clipped_start = s.max(start);
            let clipped_end = e.min(end);
            (clipped_end > clipped_start).then_some((clipped_start, clipped_end))
        })
        .collect();
    intervals.sort_unstable();
    let mut gaps: Vec<(i64, i64)> = Vec::new();
    let mut cursor = start;
    for (s, e) in intervals {
        if s > cursor {
            gaps.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if cursor < end {
        gaps.push((cursor, end));
    }

    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let cutoff_ms = settings.ignore_short_untracked_secs.max(0) * 1000;
    let mut result: Vec<(i64, i64)> = Vec::new();

    for (gap_start, gap_end) in gaps {
        let mut date = ms_to_date(tz, gap_start - shift_ms);
        loop {
            let day_start = date_start_ms(tz, date) + shift_ms;
            let day_end = date_start_ms(tz, add_days(date, 1)) + shift_ms;
            if day_start >= gap_end {
                break;
            }
            let segment_start = gap_start.max(day_start);
            let segment_end = gap_end.min(day_end);
            let weekday = weekday_index(date);
            let day_enabled = settings
                .untracked_days_of_week
                .as_bytes()
                .get(weekday)
                .map(|b| *b == b'1')
                .unwrap_or(true);
            if day_enabled && segment_end > segment_start {
                let windows: Vec<(i64, i64)> = if settings.untracked_range_enabled {
                    let s = settings.untracked_range_start_secs * 1000;
                    let e = settings.untracked_range_end_secs * 1000;
                    if s == e {
                        vec![(day_start, day_end)]
                    } else if s < e {
                        vec![(day_start + s, day_start + e)]
                    } else {
                        // Overnight window: from start until the end of the day,
                        // then from the start of the day until end.
                        vec![(day_start + s, day_end), (day_start, day_start + e)]
                    }
                } else {
                    vec![(day_start, day_end)]
                };
                for (window_start, window_end) in windows {
                    let s = segment_start.max(window_start);
                    let e = segment_end.min(window_end);
                    if e > s && (cutoff_ms == 0 || e - s > cutoff_ms) {
                        result.push((s, e));
                    }
                }
            }
            date = add_days(date, 1);
        }
    }
    result.sort_unstable();
    Ok(result)
}

// ---------------------------------------------------------------------------
// Day view for the records screen
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct DayView {
    pub date: String,
    pub from: i64,
    pub to: i64,
    pub is_today: bool,
    pub records: Vec<Record>,
    pub running: Vec<RunningRecord>,
    pub untracked: Vec<(i64, i64)>,
}

pub fn day_view(
    conn: &Connection,
    date: Option<&str>,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<DayView> {
    let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
    let date = match date {
        Some(value) if !value.is_empty() => date_from_ymd(value)?,
        _ => today,
    };
    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let from = date_start_ms(tz, date) + shift_ms;
    let to = date_start_ms(tz, add_days(date, 1)) + shift_ms;

    let records = db::list_records_overlapping(conn, from, to)?;
    let now = floor_sec(now_ms);
    let running: Vec<RunningRecord> = db::list_running(conn)?
        .into_iter()
        .filter(|r| r.time_started < to && now > from)
        .collect();

    let untracked = if settings.show_untracked_in_records {
        let mut busy: Vec<(i64, i64)> = records
            .iter()
            .map(|r| (r.time_started, r.time_ended))
            .collect();
        busy.extend(running.iter().map(|r| (r.time_started, now)));
        untracked_ranges(conn, tz, now_ms, settings, Some((from, to)), &busy)?
    } else {
        Vec::new()
    };

    Ok(DayView {
        date: date.format("%Y-%m-%d").to_string(),
        from,
        to,
        is_today: date == today,
        records,
        running,
        untracked,
    })
}

/// Ensures a date falls within a reasonable range for lookups.
pub fn normalize_date(value: &str) -> AppResult<NaiveDate> {
    date_from_ymd(value)
}
