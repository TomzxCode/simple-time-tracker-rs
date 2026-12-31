use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono_tz::Tz;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::android_backup;
use crate::db::{self, Db};
use crate::error::{AppError, AppResult};
use crate::goals;
use crate::models::*;
use crate::pomodoro;
use crate::presets;
use crate::ranges::{resolve_range, RangeParams, ResolvedRange};
use crate::records::{self, StartRequest, StopRequest, UpdateRunningRequest};
use crate::stats::{self, DetailQuery};
use crate::timeutil::parse_tz;
use crate::transfer;

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Db>,
    /// Overrides the wall clock, used by tests.
    pub fixed_now: Option<i64>,
}

impl AppState {
    pub fn new(db: Arc<Db>) -> Self {
        Self {
            db,
            fixed_now: None,
        }
    }

    pub fn with_now(db: Arc<Db>, now_ms: i64) -> Self {
        Self {
            db,
            fixed_now: Some(now_ms),
        }
    }

    pub fn now_ms(&self) -> i64 {
        self.fixed_now.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NowQuery {
    pub tz: Option<String>,
    pub now: Option<i64>,
}

fn now_of(state: &AppState, query: &NowQuery) -> i64 {
    query.now.unwrap_or_else(|| state.now_ms())
}

fn tz_of(query: &NowQuery) -> AppResult<Tz> {
    parse_tz(query.tz.as_deref())
}

// ---------------------------------------------------------------------------
// State and settings
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Serialize)]
pub struct StateResponse {
    pub settings: Settings,
    pub record_types: Vec<RecordType>,
    pub categories: Vec<Category>,
    pub tags: Vec<RecordTag>,
    pub goals: Vec<Goal>,
    pub running: Vec<RunningRecord>,
    pub pomodoro: pomodoro::PomodoroState,
    pub today_progress: std::collections::HashMap<i64, goals::TodayProgress>,
    pub now: i64,
    pub version: &'static str,
}

