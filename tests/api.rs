use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use simple_time_tracker::api::{self, AppState};
use simple_time_tracker::db::Db;
use tower::ServiceExt;

/// Tuesday 2026-03-10 12:00:00 UTC.
const NOW: i64 = 1773144000000;

fn utc(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> i64 {
    NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, min, s)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

fn new_app() -> AppState {
    let db = Db::open_in_memory().unwrap();
    AppState::with_now(db, NOW)
}

async fn raw(
    state: &AppState,
    method: Method,
    uri: &str,
    body: Option<&str>,
    content_type: Option<&str>,
) -> (StatusCode, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(ct) = content_type {
        builder = builder.header("content-type", ct);
    }
    let request = builder
        .body(match body {
            Some(b) => Body::from(b.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let response = api::router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

async fn call(
    state: &AppState,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let text = body.map(|b| b.to_string());
    let (status, response) = raw(
        state,
        method,
        uri,
        text.as_deref(),
        Some("application/json"),
    )
    .await;
    let value: Value = if response.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&response).unwrap_or_else(|_| json!({ "raw": response }))
    };
    (status, value)
}

async fn get_json(state: &AppState, uri: &str) -> Value {
    let (status, value) = call(state, Method::GET, uri, None).await;
    assert!(status.is_success(), "GET {uri} failed: {status} {value}");
    value
}

async fn create_type(state: &AppState, body: Value) -> Value {
    let (status, value) = call(state, Method::POST, "/api/record-types", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "create type failed: {value}");
    value
}

async fn start(state: &AppState, id: i64, now: i64, body: Value) -> Value {
    let (status, value) = call(
        state,
        Method::POST,
        &format!("/api/record-types/{id}/start?now={now}"),
        Some(body),
    )
    .await;
    assert!(status.is_success(), "start failed: {status} {value}");
    value
}

async fn stop(state: &AppState, id: i64, now: i64) -> Value {
    let (status, value) = call(
        state,
        Method::POST,
        &format!("/api/record-types/{id}/stop?now={now}"),
        Some(json!({})),
    )
    .await;
    assert!(status.is_success(), "stop failed: {status} {value}");
    value
}

async fn add_record(state: &AppState, type_id: i64, from: i64, to: i64, comment: &str) -> Value {
    let (status, value) = call(
        state,
        Method::POST,
        "/api/records",
        Some(json!({ "type_id": type_id, "time_started": from, "time_ended": to, "comment": comment })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "add record failed: {value}");
    value
}

// ---------------------------------------------------------------------------
// State, settings, CRUD
// ---------------------------------------------------------------------------

#[tokio::test]
async fn health_and_empty_state() {
    let app = new_app();
    let (status, health) = call(&app, Method::GET, "/api/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");

    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["record_types"].as_array().unwrap().len(), 0);
    assert_eq!(state["running"].as_array().unwrap().len(), 0);
    assert_eq!(state["settings"]["use_24h"], true);
    assert_eq!(state["settings"]["pomodoro"]["focus_secs"], 1500);
    assert_eq!(state["pomodoro"]["cycle_type"], "focus");
    assert_eq!(state["pomodoro"]["remaining_ms"], 1500 * 1000);
    assert_eq!(state["pomodoro"]["running"], false);
}

#[tokio::test]
async fn unknown_api_returns_json_404() {
    let app = new_app();
    let (status, value) = call(&app, Method::GET, "/api/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(value["error"].is_string());
}

#[tokio::test]
async fn settings_patch_merges_and_sanitizes() {
    let app = new_app();
    let (status, settings) = call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({
            "use_24h": false,
            "unknown_future_field": 123,
            "pomodoro": { "focus_secs": 600 },
            "cards_per_row": 99,
            "dark_mode": "purple"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["use_24h"], false);
    assert_eq!(settings["pomodoro"]["focus_secs"], 600);
    // Untouched nested fields keep their values.
    assert_eq!(settings["pomodoro"]["break_secs"], 300);
    // Invalid values fall back to defaults and are clamped.
    assert_eq!(settings["dark_mode"], "system");
    assert_eq!(settings["cards_per_row"], 10);

    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["settings"]["pomodoro"]["focus_secs"], 600);
    assert_eq!(state["pomodoro"]["remaining_ms"], 600 * 1000);
}

#[tokio::test]
async fn record_type_crud_and_validation() {
    let app = new_app();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/record-types",
        Some(json!({"name": "  ", "color": "#112233"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/record-types",
        Some(json!({"name": "A", "color": "red"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let read = create_type(
        &app,
        json!({"name": "Read", "icon": "book", "color": "#673ab7", "note": " books ", "hidden": true}),
    )
    .await;
    assert_eq!(read["name"], "Read");
    assert_eq!(read["color"], "#673AB7");
    assert_eq!(read["note"], "books");
    assert_eq!(read["hidden"], true);
    let read_id = read["id"].as_i64().unwrap();

    // Duplicate names are rejected regardless of case.
    let (status, err) = call(
        &app,
        Method::POST,
        "/api/record-types",
        Some(json!({"name": "read", "color": "#112233"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["error"], "Name already used");

    // Partial update keeps fields not present? The API is a full replace.
    let (status, updated) = call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read_id}"),
        Some(json!({"name": "Reading", "color": "#112233", "hidden": false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Reading");
    assert_eq!(updated["hidden"], false);
    assert_eq!(updated["icon"], "");

    // Renaming to its own name is allowed.
    let (status, _) = call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read_id}"),
        Some(json!({"name": "Reading", "color": "#112233"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let work = create_type(&app, json!({"name": "Work", "color": "#4CAF50"})).await;
    let work_id = work["id"].as_i64().unwrap();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/record-types/reorder",
        Some(json!({"ids": [work_id, read_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["record_types"][0]["name"], "Work");
    assert_eq!(state["record_types"][1]["name"], "Reading");

    // Deleting removes the activity and its records.
    add_record(
        &app,
        read_id,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "",
    )
    .await;
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/record-types/{read_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["record_types"].as_array().unwrap().len(), 1);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/record-types/{read_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn category_and_tag_crud_with_relations() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await;
    let read_id = read["id"].as_i64().unwrap();

    let (status, learning) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Learning", "color": "#673AB7"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let learning_id = learning["id"].as_i64().unwrap();
    let (status, place) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Place", "color": "#009688"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let place_id = place["id"].as_i64().unwrap();
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "learning", "color": "#009688"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Typed tag restricted to Read, numeric with a suffix.
    let (status, book) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Book", "icon": "book", "color": "#673AB7", "value_type": 1, "value_suffix": " pages", "record_type_ids": [read_id]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let book_id = book["id"].as_i64().unwrap();
    assert_eq!(book["record_type_ids"], json!([read_id]));
    // Common tag (no activity restriction).
    let (_, mood) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Mood", "color": "#9C27B0"})),
    )
    .await;
    let mood_id = mood["id"].as_i64().unwrap();
    assert_eq!(mood["record_type_ids"], json!([]));

    // Assign category and default tag to the activity.
    let (status, updated) = call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read_id}"),
        Some(json!({
            "name": "Read", "color": "#673AB7",
            "category_ids": [learning_id, 999],
            "default_tag_ids": [book_id],
            "tag_ids": [999]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["category_ids"], json!([learning_id]));
    assert_eq!(updated["default_tag_ids"], json!([book_id]));
    assert_eq!(updated["tag_ids"], json!([]));

    // Non-numeric tag drops values on records.
    let (status, record) = call(
        &app,
        Method::POST,
        "/api/records",
        Some(json!({
            "type_id": read_id,
            "time_started": utc(2026, 3, 10, 9, 0, 0),
            "time_ended": utc(2026, 3, 10, 10, 0, 0),
            "tags": [{"tag_id": mood_id, "value": 5}, {"tag_id": book_id, "value": 42.5}, {"tag_id": book_id, "value": 1}]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        record["tags"],
        json!([{"tag_id": book_id, "value": 42.5}, {"tag_id": mood_id, "value": null}])
    );

    // Unknown tag id is rejected.
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/records",
        Some(json!({"type_id": read_id, "time_started": 1000, "time_ended": 2000, "tags": [{"tag_id": 999}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Deleting a category removes it from the activity and drops its goals.
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/goals",
        Some(json!({
            "owner_type": 1, "owner_id": place_id, "range": 1, "goal_type": 0, "value": 600
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/categories/{place_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["goals"].as_array().unwrap().len(), 0);
    assert_eq!(
        state["record_types"][0]["category_ids"],
        json!([learning_id])
    );

    // Deleting a tag untags records.
    let (status, _) = call(&app, Method::DELETE, &format!("/api/tags/{book_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(
        day["records"][0]["tags"],
        json!([{"tag_id": mood_id, "value": null}])
    );
}

// ---------------------------------------------------------------------------
// Timers
// ---------------------------------------------------------------------------

#[tokio::test]
async fn start_and_stop_timer_creates_record() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await;
    let id = read["id"].as_i64().unwrap();
    let started_at = utc(2026, 3, 10, 11, 0, 0);

    let outcome = start(&app, id, started_at, json!({"comment": " Moby Dick "})).await;
    assert_eq!(outcome["started"], true);
    let state = get_json(&app, &format!("/api/state?now={started_at}&tz=UTC")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 1);
    assert_eq!(state["running"][0]["comment"], "Moby Dick");
    assert_eq!(state["running"][0]["time_started"], started_at);

    // Starting again is a no-op.
    let outcome = start(&app, id, started_at + 5000, json!({})).await;
    assert_eq!(outcome["started"], false);

    let outcome = stop(&app, id, started_at + 1_500_000).await;
    assert_eq!(outcome["stopped"], true);
    let record = &outcome["record"];
    assert_eq!(record["time_started"], started_at);
    assert_eq!(record["time_ended"], started_at + 1_500_000);
    assert_eq!(record["comment"], "Moby Dick");
    let state = get_json(&app, &format!("/api/state?now={started_at}&tz=UTC")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 0);
    // Stopping again is a no-op.
    let outcome = stop(&app, id, started_at + 2_000_000).await;
    assert_eq!(outcome["stopped"], false);
}

#[tokio::test]
async fn start_clamps_to_now_and_floors_millis() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await;
    let id = read["id"].as_i64().unwrap();
    // A future start time is clamped to now, and millis are dropped.
    start(&app, id, NOW, json!({"time_started": NOW + 60_000})).await;
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["running"][0]["time_started"], NOW);
}

#[tokio::test]
async fn default_tags_are_applied_when_no_tags_given() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await;
    let id = read["id"].as_i64().unwrap();
    let (_, tag) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Book", "color": "#673AB7"})),
    )
    .await;
    let tag_id = tag["id"].as_i64().unwrap();
    let (_, other) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Mood", "color": "#9C27B0"})),
    )
    .await;
    let other_id = other["id"].as_i64().unwrap();
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{id}"),
        Some(json!({"name": "Read", "color": "#673AB7", "default_tag_ids": [tag_id]})),
    )
    .await;

    // No tags in request -> default tags are applied.
    start(&app, id, NOW, json!({})).await;
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(
        state["running"][0]["tags"],
        json!([{"tag_id": tag_id, "value": null}])
    );
    // Update running replaces comment and tags.
    let (status, running) = call(
        &app,
        Method::PUT,
        &format!("/api/running/{id}"),
        Some(json!({"comment": "Chapter 1", "tags": [{"tag_id": other_id}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(running["comment"], "Chapter 1");
    assert_eq!(
        running["tags"],
        json!([{"tag_id": other_id, "value": null}])
    );

    // Explicit tags in request are used as-is (no defaults added).
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/api/record-types/{id}/stop?now={}", NOW + 60_000),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    start(
        &app,
        id,
        NOW + 120_000,
        json!({"tags": [{"tag_id": other_id}]}),
    )
    .await;
    let state = get_json(&app, &format!("/api/state?now={}&tz=UTC", NOW + 120_000)).await;
    assert_eq!(
        state["running"][0]["tags"],
        json!([{"tag_id": other_id, "value": null}])
    );
}

#[tokio::test]
async fn instant_activities_create_a_record_without_running() {
    let app = new_app();
    let coffee = create_type(
        &app,
        json!({"name": "Coffee", "color": "#03A9F4", "default_duration_secs": 600}),
    )
    .await;
    let id = coffee["id"].as_i64().unwrap();
    let outcome = start(&app, id, NOW, json!({"comment": "espresso"})).await;
    assert_eq!(outcome["started"], true);
    assert_eq!(outcome["instant_record"]["time_started"], NOW);
    assert_eq!(outcome["instant_record"]["time_ended"], NOW + 600_000);
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn multitasking_setting_controls_stopping_other_timers() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b = create_type(&app, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();

    // Multitasking allowed by default: both run.
    start(&app, a, NOW - 120_000, json!({})).await;
    start(&app, b, NOW - 60_000, json!({})).await;
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 2);

    // Turning multitasking off stops the other timers when one starts.
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"allow_multitasking": false})),
    )
    .await;
    stop(&app, a, NOW - 30_000).await;
    start(&app, a, NOW, json!({})).await;
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    let running: Vec<i64> = state["running"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["type_id"].as_i64().unwrap())
        .collect();
    assert_eq!(running, vec![a]);
    // B was saved with the time it ran.
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    let saved_b = day["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["type_id"] == b)
        .unwrap();
    assert_eq!(saved_b["time_started"], NOW - 60_000);
    assert_eq!(saved_b["time_ended"], NOW);
}

#[tokio::test]
async fn ignore_short_records_discards_tiny_timers() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"ignore_short_records_secs": 10})),
    )
    .await;

    start(&app, a, NOW, json!({})).await;
    let outcome = stop(&app, a, NOW + 10_000).await;
    assert_eq!(outcome["stopped"], true);
    assert_eq!(outcome["discarded"], true);
    assert!(outcome["record"].is_null());

    start(&app, a, NOW, json!({})).await;
    let outcome = stop(&app, a, NOW + 11_000).await;
    assert_eq!(outcome["discarded"], false);
    assert_eq!(outcome["record"]["time_ended"], NOW + 11_000);
}

#[tokio::test]
async fn repeat_last_continue_and_duplicate() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b = create_type(&app, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();

    // No records yet.
    let (status, outcome) = call(
        &app,
        Method::POST,
        &format!("/api/repeat?now={NOW}"),
        Some(json!({"mode": "last"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["started"], false);

    let r1 = add_record(
        &app,
        a,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "first",
    )
    .await;
    let _r2 = add_record(
        &app,
        b,
        utc(2026, 3, 10, 10, 30, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "second",
    )
    .await;

    // Repeat last starts B with its comment; repeating again is a no-op.
    let (_, outcome) = call(
        &app,
        Method::POST,
        &format!("/api/repeat?now={NOW}"),
        Some(json!({"mode": "last"})),
    )
    .await;
    assert_eq!(outcome["started"], true);
    let state = get_json(&app, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["running"][0]["type_id"], b);
    assert_eq!(state["running"][0]["comment"], "second");
    let (_, outcome) = call(
        &app,
        Method::POST,
        &format!("/api/repeat?now={NOW}"),
        Some(json!({"mode": "last"})),
    )
    .await;
    assert_eq!(outcome["started"], false);
    let outcome = stop(&app, b, NOW + 60_000).await;
    assert_eq!(outcome["stopped"], true);
    // A timer stopped in its first second is discarded rather than saved as a zero-length record.
    start(&app, a, NOW + 120_000, json!({})).await;
    let outcome = stop(&app, a, NOW + 120_000).await;
    assert_eq!(outcome["discarded"], true);

    // On a fresh app with only the two original records, repeat "before last" picks A.
    let app2 = new_app();
    let a2 = create_type(&app2, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b2 = create_type(&app2, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();
    let r1b = add_record(
        &app2,
        a2,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "first",
    )
    .await;
    add_record(
        &app2,
        b2,
        utc(2026, 3, 10, 10, 30, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "second",
    )
    .await;
    let (_, outcome) = call(
        &app2,
        Method::POST,
        &format!("/api/repeat?now={NOW}"),
        Some(json!({"mode": "before_last"})),
    )
    .await;
    assert_eq!(outcome["started"], true);
    let state = get_json(&app2, &format!("/api/state?now={NOW}&tz=UTC")).await;
    assert_eq!(state["running"][0]["type_id"], a2);
    assert_eq!(state["running"][0]["comment"], "first");

    // Duplicate creates a copy with a new id.
    let r1_id = r1b["id"].as_i64().unwrap();
    let (status, copy) = call(
        &app2,
        Method::POST,
        &format!("/api/records/{r1_id}/duplicate"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_ne!(copy["id"].as_i64().unwrap(), r1_id);
    assert_eq!(copy["time_started"], r1b["time_started"]);

    // Continuing while the same activity is already tracked leaves the record alone.
    let (status, outcome) = call(
        &app2,
        Method::POST,
        &format!("/api/records/{r1_id}/continue?now={NOW}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["started"], false);
    let day = get_json(
        &app2,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    let ids: Vec<i64> = day["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&r1_id));

    // After stopping the timer, continue deletes the record and starts tracking at now.
    stop(&app2, a2, NOW + 60_000).await;
    let (status, outcome) = call(
        &app2,
        Method::POST,
        &format!("/api/records/{r1_id}/continue?now={}", NOW + 120_000),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(outcome["started"], true);
    let day = get_json(
        &app2,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={}", NOW + 120_000),
    )
    .await;
    let ids: Vec<i64> = day["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    assert!(!ids.contains(&r1_id));
    let state = get_json(&app2, &format!("/api/state?now={}&tz=UTC", NOW + 120_000)).await;
    assert_eq!(state["running"][0]["type_id"], a2);
    assert_eq!(state["running"][0]["comment"], "first");
    let _ = r1;
}

#[tokio::test]
async fn day_view_reports_records_running_and_untracked_gaps() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    // First record ever starts at 09:00 today.
    add_record(
        &app,
        a,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "",
    )
    .await;
    add_record(
        &app,
        a,
        utc(2026, 3, 10, 10, 30, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "",
    )
    .await;

    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["date"], "2026-03-10");
    assert_eq!(day["is_today"], true);
    assert_eq!(day["records"].as_array().unwrap().len(), 2);
    // Gaps: 10:00-10:30 and 11:00-12:00 (bounded by now).
    assert_eq!(
        day["untracked"],
        json!([
            [utc(2026, 3, 10, 10, 0, 0), utc(2026, 3, 10, 10, 30, 0)],
            [utc(2026, 3, 10, 11, 0, 0), NOW]
        ])
    );

    // A later day has records only if they overlap it; days before the first record have no untracked time.
    let earlier = get_json(
        &app,
        &format!("/api/records?date=2026-03-09&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(earlier["is_today"], false);
    assert_eq!(earlier["records"].as_array().unwrap().len(), 0);
    assert_eq!(earlier["untracked"], json!([]));

    // Running records are listed and cover untracked time.
    let start_at = utc(2026, 3, 10, 11, 15, 0);
    start(&app, a, start_at, json!({})).await;
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["running"].as_array().unwrap().len(), 1);
    assert_eq!(
        day["untracked"],
        json!([
            [utc(2026, 3, 10, 10, 0, 0), utc(2026, 3, 10, 10, 30, 0)],
            [utc(2026, 3, 10, 11, 0, 0), start_at]
        ])
    );
}

#[tokio::test]
async fn untracked_respects_cutoff_days_and_time_window() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    // First record: yesterday 09:00-09:10. Now: Tuesday 12:00.
    add_record(
        &app,
        a,
        utc(2026, 3, 9, 9, 0, 0),
        utc(2026, 3, 9, 9, 10, 0),
        "",
    )
    .await;

    let yesterday = "date=2026-03-09&tz=UTC";
    // Gap from 09:10 to midnight, then today 00:00-12:00.
    let day = get_json(&app, &format!("/api/records?{yesterday}&now={NOW}")).await;
    assert_eq!(
        day["untracked"],
        json!([[utc(2026, 3, 9, 9, 10, 0), utc(2026, 3, 10, 0, 0, 0)]])
    );
    let today = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(
        today["untracked"],
        json!([[utc(2026, 3, 10, 0, 0, 0), NOW]])
    );

    // Ignore short untracked: cutoff of 3 hours removes nothing in the day view, but a
    // short gap between records disappears.
    add_record(
        &app,
        a,
        utc(2026, 3, 10, 12, 0, 0),
        utc(2026, 3, 10, 12, 30, 0),
        "",
    )
    .await;
    add_record(
        &app,
        a,
        utc(2026, 3, 10, 12, 35, 0),
        utc(2026, 3, 10, 12, 40, 0),
        "",
    )
    .await;
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"ignore_short_untracked_secs": 600})),
    )
    .await;
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    // 00:00-12:00 stays (12h > 10m), the 5 minute gap is dropped.
    assert_eq!(
        day["untracked"],
        json!([[utc(2026, 3, 10, 0, 0, 0), utc(2026, 3, 10, 12, 0, 0)]])
    );

    // Only count selected weekdays: Tuesday only (index 1 in Monday-first string).
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({
            "ignore_short_untracked_secs": 0,
            "untracked_days_of_week": "0100000"
        })),
    )
    .await;
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-09&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["untracked"], json!([]));
    // Untracked time never extends into the future, so the records after `now`
    // do not open a gap, and Tuesday (today) keeps its morning gap.
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(
        day["untracked"],
        json!([[utc(2026, 3, 10, 0, 0, 0), utc(2026, 3, 10, 12, 0, 0)]])
    );

    // Time-of-day window 09:00-10:00 on all days.
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({
            "untracked_days_of_week": "1111111",
            "untracked_range_enabled": true,
            "untracked_range_start_secs": 9 * 3600,
            "untracked_range_end_secs": 10 * 3600
        })),
    )
    .await;
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(
        day["untracked"],
        json!([[utc(2026, 3, 10, 9, 0, 0), utc(2026, 3, 10, 10, 0, 0)]])
    );
    // Hidden altogether when disabled.
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"show_untracked_in_records": false})),
    )
    .await;
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["untracked"], json!([]));
}

#[tokio::test]
async fn overlapping_records_and_midnight_spanning_records() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b = create_type(&app, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();
    // A sleeps from yesterday 23:00 to today 07:00.
    add_record(
        &app,
        a,
        utc(2026, 3, 9, 23, 0, 0),
        utc(2026, 3, 10, 7, 0, 0),
        "sleep",
    )
    .await;
    // B overlaps A from 06:00 to 08:00.
    add_record(
        &app,
        b,
        utc(2026, 3, 10, 6, 0, 0),
        utc(2026, 3, 10, 8, 0, 0),
        "",
    )
    .await;

    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"].as_array().unwrap().len(), 2);
    // Covered until 08:00, then untracked until now.
    assert_eq!(day["untracked"], json!([[utc(2026, 3, 10, 8, 0, 0), NOW]]));
    // Invalid record ranges are rejected.
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/records",
        Some(json!({"type_id": a, "time_started": 5000, "time_ended": 5000})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn record_update_and_delete() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b = create_type(&app, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();
    let record = add_record(
        &app,
        a,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "old",
    )
    .await;
    let id = record["id"].as_i64().unwrap();
    let (status, updated) = call(
        &app,
        Method::PUT,
        &format!("/api/records/{id}"),
        Some(json!({"type_id": b, "time_started": utc(2026, 3, 10, 9, 30, 0), "time_ended": utc(2026, 3, 10, 11, 15, 0), "comment": "new"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["type_id"], b);
    assert_eq!(updated["comment"], "new");
    assert_eq!(updated["time_ended"], utc(2026, 3, 10, 11, 15, 0));

    let (status, _) = call(&app, Method::DELETE, &format!("/api/records/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"].as_array().unwrap().len(), 0);
    let (status, _) = call(&app, Method::PATCH, "/api/records/1", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

/// Builds a small data set: A (category X) and B (category Y) from 10:00 to 11:00,
/// A again from 11:30 to 12:00 (running), tags on some records.
async fn stats_fixture() -> (AppState, i64, i64, i64, i64, i64) {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    let b = create_type(&app, json!({"name": "B", "color": "#222222"})).await["id"]
        .as_i64()
        .unwrap();
    let c = create_type(&app, json!({"name": "C", "color": "#333333"})).await["id"]
        .as_i64()
        .unwrap();
    let (_, cat_x) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "X", "color": "#111111"})),
    )
    .await;
    let (_, cat_y) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Y", "color": "#222222"})),
    )
    .await;
    let x = cat_x["id"].as_i64().unwrap();
    let y = cat_y["id"].as_i64().unwrap();
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{a}"),
        Some(json!({"name": "A", "color": "#111111", "category_ids": [x]})),
    )
    .await;
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{b}"),
        Some(json!({"name": "B", "color": "#222222", "category_ids": [y]})),
    )
    .await;
    let (_, tag1) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "T1", "color": "#111111"})),
    )
    .await;
    let (_, tag2) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "T2", "color": "#222222"})),
    )
    .await;
    let t1 = tag1["id"].as_i64().unwrap();
    let t2 = tag2["id"].as_i64().unwrap();

    // A 10:00-11:00 with tag T1.
    let (_, r1) = call(&app, Method::POST, "/api/records", Some(json!({
        "type_id": a, "time_started": utc(2026, 3, 10, 10, 0, 0), "time_ended": utc(2026, 3, 10, 11, 0, 0),
        "tags": [{"tag_id": t1}]
    }))).await;
    let _ = r1;
    // B 10:00-11:00 with both tags (overlapping A is okay).
    call(&app, Method::POST, "/api/records", Some(json!({
        "type_id": b, "time_started": utc(2026, 3, 10, 10, 0, 0), "time_ended": utc(2026, 3, 10, 11, 0, 0),
        "tags": [{"tag_id": t1}, {"tag_id": t2}]
    }))).await;
    // C 11:00-11:20 without tags.
    call(&app, Method::POST, "/api/records", Some(json!({
        "type_id": c, "time_started": utc(2026, 3, 10, 11, 0, 0), "time_ended": utc(2026, 3, 10, 11, 20, 0)
    }))).await;
    // A running from 11:30 until now (12:00).
    start(&app, a, utc(2026, 3, 10, 11, 30, 0), json!({})).await;
    (app, a, b, c, t1, t2)
}

fn item<'a>(response: &'a Value, id: i64) -> Option<&'a Value> {
    response["items"].as_array()?.iter().find(|i| i["id"] == id)
}

#[tokio::test]
async fn statistics_by_activity_with_untracked_running_and_shares() {
    let (app, a, _b, c, _t1, _t2) = stats_fixture().await;
    // 10:00-12:00: A has 60 + 30 = 90m, B 60m, C 20m, untracked 10m (11:20-11:30).
    let stats = get_json(
        &app,
        &format!("/api/statistics?range=custom&from=2026-03-10&to=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(stats["filter"], "activity");
    assert_eq!(stats["from"], utc(2026, 3, 10, 0, 0, 0));
    assert_eq!(stats["to"], utc(2026, 3, 11, 0, 0, 0));

    let a_item = item(&stats, a).unwrap();
    assert_eq!(a_item["duration_ms"], 90 * 60_000);
    assert_eq!(a_item["count"], 2);
    assert_eq!(a_item["running_count"], 1);
    let b_item = item(&stats, _b).unwrap();
    assert_eq!(b_item["duration_ms"], 60 * 60_000);
    let c_item = item(&stats, c).unwrap();
    assert_eq!(c_item["duration_ms"], 20 * 60_000);
    let untracked = item(&stats, -1).unwrap();
    assert_eq!(untracked["duration_ms"], 10 * 60_000);
    // Shares are relative to all tracked and untracked time (180m total).
    assert!((a_item["share"].as_f64().unwrap() - 0.5).abs() < 1e-9);
    assert!((untracked["share"].as_f64().unwrap() - 10.0 / 180.0).abs() < 1e-9);
    // Total tracked excludes untracked time.
    assert_eq!(stats["total_duration_ms"], 170 * 60_000);
    assert_eq!(stats["untracked_duration_ms"], 10 * 60_000);
    // Sorted by duration descending.
    let ids: Vec<i64> = stats["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![a, _b, c, -1]);
}

#[tokio::test]
async fn statistics_by_category_and_tag() {
    let (app, a, b, c, t1, t2) = stats_fixture().await;
    let base =
        format!("/api/statistics?range=custom&from=2026-03-10&to=2026-03-10&tz=UTC&now={NOW}");

    // Categories: X (A: 90m), Y (B: 60m), uncategorized (C: 20m), untracked (10m).
    let by_cat = get_json(&app, &format!("{base}&filter=category")).await;
    let ids_cat: Vec<i64> = by_cat["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_i64().unwrap())
        .collect();
    assert!(ids_cat.contains(&-2));
    assert!(ids_cat.contains(&-1));
    let uncat = item(&by_cat, -2).unwrap();
    assert_eq!(uncat["duration_ms"], 20 * 60_000);
    // The uncategorized bucket only holds C.
    let cat_x_id = by_cat["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["duration_ms"] == 90 * 60_000)
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let _ = (a, b, c);

    // Tags: T1 on A (1h) and B (1h) => 120m (the running A has no tags), T2 on B => 60m,
    // untagged C => 20m, untracked => 10m.
    let by_tag = get_json(&app, &format!("{base}&filter=tag")).await;
    let t1_item = item(&by_tag, t1).unwrap();
    assert_eq!(t1_item["duration_ms"], 120 * 60_000);
    assert_eq!(t1_item["count"], 2);
    assert_eq!(item(&by_tag, t2).unwrap()["duration_ms"], 60 * 60_000);
    // Untagged: C (20m) and the running A (30m, started without tags).
    assert_eq!(item(&by_tag, -2).unwrap()["duration_ms"], 50 * 60_000);
    assert_eq!(item(&by_tag, -1).unwrap()["duration_ms"], 10 * 60_000);
    assert!(cat_x_id > 0);
}

#[tokio::test]
async fn statistics_exclusions_and_untracked_setting() {
    let (app, a, b, _c, _t1, _t2) = stats_fixture().await;
    let base =
        format!("/api/statistics?range=custom&from=2026-03-10&to=2026-03-10&tz=UTC&now={NOW}");

    // Excluding untracked and C removes them from items and the total.
    let filtered = get_json(&app, &format!("{base}&exclude=-1,{}", _c)).await;
    assert!(item(&filtered, -1).is_none());
    assert!(item(&filtered, _c).is_none());
    assert_eq!(filtered["total_duration_ms"], 150 * 60_000);
    assert_eq!(filtered["all_filtered_out"], false);

    // Hide untracked time globally.
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"show_untracked_in_statistics": false})),
    )
    .await;
    let no_untracked = get_json(&app, &format!("{base}")).await;
    assert!(item(&no_untracked, -1).is_none());
    assert_eq!(no_untracked["total_duration_ms"], 170 * 60_000);

    // Excluding every activity and untracked marks everything as filtered out.
    let all_excluded = get_json(&app, &format!("{base}&exclude={a},{b},{}", _c)).await;
    assert_eq!(all_excluded["all_filtered_out"], true);
    assert_eq!(all_excluded["items"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn statistics_clip_records_to_range_and_support_all_range() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    // A long record yesterday 23:00 - today 01:00 (2h).
    add_record(
        &app,
        a,
        utc(2026, 3, 9, 23, 0, 0),
        utc(2026, 3, 10, 1, 0, 0),
        "",
    )
    .await;
    // Today 10:00-11:00.
    add_record(
        &app,
        a,
        utc(2026, 3, 10, 10, 0, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "",
    )
    .await;

    // Today clip: only 1h of the midnight record + 1h = 2h, count 2.
    let today = get_json(&app, &format!("/api/statistics?range=day&tz=UTC&now={NOW}")).await;
    let item_today = item(&today, a).unwrap();
    assert_eq!(item_today["duration_ms"], 2 * 3_600_000);
    assert_eq!(item_today["count"], 2);
    // Untracked today: first record ever starts yesterday 23:00; today covered 00:00-01:00, gap 01:00-10:00, 11:00-12:00.
    assert_eq!(item(&today, -1).unwrap()["duration_ms"], 10 * 3_600_000);

    // All time: full durations 2h + 1h = 3h, count 2.
    let all = get_json(&app, &format!("/api/statistics?range=all&tz=UTC&now={NOW}")).await;
    assert_eq!(all["is_all"], true);
    assert_eq!(item(&all, a).unwrap()["duration_ms"], 3 * 3_600_000);
    assert_eq!(item(&all, a).unwrap()["count"], 2);
    // All untracked spans from first record start (yesterday 23:00) to now.
    assert_eq!(item(&all, -1).unwrap()["duration_ms"], 10 * 3_600_000);
}

// ---------------------------------------------------------------------------
// Statistics detail
// ---------------------------------------------------------------------------

#[tokio::test]
async fn statistics_detail_daily_buckets_and_summary() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    let other = create_type(&app, json!({"name": "Other", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    // Read records on Mar 8, 9 and 10 (today).
    add_record(
        &app,
        read,
        utc(2026, 3, 8, 20, 0, 0),
        utc(2026, 3, 8, 20, 30, 0),
        "",
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 9, 20, 0, 0),
        utc(2026, 3, 9, 21, 0, 0),
        "",
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 8, 0, 0),
        utc(2026, 3, 10, 8, 15, 0),
        "",
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 9, 45, 0),
        "",
    )
    .await;
    add_record(
        &app,
        other,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "",
    )
    .await;

    // All-time detail with the last 5 daily buckets ending today.
    let detail = get_json(
        &app,
        &format!("/api/statistics/detail?range=all&filter=activity&id={read}&period=day&length=5&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(detail["is_all"], true);
    assert_eq!(detail["period"], "day");
    let buckets = detail["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 5);
    // Buckets cover Mar 6..Mar 10.
    assert_eq!(buckets[0]["from"], utc(2026, 3, 6, 0, 0, 0));
    assert_eq!(buckets[4]["from"], utc(2026, 3, 10, 0, 0, 0));
    assert_eq!(buckets[0]["duration_ms"], 0);
    assert_eq!(buckets[2]["duration_ms"], 30 * 60_000);
    assert_eq!(buckets[3]["duration_ms"], 60 * 60_000);
    assert_eq!(buckets[4]["duration_ms"], 60 * 60_000);

    assert_eq!(detail["total_duration_ms"], 150 * 60_000);
    assert_eq!(detail["total_count"], 4);
    // Whole range average over the 5 buckets; non-empty average over 3.
    assert_eq!(detail["average_per_bucket_ms"], 30 * 60_000);
    assert_eq!(detail["average_non_empty_ms"], 50 * 60_000);
    assert_eq!(detail["non_empty_buckets"], 3);
    assert_eq!(detail["shortest_ms"], 15 * 60_000);
    assert_eq!(detail["longest_ms"], 60 * 60_000);
    assert_eq!(detail["average_record_ms"], 37 * 60_000 + 30_000);
    assert_eq!(detail["first_record_ms"], utc(2026, 3, 8, 20, 0, 0));
    assert_eq!(detail["last_record_ms"], utc(2026, 3, 10, 9, 45, 0));
    // Tracked on Mar 8, 9, 10: longest streak 3, current streak 3.
    assert_eq!(detail["days_tracked"], 3);
    assert_eq!(detail["streak_longest_days"], 3);
    assert_eq!(detail["streak_current_days"], 3);
}

#[tokio::test]
async fn statistics_detail_periods_ranges_and_untracked() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    add_record(
        &app,
        read,
        utc(2026, 2, 20, 10, 0, 0),
        utc(2026, 2, 20, 11, 0, 0),
        "",
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 10, 0, 0),
        utc(2026, 3, 10, 11, 0, 0),
        "",
    )
    .await;

    // Monthly buckets for the year 2026.
    let detail = get_json(
        &app,
        &format!("/api/statistics/detail?range=year&filter=activity&id={read}&period=month&tz=UTC&now={NOW}"),
    )
    .await;
    let buckets = detail["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 12);
    assert_eq!(buckets[1]["duration_ms"], 3_600_000); // February
    assert_eq!(buckets[2]["duration_ms"], 3_600_000); // March
    assert_eq!(detail["total_duration_ms"], 2 * 3_600_000);
    assert_eq!(detail["total_count"], 2);
    // Streak: tracked Feb 20 and Mar 10 -> longest 1. The year range includes today,
    // and today is tracked, so the current streak is 1.
    assert_eq!(detail["streak_longest_days"], 1);
    assert_eq!(detail["streak_current_days"], 1);
    assert_eq!(detail["days_tracked"], 2);

    // Day range: a single bucket, the selected day.
    let day = get_json(
        &app,
        &format!("/api/statistics/detail?range=day&filter=activity&id={read}&tz=UTC&now={NOW}"),
    )
    .await;
    let buckets = day["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 1);
    assert_eq!(buckets[0]["from"], utc(2026, 3, 10, 0, 0, 0));
    assert_eq!(day["total_duration_ms"], 3_600_000);

    // Week range: 7 daily buckets starting Monday.
    let week = get_json(
        &app,
        &format!("/api/statistics/detail?range=week&filter=activity&id={read}&tz=UTC&now={NOW}"),
    )
    .await;
    let buckets = week["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 7);
    assert_eq!(buckets[0]["from"], utc(2026, 3, 9, 0, 0, 0));
    assert_eq!(buckets[1]["duration_ms"], 3_600_000);
    // This week includes today, which is tracked, so the current streak is 1.
    assert_eq!(week["streak_current_days"], 1);

    // Untracked detail: today has 10:00-11:00 tracked, so untracked 00:00-10:00 + 11:00-12:00 = 11h.
    let untracked = get_json(
        &app,
        &format!("/api/statistics/detail?range=day&filter=activity&id=-1&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(untracked["total_duration_ms"], 11 * 3_600_000);
    assert_eq!(untracked["buckets"][0]["duration_ms"], 11 * 3_600_000);

    // Unknown id gives zeroed stats, invalid period is rejected.
    let (status, _) = call(
        &app,
        Method::GET,
        &format!("/api/statistics/detail?range=day&filter=activity&id={read}&period=century&tz=UTC&now={NOW}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn statistics_detail_week_and_last_ranges() {
    let app = new_app();
    let a = create_type(&app, json!({"name": "A", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    // Records: last Wednesday (Mar 4) 10:00-11:00, and Saturday Mar 7 10:00-10:30.
    add_record(
        &app,
        a,
        utc(2026, 3, 4, 10, 0, 0),
        utc(2026, 3, 4, 11, 0, 0),
        "",
    )
    .await;
    add_record(
        &app,
        a,
        utc(2026, 3, 7, 10, 0, 0),
        utc(2026, 3, 7, 10, 30, 0),
        "",
    )
    .await;

    // Last 4 days: Mar 7..Mar 10.
    let last = get_json(
        &app,
        &format!(
            "/api/statistics/detail?range=last&days=4&filter=activity&id={a}&tz=UTC&now={NOW}"
        ),
    )
    .await;
    let buckets = last["buckets"].as_array().unwrap();
    assert_eq!(buckets.len(), 4);
    assert_eq!(buckets[0]["from"], utc(2026, 3, 7, 0, 0, 0));
    assert_eq!(buckets[0]["duration_ms"], 30 * 60_000);
    assert_eq!(last["total_duration_ms"], 30 * 60_000);
}

// ---------------------------------------------------------------------------
// Goals
// ---------------------------------------------------------------------------

#[tokio::test]
async fn goals_progress_limits_and_day_filters() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    let (_, cat) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Learning", "color": "#673AB7"})),
    )
    .await;
    let cat_id = cat["id"].as_i64().unwrap();
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read}"),
        Some(json!({"name": "Read", "color": "#673AB7", "category_ids": [cat_id]})),
    )
    .await;
    let (_, tag) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Book", "color": "#673AB7"})),
    )
    .await;
    let tag_id = tag["id"].as_i64().unwrap();

    // Validation.
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/goals",
        Some(json!({"owner_type": 0, "owner_id": read, "range": 1, "goal_type": 0, "value": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &app,
        Method::POST,
        "/api/goals",
        Some(json!({"owner_type": 0, "owner_id": 999, "range": 1, "goal_type": 0, "value": 60})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Daily duration goal (30m), weekly count goal (2), daily limit (20m) on category, tag goal too.
    let (_, g_daily) = call(&app, Method::POST, "/api/goals", Some(json!({"owner_type": 0, "owner_id": read, "range": 1, "goal_type": 0, "subtype": 0, "value": 1800}))).await;
    let (_, g_limit) = call(&app, Method::POST, "/api/goals", Some(json!({"owner_type": 1, "owner_id": cat_id, "range": 1, "goal_type": 0, "subtype": 1, "value": 1200}))).await;
    let (_, g_weekly) = call(&app, Method::POST, "/api/goals", Some(json!({"owner_type": 0, "owner_id": read, "range": 2, "goal_type": 1, "subtype": 0, "value": 2}))).await;
    let (_, g_tag) = call(&app, Method::POST, "/api/goals", Some(json!({"owner_type": 2, "owner_id": tag_id, "range": 1, "goal_type": 1, "subtype": 0, "value": 1, "days_of_week": "1000000"}))).await;

    // Records: today (Tuesday) 10:00-10:25 with tag; yesterday 10:00-11:00 (Monday) without tag.
    call(&app, Method::POST, "/api/records", Some(json!({"type_id": read, "time_started": utc(2026, 3, 10, 10, 0, 0), "time_ended": utc(2026, 3, 10, 10, 25, 0), "tags": [{"tag_id": tag_id}]}))).await;
    add_record(
        &app,
        read,
        utc(2026, 3, 9, 10, 0, 0),
        utc(2026, 3, 9, 11, 0, 0),
        "",
    )
    .await;
    // Running since 11:30 today (30m today by now).
    start(&app, read, utc(2026, 3, 10, 11, 30, 0), json!({})).await;

    let goals = get_json(&app, &format!("/api/goals?tz=UTC&now={NOW}")).await;
    let list = goals["goals"].as_array().unwrap();
    // The tag goal only applies on Mondays, so it is hidden on Tuesday.
    assert_eq!(list.len(), 3);
    let daily = list
        .iter()
        .find(|g| g["goal"]["id"] == g_daily["id"])
        .unwrap();
    // Today: 25m recorded + 30m running = 55m >= 30m.
    assert_eq!(daily["current"], 55 * 60);
    assert_eq!(daily["current_ms"], 55 * 60_000);
    assert_eq!(daily["target"], 1800);
    assert_eq!(daily["reached"], true);
    assert_eq!(daily["is_limit"], false);
    assert_eq!(daily["owner_name"], "Read");
    assert_eq!(daily["period_from"], utc(2026, 3, 10, 0, 0, 0));
    assert_eq!(daily["period_to"], utc(2026, 3, 11, 0, 0, 0));

    let limit = list
        .iter()
        .find(|g| g["goal"]["id"] == g_limit["id"])
        .unwrap();
    assert_eq!(limit["current"], 55 * 60);
    assert_eq!(limit["reached"], true);
    assert_eq!(limit["is_limit"], true);
    assert_eq!(limit["owner_name"], "Learning");

    // Weekly count: 2 complete records since Monday (running isn't counted yet? it is a record in progress).
    let weekly = list
        .iter()
        .find(|g| g["goal"]["id"] == g_weekly["id"])
        .unwrap();
    assert_eq!(weekly["current"], 3);
    assert_eq!(weekly["owner_name"], "Read");

    // On Monday the tag goal is active and sees Monday's record.
    let monday_now = utc(2026, 3, 9, 12, 0, 0);
    let goals = get_json(&app, &format!("/api/goals?tz=UTC&now={monday_now}")).await;
    let tag_goal = goals["goals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["goal"]["id"] == g_tag["id"])
        .unwrap();
    assert_eq!(tag_goal["reached"], false); // Monday's record has no tag
    assert_eq!(tag_goal["current"], 0);

    // State exposes today's progress for main screen checkmarks.
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={NOW}")).await;
    let progress = &state["today_progress"][read.to_string()];
    assert_eq!(progress["duration_secs"], 55 * 60);
    assert_eq!(progress["count"], 2);

    // Update and delete.
    let (status, updated) = call(&app, Method::PUT, &format!("/api/goals/{}", g_daily["id"]), Some(json!({"owner_type": 0, "owner_id": read, "range": 1, "goal_type": 0, "subtype": 0, "value": 3600}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["value"], 3600);
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/goals/{}", g_daily["id"]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

// ---------------------------------------------------------------------------
// Pomodoro
// ---------------------------------------------------------------------------

#[tokio::test]
async fn pomodoro_lifecycle_and_cycle_actions() {
    let app = new_app();
    call(&app, Method::PUT, "/api/settings", Some(json!({
        "pomodoro": {"focus_secs": 1500, "break_secs": 300, "long_break_secs": 900, "periods_until_long_break": 2}
    }))).await;

    // Start at NOW.
    let (status, state) = call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/start?now={NOW}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["running"], true);
    assert_eq!(state["cycle_type"], "focus");
    assert_eq!(state["remaining_ms"], 1500 * 1000);

    // After 10 minutes.
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 600_000)).await;
    assert_eq!(state["cycle_type"], "focus");
    assert_eq!(state["elapsed_ms"], 600_000);
    assert_eq!(state["remaining_ms"], 900_000);
    assert_eq!(state["next_cycle_type"], "break");

    // Pause freezes the remaining time.
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/pause?now={}", NOW + 600_000),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 5_000_000)).await;
    assert_eq!(state["paused"], true);
    assert_eq!(state["remaining_ms"], 900_000);
    // Resume shifts the start forward by the paused duration.
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/resume?now={}", NOW + 5_000_000),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 5_000_000)).await;
    assert_eq!(state["paused"], false);
    assert_eq!(state["remaining_ms"], 900_000);

    // Next jumps to the end of the current cycle: 1ms later we are on break.
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/next?now={}", NOW + 5_000_000),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 5_000_002)).await;
    assert_eq!(state["cycle_type"], "break");
    assert!(state["elapsed_ms"].as_i64().unwrap() <= 2);

    // Prev returns to the focus cycle (landing 1 ms before its start, so a moment
    // later the focus cycle is running from its beginning).
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/prev?now={}", NOW + 5_000_002),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 5_000_100)).await;
    assert_eq!(state["cycle_type"], "focus");
    assert!(state["elapsed_ms"].as_i64().unwrap() < 1000);

    // Restart restarts the current cycle from the beginning.
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/restart?now={}", NOW + 5_000_100),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={}", NOW + 5_000_100)).await;
    assert_eq!(state["elapsed_ms"], 0);
    assert_eq!(state["remaining_ms"], 1500 * 1000);

    // After the full focus: break, after break: second focus, then long break.
    let base = state["started_at_ms"].as_i64().unwrap();
    let state = get_json(
        &app,
        &format!("/api/pomodoro?now={}", base + 1500 * 1000 + 60_000),
    )
    .await;
    assert_eq!(state["cycle_type"], "break");
    assert_eq!(state["period_index"], 1);
    let state = get_json(
        &app,
        &format!("/api/pomodoro?now={}", base + (1500 + 300 + 100) * 1000),
    )
    .await;
    assert_eq!(state["cycle_type"], "focus");
    assert_eq!(state["period_index"], 2);
    assert_eq!(state["next_cycle_type"], "long_break");
    let state = get_json(
        &app,
        &format!(
            "/api/pomodoro?now={}",
            base + (1500 + 300 + 1500 + 10) * 1000
        ),
    )
    .await;
    assert_eq!(state["cycle_type"], "long_break");
    assert_eq!(state["remaining_ms"], 890 * 1000);

    // Stop resets.
    call(
        &app,
        Method::POST,
        &format!("/api/pomodoro/stop?now={}", NOW),
        None,
    )
    .await;
    let state = get_json(&app, &format!("/api/pomodoro?now={NOW}")).await;
    assert_eq!(state["running"], false);
    assert_eq!(state["cycle_type"], "focus");
    assert_eq!(state["remaining_ms"], 1500 * 1000);
}

#[tokio::test]
async fn pomodoro_autostart_and_autostop_with_activity() {
    let app = new_app();
    let work = create_type(&app, json!({"name": "Work", "color": "#4CAF50"})).await["id"]
        .as_i64()
        .unwrap();
    let other = create_type(&app, json!({"name": "Other", "color": "#111111"})).await["id"]
        .as_i64()
        .unwrap();
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"pomodoro": {"auto_start_type_ids": [work]}})),
    )
    .await;

    // Starting an unrelated activity does not start pomodoro.
    start(&app, other, NOW, json!({})).await;
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["pomodoro"]["running"], false);

    // Starting the configured activity starts pomodoro at that time.
    start(&app, work, NOW + 10_000, json!({})).await;
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={}", NOW + 70_000)).await;
    assert_eq!(state["pomodoro"]["running"], true);
    assert_eq!(state["pomodoro"]["started_at_ms"], NOW + 10_000);
    assert_eq!(state["pomodoro"]["elapsed_ms"], 60_000);

    // Stopping the activity stops pomodoro.
    stop(&app, work, NOW + 120_000).await;
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={}", NOW + 120_000)).await;
    assert_eq!(state["pomodoro"]["running"], false);
}

// ---------------------------------------------------------------------------
// Archive
// ---------------------------------------------------------------------------

#[tokio::test]
async fn archive_restore_and_delete_flows() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    let (_, tag) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Book", "color": "#673AB7"})),
    )
    .await;
    let tag_id = tag["id"].as_i64().unwrap();
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "",
    )
    .await;
    start(&app, read, utc(2026, 3, 10, 11, 0, 0), json!({})).await;

    // Archiving a running activity stops its timer and saves the record.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/api/record-types/{read}/archive?now={NOW}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 0);
    let archived_type = state["record_types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == read)
        .unwrap();
    assert_eq!(archived_type["archived"], true);

    // Archived activity cannot be started.
    let (status, _) = call(
        &app,
        Method::POST,
        &format!("/api/record-types/{read}/start?now={NOW}"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    call(
        &app,
        Method::POST,
        &format!("/api/tags/{tag_id}/archive"),
        None,
    )
    .await;
    let archive = get_json(&app, "/api/archive").await;
    assert_eq!(archive["record_types"].as_array().unwrap().len(), 1);
    assert_eq!(archive["record_counts"][read.to_string()], 2);
    assert_eq!(archive["tags"].as_array().unwrap().len(), 1);
    assert_eq!(archive["tagged_counts"][tag_id.to_string()], 0);

    // Restore.
    call(
        &app,
        Method::POST,
        &format!("/api/record-types/{read}/restore"),
        None,
    )
    .await;
    call(
        &app,
        Method::POST,
        &format!("/api/tags/{tag_id}/restore"),
        None,
    )
    .await;
    let archive = get_json(&app, "/api/archive").await;
    assert_eq!(archive["record_types"].as_array().unwrap().len(), 0);
    assert_eq!(archive["tags"].as_array().unwrap().len(), 0);

    // Archive again and delete permanently: records go away too.
    call(
        &app,
        Method::POST,
        &format!("/api/tags/{tag_id}/archive"),
        None,
    )
    .await;
    let (status, _) = call(&app, Method::DELETE, &format!("/api/tags/{tag_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    call(
        &app,
        Method::POST,
        &format!("/api/record-types/{read}/archive?now={NOW}"),
        None,
    )
    .await;
    let (status, _) = call(
        &app,
        Method::DELETE,
        &format!("/api/record-types/{read}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"].as_array().unwrap().len(), 0);
    assert_eq!(day["untracked"], json!([]));
}

// ---------------------------------------------------------------------------
// CSV, backup, ICS, data edit
// ---------------------------------------------------------------------------

#[tokio::test]
async fn csv_export_and_import_round_trip() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    let (_, cat) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Learning", "color": "#673AB7"})),
    )
    .await;
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read}"),
        Some(json!({"name": "Read", "color": "#673AB7", "category_ids": [cat["id"]]})),
    )
    .await;
    let (_, tag) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Mood", "color": "#9C27B0", "value_type": 1, "value_suffix": "/10"})),
    )
    .await;
    call(
        &app,
        Method::POST,
        "/api/records",
        Some(json!({
            "type_id": read,
            "time_started": utc(2026, 3, 10, 9, 0, 0),
            "time_ended": utc(2026, 3, 10, 10, 30, 5),
            "comment": "Moby, Dick \"quoted\"",
            "tags": [{"tag_id": tag["id"], "value": 8.0}]
        })),
    )
    .await;

    let (status, csv) = raw(
        &app,
        Method::GET,
        &format!("/api/export/csv?range=all&tz=UTC&now={NOW}&format=utc"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(csv.starts_with('\u{feff}'));
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0].trim_start_matches('\u{feff}'), "activity name,time started,time ended,comment,categories,record tags,duration,duration minutes");
    assert_eq!(
        lines[1],
        "Read,2026-03-10T09:00:00Z,2026-03-10T10:30:05Z,\"Moby, Dick \"\"quoted\"\"\",Learning,Mood (8/10),1:30:5,90"
    );

    // Import into a fresh app: creates the activity and adds the record.
    let fresh = new_app();
    let (status, result) = raw(
        &fresh,
        Method::POST,
        "/api/import/csv?tz=UTC",
        Some(&csv),
        Some("text/csv"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let result: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["added"], 1);
    assert_eq!(result["created_types"], 1);
    let state = get_json(&fresh, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["record_types"][0]["name"], "Read");
    let day = get_json(
        &fresh,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"][0]["time_started"], utc(2026, 3, 10, 9, 0, 0));
    assert_eq!(day["records"][0]["time_ended"], utc(2026, 3, 10, 10, 30, 5));
    assert_eq!(day["records"][0]["comment"], "Moby, Dick \"quoted\"");
    // Header row and bad rows are skipped, not fatal.
    let (status, result) = raw(&fresh, Method::POST, "/api/import/csv?tz=UTC", Some("activity name,time started,time ended,comment\nRead,garbage,2026-03-10 10:00:00,\nRead,2026-03-10 09:00:00,2026-03-10 09:30:00,ok\n"), Some("text/csv")).await;
    assert_eq!(status, StatusCode::OK);
    let result: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(result["added"], 1);
    assert_eq!(result["skipped"], 2);
    assert_eq!(result["created_types"], 0);
}

#[tokio::test]
async fn csv_export_local_format_and_range_filter() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    add_record(
        &app,
        read,
        utc(2026, 3, 9, 9, 0, 0),
        utc(2026, 3, 9, 10, 0, 0),
        "yesterday",
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "today",
    )
    .await;
    // Local format in America/Toronto (UTC-4 on Mar 10): 09:00 UTC = 05:00 local.
    let (status, csv) = raw(
        &app,
        Method::GET,
        &format!("/api/export/csv?range=day&tz=America/Toronto&now={NOW}&format=local"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[1].starts_with("Read,2026-03-10 05:00:00,2026-03-10 06:00:00,today"));
}

#[tokio::test]
async fn backup_export_restore_and_settings_flag() {
    let app = new_app();
    let read = create_type(
        &app,
        json!({"name": "Read", "color": "#673AB7", "note": "books"}),
    )
    .await["id"]
        .as_i64()
        .unwrap();
    let (_, cat) = call(
        &app,
        Method::POST,
        "/api/categories",
        Some(json!({"name": "Learning", "color": "#673AB7"})),
    )
    .await;
    call(
        &app,
        Method::PUT,
        &format!("/api/record-types/{read}"),
        Some(json!({"name": "Read", "color": "#673AB7", "category_ids": [cat["id"]]})),
    )
    .await;
    let (_, tag) = call(
        &app,
        Method::POST,
        "/api/tags",
        Some(json!({"name": "Book", "color": "#673AB7", "record_type_ids": [read]})),
    )
    .await;
    let (_, goal) = call(
        &app,
        Method::POST,
        "/api/goals",
        Some(json!({"owner_type": 0, "owner_id": read, "range": 1, "goal_type": 0, "value": 1800})),
    )
    .await;
    call(&app, Method::POST, "/api/records", Some(json!({
        "type_id": read, "time_started": utc(2026, 3, 10, 9, 0, 0), "time_ended": utc(2026, 3, 10, 10, 0, 0),
        "comment": "hello", "tags": [{"tag_id": tag["id"]}]
    }))).await;
    call(
        &app,
        Method::PUT,
        "/api/settings",
        Some(json!({"use_24h": false, "cards_per_row": 4})),
    )
    .await;

    let backup = get_json(&app, "/api/backup?records=true").await;
    assert_eq!(backup["format"], "simple-time-tracker-rs");
    assert_eq!(backup["version"], 1);
    assert_eq!(backup["record_types"].as_array().unwrap().len(), 1);
    assert_eq!(backup["records"].as_array().unwrap().len(), 1);
    assert_eq!(backup["settings"]["use_24h"], false);
    // Without records.
    let light = get_json(&app, "/api/backup?records=false").await;
    assert_eq!(light["records"].as_array().unwrap().len(), 0);

    // Restore on a fresh app without settings: data comes back, settings stay default.
    let fresh = new_app();
    let (status, report) = call(
        &fresh,
        Method::POST,
        "/api/backup/restore?settings=false",
        Some(backup.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["record_types"], 1);
    assert_eq!(report["records"], 1);
    assert_eq!(report["categories"], 1);
    assert_eq!(report["tags"], 1);
    assert_eq!(report["goals"], 1);
    let state = get_json(&fresh, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["settings"]["use_24h"], true);
    assert_eq!(state["record_types"][0]["category_ids"], json!([cat["id"]]));
    assert_eq!(state["tags"][0]["record_type_ids"], json!([read]));
    assert_eq!(state["goals"][0]["id"], goal["id"]);
    let day = get_json(
        &fresh,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"][0]["comment"], "hello");
    assert_eq!(
        day["records"][0]["tags"],
        json!([{"tag_id": tag["id"], "value": null}])
    );
    // New records get fresh ids after restore.
    let created = add_record(
        &fresh,
        read,
        utc(2026, 3, 10, 11, 0, 0),
        utc(2026, 3, 10, 12, 0, 0),
        "new",
    )
    .await;
    assert!(created["id"].as_i64().unwrap() > 1);

    // Restoring with settings=true replaces settings too.
    let (status, _) = call(
        &fresh,
        Method::POST,
        "/api/backup/restore?settings=true",
        Some(backup.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&fresh, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["settings"]["use_24h"], false);
    assert_eq!(state["settings"]["cards_per_row"], 4);
    // Records from before restore were replaced, not merged.
    let day = get_json(
        &fresh,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["records"].as_array().unwrap().len(), 1);

    // Invalid files are rejected without wiping data.
    let (status, _) = call(
        &fresh,
        Method::POST,
        "/api/backup/restore",
        Some(json!({"format": "other", "version": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &fresh,
        Method::POST,
        "/api/backup/restore",
        Some(json!({"format": "simple-time-tracker-rs", "version": 99})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Records that reference unknown activities are skipped.
    let mut partial = backup.clone();
    partial["records"] =
        json!([{"id": 50, "type_id": 999, "time_started": 1, "time_ended": 2, "comment": ""}]);
    let (status, report) = call(&fresh, Method::POST, "/api/backup/restore", Some(partial)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["skipped_records"], 1);
    assert_eq!(report["records"], 0);
}

#[tokio::test]
async fn ics_export_contains_events() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read, a book", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    call(&app, Method::POST, "/api/records", Some(json!({
        "type_id": read, "time_started": utc(2026, 3, 10, 9, 0, 0), "time_ended": utc(2026, 3, 10, 10, 0, 0), "comment": "line1\nline2"
    }))).await;
    let (status, ics) = raw(
        &app,
        Method::GET,
        &format!("/api/export/ics?range=all&tz=UTC&now={NOW}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(ics.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
    assert!(ics.contains("UID:stt-1@simple-time-tracker-rs\r\n"));
    assert!(ics.contains("DTSTART:20260310T090000Z\r\n"));
    assert!(ics.contains("DTEND:20260310T100000Z\r\n"));
    assert!(ics.contains("SUMMARY:Read\\, a book\r\n"));
    assert!(ics.contains("DESCRIPTION:line1\\nline2\r\n"));
    assert!(ics.trim_end().ends_with("END:VCALENDAR"));
}

#[tokio::test]
async fn delete_records_and_clear_data() {
    let app = new_app();
    let read = create_type(&app, json!({"name": "Read", "color": "#673AB7"})).await["id"]
        .as_i64()
        .unwrap();
    call(
        &app,
        Method::POST,
        "/api/goals",
        Some(json!({"owner_type": 0, "owner_id": read, "range": 1, "goal_type": 0, "value": 60})),
    )
    .await;
    add_record(
        &app,
        read,
        utc(2026, 3, 10, 9, 0, 0),
        utc(2026, 3, 10, 10, 0, 0),
        "",
    )
    .await;
    start(&app, read, utc(2026, 3, 10, 11, 0, 0), json!({})).await;

    let (status, result) = call(&app, Method::POST, "/api/data/delete-records", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["deleted"], 1);
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["running"].as_array().unwrap().len(), 0);
    assert_eq!(state["record_types"].as_array().unwrap().len(), 1);
    let day = get_json(
        &app,
        &format!("/api/records?date=2026-03-10&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(day["untracked"], json!([]));

    let (status, _) = call(&app, Method::POST, "/api/data/clear", None).await;
    assert_eq!(status, StatusCode::OK);
    let state = get_json(&app, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["record_types"].as_array().unwrap().len(), 0);
    assert_eq!(state["goals"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn default_presets_and_demo_data() {
    let app = new_app();
    let (status, result) = call(&app, Method::POST, "/api/presets/default", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["created"].as_array().unwrap().len(), 20);
    // Calling again creates nothing.
    let (_, result) = call(&app, Method::POST, "/api/presets/default", None).await;
    assert_eq!(result["created"].as_array().unwrap().len(), 0);

    let fresh = new_app();
    let (status, demo) = call(
        &fresh,
        Method::POST,
        &format!("/api/demo?tz=UTC&now={NOW}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(demo["activities_created"], 20);
    assert_eq!(demo["categories_created"], 6);
    assert!(demo["records_created"].as_i64().unwrap() > 100);
    let state = get_json(&fresh, &format!("/api/state?tz=UTC&now={NOW}")).await;
    assert_eq!(state["record_types"].as_array().unwrap().len(), 20);
    assert_eq!(state["goals"].as_array().unwrap().len(), 5);
    let stats = get_json(
        &fresh,
        &format!("/api/statistics?range=all&tz=UTC&now={NOW}"),
    )
    .await;
    assert!(stats["total_duration_ms"].as_i64().unwrap() > 0);
    // Demo data is deterministic.
    let other = new_app();
    call(
        &other,
        Method::POST,
        &format!("/api/demo?tz=UTC&now={NOW}"),
        None,
    )
    .await;
    let stats2 = get_json(
        &other,
        &format!("/api/statistics?range=all&tz=UTC&now={NOW}"),
    )
    .await;
    assert_eq!(stats["total_duration_ms"], stats2["total_duration_ms"]);
}

#[tokio::test]
async fn static_shell_is_served() {
    let app = new_app();
    let (status, body) = raw(&app, Method::GET, "/", None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.to_lowercase().contains("<html"));
    let (status, _) = raw(&app, Method::GET, "/../Cargo.toml", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