async fn get_state(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<StateResponse>> {
    let tz = tz_of(&query)?;
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let response = StateResponse {
        record_types: db::list_record_types(&conn, true)?,
        categories: db::list_categories(&conn)?,
        tags: db::list_tags(&conn, true)?,
        goals: db::list_goals(&conn)?,
        running: db::list_running(&conn)?,
        pomodoro: pomodoro::state(&conn, now)?,
        today_progress: goals::today_progress(&conn, tz, now, &settings)?,
        settings,
        now,
        version: env!("CARGO_PKG_VERSION"),
    };
    Ok(Json(response))
}

fn merge_json(base: &mut Map<String, Value>, patch: &Map<String, Value>) {
    for (key, value) in patch {
        match (base.get_mut(key), value) {
            (Some(Value::Object(base_child)), Value::Object(patch_child)) => {
                merge_json(base_child, patch_child);
            }
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

async fn update_settings(
    State(state): State<AppState>,
    Json(patch): Json<Value>,
) -> AppResult<Json<Settings>> {
    let patch = patch
        .as_object()
        .ok_or_else(|| AppError::bad("settings patch must be a JSON object"))?;
    let conn = state.db.lock();
    let current = db::get_settings(&conn);
    let mut merged = serde_json::to_value(&current)?
        .as_object()
        .cloned()
        .unwrap_or_default();
    merge_json(&mut merged, patch);
    let settings: Settings = serde_json::from_value(Value::Object(merged))
        .map_err(|e| AppError::bad(format!("invalid settings: {e}")))?;
    let settings = settings.sanitize();
    db::save_settings(&conn, &settings)?;
    Ok(Json(settings))
}

// ---------------------------------------------------------------------------
// Record types
// ---------------------------------------------------------------------------

async fn create_record_type(
    State(state): State<AppState>,
    Json(input): Json<RecordTypeInput>,
) -> AppResult<(StatusCode, Json<RecordType>)> {
    let conn = state.db.lock();
    let created = db::create_record_type(&conn, &input)?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_record_type(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecordTypeInput>,
) -> AppResult<Json<RecordType>> {
    let conn = state.db.lock();
    Ok(Json(db::update_record_type(&conn, id, &input)?))
}

async fn delete_record_type(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::delete_record_type(&conn, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn archive_record_type(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<Value>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    db::get_record_type(&conn, id)?;
    // Archive stops a running timer first so its time is saved.
    records::stop_timer(&conn, id, None, now)?;
    conn.execute(
        "UPDATE record_types SET archived = 1 WHERE id = ?1",
        rusqlite::params![id],
    )?;
    Ok(Json(json!({ "ok": true })))
}

async fn restore_record_type(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<RecordType>> {
    let conn = state.db.lock();
    db::get_record_type(&conn, id)?;
    conn.execute(
        "UPDATE record_types SET archived = 0 WHERE id = ?1",
        rusqlite::params![id],
    )?;
    Ok(Json(db::get_record_type(&conn, id)?))
}

#[derive(Deserialize)]
struct ReorderBody {
    ids: Vec<i64>,
}

async fn reorder_record_types(
    State(state): State<AppState>,
    Json(body): Json<ReorderBody>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::reorder_record_types(&conn, &body.ids)?;
    Ok(Json(json!({ "ok": true })))
}

async fn start_timer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<NowQuery>,
    Json(request): Json<StartRequest>,
) -> AppResult<Json<records::StartOutcome>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    Ok(Json(records::start_timer(&conn, id, &request, now)?))
}

async fn stop_timer(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<NowQuery>,
    Json(request): Json<StopRequest>,
) -> AppResult<Json<records::StopOutcome>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    Ok(Json(records::stop_timer(
        &conn,
        id,
        request.time_ended,
        now,
    )?))
}

async fn update_running(
    State(state): State<AppState>,
    Path(type_id): Path<i64>,
    Json(request): Json<UpdateRunningRequest>,
) -> AppResult<Json<RunningRecord>> {
    let conn = state.db.lock();
    Ok(Json(records::update_running(&conn, type_id, &request)?))
}

/// Removes a running timer without saving a record.
async fn delete_running(
    State(state): State<AppState>,
    Path(type_id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    if db::get_running(&conn, type_id)?.is_none() {
        return Err(AppError::not_found("running activity not found"));
    }
    db::delete_running(&conn, type_id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn stop_all_running(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<Value>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let stopped = records::stop_other_running(&conn, None, now, &settings)?;
    Ok(Json(json!({ "stopped": stopped.len() })))
}

// ---------------------------------------------------------------------------
// Categories and tags
// ---------------------------------------------------------------------------

async fn create_category(
    State(state): State<AppState>,
    Json(input): Json<CategoryInput>,
) -> AppResult<(StatusCode, Json<Category>)> {
    let conn = state.db.lock();
    Ok((
        StatusCode::CREATED,
        Json(db::create_category(&conn, &input)?),
    ))
}

async fn update_category(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CategoryInput>,
) -> AppResult<Json<Category>> {
    let conn = state.db.lock();
    Ok(Json(db::update_category(&conn, id, &input)?))
}

async fn delete_category(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::delete_category(&conn, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn create_tag(
    State(state): State<AppState>,
    Json(input): Json<RecordTagInput>,
) -> AppResult<(StatusCode, Json<RecordTag>)> {
    let conn = state.db.lock();
    Ok((StatusCode::CREATED, Json(db::create_tag(&conn, &input)?)))
}

async fn update_tag(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecordTagInput>,
) -> AppResult<Json<RecordTag>> {
    let conn = state.db.lock();
    Ok(Json(db::update_tag(&conn, id, &input)?))
}

async fn delete_tag(State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::delete_tag(&conn, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn archive_tag(State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::get_tag(&conn, id)?;
    conn.execute(
        "UPDATE record_tags SET archived = 1 WHERE id = ?1",
        rusqlite::params![id],
    )?;
    Ok(Json(json!({ "ok": true })))
}

async fn restore_tag(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<RecordTag>> {
    let conn = state.db.lock();
    db::get_tag(&conn, id)?;
    conn.execute(
        "UPDATE record_tags SET archived = 0 WHERE id = ?1",
        rusqlite::params![id],
    )?;
    Ok(Json(db::get_tag(&conn, id)?))
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct DayQuery {
    date: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
}

async fn day_view(
    State(state): State<AppState>,
    Query(query): Query<DayQuery>,
) -> AppResult<Json<records::DayView>> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    Ok(Json(records::day_view(
        &conn,
        query.date.as_deref(),
        tz,
        now,
        &settings,
    )?))
}

async fn create_record(
    State(state): State<AppState>,
    Json(input): Json<RecordInput>,
) -> AppResult<(StatusCode, Json<Record>)> {
    let mut input = input;
    input.time_started = crate::timeutil::floor_sec(input.time_started);
    input.time_ended = crate::timeutil::floor_sec(input.time_ended);
    let conn = state.db.lock();
    Ok((StatusCode::CREATED, Json(db::create_record(&conn, &input)?)))
}

async fn update_record(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<RecordInput>,
) -> AppResult<Json<Record>> {
    let mut input = input;
    input.time_started = crate::timeutil::floor_sec(input.time_started);
    input.time_ended = crate::timeutil::floor_sec(input.time_ended);
    let conn = state.db.lock();
    Ok(Json(db::update_record(&conn, id, &input)?))
}

async fn delete_record(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::delete_record(&conn, id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn duplicate_record(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<(StatusCode, Json<Record>)> {
    let conn = state.db.lock();
    Ok((
        StatusCode::CREATED,
        Json(records::duplicate_record(&conn, id)?),
    ))
}

async fn continue_record(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<records::StartOutcome>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    Ok(Json(records::continue_record(&conn, id, now)?))
}

#[derive(Deserialize)]
#[serde(default)]
struct RepeatBody {
    mode: String,
}

impl Default for RepeatBody {
    fn default() -> Self {
        Self {
            mode: "last".to_string(),
        }
    }
}

async fn repeat_last(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
    Json(body): Json<RepeatBody>,
) -> AppResult<Json<records::StartOutcome>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    let before_last = body.mode == "before_last";
    Ok(Json(records::repeat_last(&conn, before_last, now)?))
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct StatsQuery {
    #[serde(default = "default_range")]
    range: String,
    #[serde(default)]
    position: i64,
    days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
    #[serde(default = "default_filter")]
    filter: String,
    #[serde(default)]
    exclude: Option<String>,
}

fn default_range() -> String {
    "day".to_string()
}

fn default_filter() -> String {
    "activity".to_string()
}

impl StatsQuery {
    fn range_params(&self) -> RangeParams {
        RangeParams {
            range: self.range.clone(),
            position: self.position,
            days: self.days,
            from: self.from.clone(),
            to: self.to.clone(),
            tz: self.tz.clone(),
            now: self.now,
        }
    }
}

fn parse_id_list(value: Option<&str>) -> AppResult<Vec<i64>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            s.trim()
                .parse::<i64>()
                .map_err(|_| AppError::bad(format!("invalid id in exclude list: {s}")))
        })
        .collect()
}

async fn get_statistics(
    State(state): State<AppState>,
    Query(query): Query<StatsQuery>,
) -> AppResult<Json<stats::StatsResponse>> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let exclude = parse_id_list(query.exclude.as_deref())?;
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let range = resolve_range(&query.range_params(), tz, now, &settings)?;
    Ok(Json(stats::compute_stats(
        &conn,
        tz,
        &range,
        &query.filter,
        &exclude,
        now,
        &settings,
    )?))
}

#[derive(Deserialize)]
struct DetailParams {
    #[serde(default = "default_range")]
    range: String,
    #[serde(default)]
    position: i64,
    days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
    #[serde(default = "default_filter")]
    filter: String,
    id: Option<i64>,
    period: Option<String>,
    length: Option<i64>,
}

async fn get_statistics_detail(
    State(state): State<AppState>,
    Query(query): Query<DetailParams>,
) -> AppResult<Json<stats::DetailResponse>> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let range_params = RangeParams {
        range: query.range.clone(),
        position: query.position,
        days: query.days,
        from: query.from.clone(),
        to: query.to.clone(),
        tz: query.tz.clone(),
        now: query.now,
    };
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let range = resolve_range(&range_params, tz, now, &settings)?;
    let detail_query = DetailQuery {
        filter: query.filter.clone(),
        id: query.id,
        period: query.period.clone(),
        length: query.length,
    };
    Ok(Json(stats::compute_detail(
        &conn,
        tz,
        &range,
        &detail_query,
        now,
        &settings,
    )?))
}

#[derive(Deserialize)]
struct RangeQuery {
    #[serde(default = "default_range")]
    range: String,
    #[serde(default)]
    position: i64,
    days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
}

impl RangeQuery {
    fn range_params(&self) -> RangeParams {
        RangeParams {
            range: self.range.clone(),
            position: self.position,
            days: self.days,
            from: self.from.clone(),
            to: self.to.clone(),
            tz: self.tz.clone(),
            now: self.now,
        }
    }
}

async fn get_range_bounds(
    State(state): State<AppState>,
    Query(query): Query<RangeQuery>,
) -> AppResult<Json<Value>> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let range = resolve_range(&query.range_params(), tz, now, &settings)?;
    Ok(Json(json!({
        "from": range.from,
        "to": range.to,
        "is_all": range.is_all(),
        "position": range.position,
    })))
}

// ---------------------------------------------------------------------------
// Goals
// ---------------------------------------------------------------------------

async fn get_goals(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<Value>> {
    let tz = tz_of(&query)?;
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let goals = goals::list_goals_view(&conn, tz, now, &settings)?;
    Ok(Json(json!({ "goals": goals })))
}

async fn create_goal(
    State(state): State<AppState>,
    Json(input): Json<GoalInput>,
) -> AppResult<(StatusCode, Json<Goal>)> {
    let conn = state.db.lock();
    Ok((StatusCode::CREATED, Json(db::create_goal(&conn, &input)?)))
}

async fn update_goal(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<GoalInput>,
) -> AppResult<Json<Goal>> {
    let conn = state.db.lock();
    Ok(Json(db::update_goal(&conn, id, &input)?))
}

async fn delete_goal(State(state): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    db::delete_goal(&conn, id)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Pomodoro
// ---------------------------------------------------------------------------

async fn get_pomodoro(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<pomodoro::PomodoroState>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    Ok(Json(pomodoro::state(&conn, now)?))
}

async fn pomodoro_action(
    State(state): State<AppState>,
    Path(action): Path<String>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<pomodoro::PomodoroState>> {
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    match action.as_str() {
        "start" => pomodoro::start(&conn, now)?,
        "stop" => pomodoro::stop(&conn)?,
        "pause" => pomodoro::pause(&conn, now)?,
        "resume" => pomodoro::resume(&conn, now)?,
        "next" => pomodoro::next(&conn, now)?,
        "prev" => pomodoro::prev(&conn, now)?,
        "restart" => pomodoro::restart_cycle(&conn, now)?,
        other => return Err(AppError::bad(format!("unknown pomodoro action: {other}"))),
    }
    Ok(Json(pomodoro::state(&conn, now)?))
}

// ---------------------------------------------------------------------------
// Archive
// ---------------------------------------------------------------------------

async fn get_archive(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    let types: Vec<RecordType> = db::list_record_types(&conn, true)?
        .into_iter()
        .filter(|t| t.archived)
        .collect();
    let tags: Vec<RecordTag> = db::list_tags(&conn, true)?
        .into_iter()
        .filter(|t| t.archived)
        .collect();

    let mut type_counts: Map<String, Value> = Map::new();
    for record_type in &types {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM records WHERE type_id = ?1",
            rusqlite::params![record_type.id],
            |row| row.get(0),
        )?;
        type_counts.insert(record_type.id.to_string(), json!(count));
    }
    let mut tag_counts: Map<String, Value> = Map::new();
    for tag in &tags {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM record_to_record_tags WHERE tag_id = ?1",
            rusqlite::params![tag.id],
            |row| row.get(0),
        )?;
        tag_counts.insert(tag.id.to_string(), json!(count));
    }
    Ok(Json(json!({
        "record_types": types,
        "tags": tags,
        "record_counts": type_counts,
        "tagged_counts": tag_counts,
    })))
}

// ---------------------------------------------------------------------------
// Backup, export and import
// ---------------------------------------------------------------------------

/// Sanitizes a client supplied download file name. Only a plain file name with
/// the expected extension is kept; anything else falls back to `fallback`.
fn download_filename(requested: Option<&str>, fallback: String, extension: &str) -> String {
    let Some(requested) = requested else {
        return fallback;
    };
    let cleaned: String = requested
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(100)
        .collect();
    if cleaned.is_empty()
        || cleaned.starts_with('.')
        || !cleaned.to_ascii_lowercase().ends_with(extension)
    {
        return fallback;
    }
    cleaned
}

#[derive(Deserialize)]
struct BackupQuery {
    #[serde(default = "default_true")]
    records: bool,
    /// `android` (default) writes the Android app's text backup format and can
    /// be restored by the Android app. `json` writes the legacy JSON format of
    /// this port.
    #[serde(default = "default_backup_format")]
    format: String,
    /// Optional download file name, for example `stt_20260101_120000.backup`.
    name: Option<String>,
}

fn default_true() -> bool {
    true
}

fn default_backup_format() -> String {
    "android".to_string()
}

async fn get_backup(
    State(state): State<AppState>,
    Query(query): Query<BackupQuery>,
) -> AppResult<Response> {
    let now = state.now_ms();
    let conn = state.db.lock();
    if query.format == "json" {
        let backup = transfer::export_backup(&conn, query.records, now)?;
        let body = serde_json::to_string_pretty(&backup)?;
        let file_name = download_filename(
            query.name.as_deref(),
            format!("simple-time-tracker-backup-{now}.json"),
            ".json",
        );
        return Ok((
            [
                (
                    header::CONTENT_TYPE,
                    "application/json; charset=utf-8".to_string(),
                ),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{file_name}\""),
                ),
            ],
            body,
        )
            .into_response());
    }
    if query.format != "android" {
        return Err(AppError::bad(format!(
            "unknown backup format: {}",
            query.format
        )));
    }
    let body = android_backup::export_android_backup(&conn, query.records)?;
    // Match the Android app: stt_<date>_<time>.backup with a binary content type,
    // so Android file pickers that filter on application/* still offer the file.
    let stamp = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(now)
        .map(|dt| dt.format("%Y%m%d_%H%M%S").to_string())
        .unwrap_or_else(|| now.to_string());
    let file_name = download_filename(
        query.name.as_deref(),
        format!("stt_{stamp}.backup"),
        ".backup",
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
        ],
        body,
    )
        .into_response())
}

#[derive(Deserialize)]
struct RestoreQuery {
    #[serde(default)]
    settings: bool,
}

/// Restores a backup. The body is either the Android app's text backup format
/// (first line `app simple time tracker`) or a legacy JSON backup from this port.
async fn restore_backup(
    State(state): State<AppState>,
    Query(query): Query<RestoreQuery>,
    body: String,
) -> AppResult<Json<transfer::RestoreReport>> {
    let trimmed = body.trim_start_matches('\u{feff}').trim_start();
    let conn = state.db.lock();
    let report = if trimmed.starts_with('{') {
        let backup: transfer::BackupFile = serde_json::from_str(trimmed)
            .map_err(|err| AppError::bad(format!("invalid backup file: {err}")))?;
        transfer::restore_backup(&conn, &backup, query.settings)?
    } else {
        android_backup::import_android_backup(&conn, &body, query.settings)?
    };
    Ok(Json(report))
}

#[derive(Deserialize)]
struct CsvQuery {
    #[serde(default = "default_range")]
    range: String,
    name: Option<String>,
    #[serde(default)]
    position: i64,
    days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
    #[serde(default = "default_format")]
    format: String,
}

fn default_format() -> String {
    "local".to_string()
}

async fn export_csv(
    State(state): State<AppState>,
    Query(query): Query<CsvQuery>,
) -> AppResult<Response> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let params = RangeParams {
        range: query.range.clone(),
        position: query.position,
        days: query.days,
        from: query.from.clone(),
        to: query.to.clone(),
        tz: query.tz.clone(),
        now: query.now,
    };
    let range: ResolvedRange = resolve_range(&params, tz, now, &settings)?;
    let csv = transfer::export_csv(&conn, Some(&range), tz, query.format == "utc")?;
    let file_name = download_filename(
        query.name.as_deref(),
        "simple-time-tracker.csv".to_string(),
        ".csv",
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
        ],
        csv,
    )
        .into_response())
}

#[derive(Deserialize)]
struct ImportCsvQuery {
    tz: Option<String>,
}

async fn import_csv(
    State(state): State<AppState>,
    Query(query): Query<ImportCsvQuery>,
    body: String,
) -> AppResult<Json<transfer::CsvImportResult>> {
    let tz = parse_tz(query.tz.as_deref())?;
    let conn = state.db.lock();
    Ok(Json(transfer::import_csv(&conn, &body, tz)?))
}

#[derive(Deserialize)]
struct IcsQuery {
    #[serde(default = "default_range")]
    range: String,
    name: Option<String>,
    #[serde(default)]
    position: i64,
    days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    tz: Option<String>,
    now: Option<i64>,
}

async fn export_ics(
    State(state): State<AppState>,
    Query(query): Query<IcsQuery>,
) -> AppResult<Response> {
    let tz = parse_tz(query.tz.as_deref())?;
    let now = query.now.unwrap_or_else(|| state.now_ms());
    let conn = state.db.lock();
    let settings = db::get_settings(&conn);
    let params = RangeParams {
        range: query.range.clone(),
        position: query.position,
        days: query.days,
        from: query.from.clone(),
        to: query.to.clone(),
        tz: query.tz.clone(),
        now: query.now,
    };
    let range = resolve_range(&params, tz, now, &settings)?;
    let ics = transfer::export_ics(&conn, Some(&range), now)?;
    let file_name = download_filename(
        query.name.as_deref(),
        "simple-time-tracker.ics".to_string(),
        ".ics",
    );
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/calendar; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
        ],
        ics,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Data edit and presets
// ---------------------------------------------------------------------------

async fn delete_all_records(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    let deleted = transfer::delete_all_records(&conn)?;
    Ok(Json(json!({ "deleted": deleted })))
}

async fn clear_all_data(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let conn = state.db.lock();
    transfer::clear_all_data(&conn)?;
    Ok(Json(json!({ "ok": true })))
}

async fn add_defaults(
    State(state): State<AppState>,
) -> AppResult<Json<presets::DefaultPresetResult>> {
    let conn = state.db.lock();
    Ok(Json(presets::add_default_activities(&conn)?))
}

async fn seed_demo(
    State(state): State<AppState>,
    Query(query): Query<NowQuery>,
) -> AppResult<Json<presets::DemoResult>> {
    let tz = tz_of(&query)?;
    let now = now_of(&state, &query);
    let conn = state.db.lock();
    Ok(Json(presets::seed_demo(&conn, tz, now)?))
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

// ---------------------------------------------------------------------------
// Static assets
// ---------------------------------------------------------------------------

#[derive(rust_embed::RustEmbed)]
#[folder = "static/"]
struct Assets;

/// Stable content tag for an asset, used for `ETag` and conditional requests.
fn asset_etag(path: &str, bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.as_bytes().iter().chain(&[0u8]).chain(bytes.iter()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("\"{hash:016x}\"")
}

/// App code (HTML, JavaScript, CSS, manifest, service worker) must be
/// revalidated on every load so updates show up immediately; fonts and icons
/// can be cached for a day.
fn asset_cache_control(served_path: &str) -> &'static str {
    let is_code = served_path == "index.html"
        || served_path == "sw.js"
        || served_path == "manifest.webmanifest"
        || served_path == "app.css"
        || served_path.starts_with("js/");
    if is_code {
        "no-cache"
    } else {
        "public, max-age=86400"
    }
}

async fn static_handler(Path(path): Path<String>, headers: HeaderMap) -> Response {
    let path = path.trim_start_matches('/');
    if path.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    // `/static/...` URLs map onto files inside the embedded `static/` folder;
    // anything else (such as `manifest.webmanifest`) is looked up as-is.
    let candidate = if path.is_empty() { "index.html" } else { path };
    let candidate = candidate.strip_prefix("static/").unwrap_or(candidate);
    let (content, served_path) = match Assets::get(candidate) {
        Some(content) => (content, candidate.to_string()),
        // Allow extension-less routes to fall back to the SPA shell.
        None if !candidate.contains('.') => match Assets::get("index.html") {
            Some(content) => (content, "index.html".to_string()),
            None => return StatusCode::NOT_FOUND.into_response(),
        },
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let bytes = content.data.into_owned();
    let etag = asset_etag(&served_path, &bytes);
    let cache = asset_cache_control(&served_path);
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value.split(',').any(|part| {
                let tag = part.trim();
                tag == "*" || tag.trim_start_matches("W/") == etag
            })
        })
        .unwrap_or(false);
    if not_modified {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, etag),
                (header::CACHE_CONTROL, cache.to_string()),
            ],
        )
            .into_response();
    }
    let mime = mime_guess::from_path(&served_path).first_or_octet_stream();
    (
        [
            (header::CONTENT_TYPE, mime.as_ref().to_string()),
            (header::CACHE_CONTROL, cache.to_string()),
            (header::ETAG, etag),
        ],
        bytes,
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

pub fn api_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/state", get(get_state))
        .route("/api/settings", put(update_settings))
        .route("/api/record-types", post(create_record_type))
        .route(
            "/api/record-types/{id}",
            put(update_record_type).delete(delete_record_type),
        )
        .route("/api/record-types/{id}/archive", post(archive_record_type))
        .route("/api/record-types/{id}/restore", post(restore_record_type))
        .route("/api/record-types/{id}/start", post(start_timer))
        .route("/api/record-types/{id}/stop", post(stop_timer))
        .route("/api/record-types/reorder", post(reorder_record_types))
        .route("/api/running/stop-all", post(stop_all_running))
        .route(
            "/api/running/{type_id}",
            put(update_running).delete(delete_running),
        )
        .route("/api/categories", post(create_category))
        .route(
            "/api/categories/{id}",
            put(update_category).delete(delete_category),
        )
        .route("/api/tags", post(create_tag))
        .route("/api/tags/{id}", put(update_tag).delete(delete_tag))
        .route("/api/tags/{id}/archive", post(archive_tag))
        .route("/api/tags/{id}/restore", post(restore_tag))
        .route("/api/records", get(day_view).post(create_record))
        .route(
            "/api/records/{id}",
            put(update_record).delete(delete_record),
        )
        .route("/api/records/{id}/duplicate", post(duplicate_record))
        .route("/api/records/{id}/continue", post(continue_record))
        .route("/api/repeat", post(repeat_last))
        .route("/api/statistics", get(get_statistics))
        .route("/api/statistics/detail", get(get_statistics_detail))
        .route("/api/range", get(get_range_bounds))
        .route("/api/goals", get(get_goals).post(create_goal))
        .route("/api/goals/{id}", put(update_goal).delete(delete_goal))
        .route("/api/pomodoro", get(get_pomodoro))
        .route("/api/pomodoro/{action}", post(pomodoro_action))
        .route("/api/archive", get(get_archive))
        .route("/api/backup", get(get_backup))
        .route("/api/backup/restore", post(restore_backup))
        .route("/api/export/csv", get(export_csv))
        .route("/api/import/csv", post(import_csv))
        .route("/api/export/ics", get(export_ics))
        .route("/api/data/delete-records", post(delete_all_records))
        .route("/api/data/clear", post(clear_all_data))
        .route("/api/presets/default", post(add_defaults))
        .route("/api/demo", post(seed_demo))
        .route(
            "/api/{*path}",
            get(missing_api)
                .post(missing_api)
                .put(missing_api)
                .delete(missing_api),
        )
        // Backups and CSV imports can be several megabytes for long histories.
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(state)
}

async fn missing_api() -> AppError {
    AppError::not_found("unknown API endpoint")
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(api_router(state))
        .route("/", get(static_handler_root))
        .route("/{*path}", get(static_handler))
}

async fn static_handler_root(headers: HeaderMap) -> Response {
    static_handler(Path(String::new()), headers).await
}

/// Convenience for tests: an in-memory app state fixed at the given time.
pub fn test_state() -> AppState {
    let db = Db::open_in_memory().expect("in-memory database");
    AppState::new(db)
}

/// Ensures a connection can be opened for a file path.
pub fn open_db(path: &std::path::Path) -> AppResult<Arc<Db>> {
    Db::open(path)
}

/// Used by tests to seed records quickly.
pub fn create_record_direct(conn: &Connection, input: &RecordInput) -> AppResult<Record> {
    db::create_record(conn, input)
}
