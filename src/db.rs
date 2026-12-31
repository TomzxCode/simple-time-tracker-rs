use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, AppResult};
use crate::models::*;

pub struct Db {
    pub conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Arc<Self>> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    AppError::internal(format!("cannot create data directory: {e}"))
                })?;
            }
        }
        let conn = Connection::open(path)?;
        Ok(Self::init(conn))
    }

    pub fn open_in_memory() -> AppResult<Arc<Self>> {
        let conn = Connection::open_in_memory()?;
        Ok(Self::init(conn))
    }

    fn init(conn: Connection) -> Arc<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")
            .ok();
        let db = Arc::new(Db {
            conn: Mutex::new(conn),
        });
        {
            let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
            migrate(&conn).expect("database migration must succeed");
        }
        db
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS record_types (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '#607D8B',
    end_color TEXT,
    gradient_angle INTEGER,
    hidden INTEGER NOT NULL DEFAULT 0,
    default_duration_secs INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '',
    archived INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS categories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT '#607D8B',
    note TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS record_type_categories (
    record_type_id INTEGER NOT NULL REFERENCES record_types(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    PRIMARY KEY (record_type_id, category_id)
);

CREATE TABLE IF NOT EXISTS record_tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '#607D8B',
    icon_color_source INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '',
    value_type INTEGER NOT NULL DEFAULT 0,
    value_suffix TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS record_type_tags (
    record_type_id INTEGER NOT NULL REFERENCES record_types(id) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES record_tags(id) ON DELETE CASCADE,
    PRIMARY KEY (record_type_id, tag_id)
);

CREATE TABLE IF NOT EXISTS record_type_default_tags (
    record_type_id INTEGER NOT NULL REFERENCES record_types(id) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES record_tags(id) ON DELETE CASCADE,
    PRIMARY KEY (record_type_id, tag_id)
);

CREATE TABLE IF NOT EXISTS records (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    type_id INTEGER NOT NULL REFERENCES record_types(id) ON DELETE CASCADE,
    time_started INTEGER NOT NULL,
    time_ended INTEGER NOT NULL,
    comment TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_records_time ON records(time_started, time_ended);
CREATE INDEX IF NOT EXISTS idx_records_type ON records(type_id);

CREATE TABLE IF NOT EXISTS record_to_record_tags (
    record_id INTEGER NOT NULL REFERENCES records(id) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES record_tags(id) ON DELETE CASCADE,
    numeric_value REAL,
    PRIMARY KEY (record_id, tag_id)
);

CREATE TABLE IF NOT EXISTS running_records (
    type_id INTEGER PRIMARY KEY REFERENCES record_types(id) ON DELETE CASCADE,
    time_started INTEGER NOT NULL,
    comment TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS running_record_to_record_tags (
    running_record_id INTEGER NOT NULL REFERENCES running_records(type_id) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES record_tags(id) ON DELETE CASCADE,
    numeric_value REAL,
    PRIMARY KEY (running_record_id, tag_id)
);

CREATE TABLE IF NOT EXISTS record_type_goals (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_id INTEGER NOT NULL,
    owner_type INTEGER NOT NULL DEFAULT 0,
    range INTEGER NOT NULL,
    type INTEGER NOT NULL DEFAULT 0,
    subtype INTEGER NOT NULL DEFAULT 0,
    value INTEGER NOT NULL,
    days_of_week TEXT NOT NULL DEFAULT '1111111'
);
"#;

pub const META_POMODORO_STARTED: &str = "pomodoro_started_at_ms";
pub const META_POMODORO_PAUSED: &str = "pomodoro_paused_at_ms";
pub const SETTINGS_KEY: &str = "settings";

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    conn.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES ('schema_version', '1')",
        [],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Meta and settings
// ---------------------------------------------------------------------------

pub fn get_meta_i64(conn: &Connection, key: &str) -> AppResult<i64> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.and_then(|v| v.parse().ok()).unwrap_or(0))
}

pub fn set_meta_i64(conn: &Connection, key: &str, value: i64) -> AppResult<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value.to_string()],
    )?;
    Ok(())
}

pub fn get_settings(conn: &Connection) -> Settings {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![SETTINGS_KEY],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    raw.and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default()
        .sanitize()
}

pub fn save_settings(conn: &Connection, settings: &Settings) -> AppResult<()> {
    let text = serde_json::to_string(settings)?;
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SETTINGS_KEY, text],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

pub fn validate_color(value: &str) -> AppResult<String> {
    let trimmed = value.trim();
    let ok = trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !ok {
        return Err(AppError::bad(format!(
            "invalid color, expected #RRGGBB: {value}"
        )));
    }
    Ok(trimmed.to_uppercase())
}

fn validate_optional_color(value: Option<&str>) -> AppResult<Option<String>> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(v) => Ok(Some(validate_color(v)?)),
    }
}

fn normalize_name(value: &str, kind: &str) -> AppResult<String> {
    let name = value.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad(format!("{kind} name must not be empty")));
    }
    if name.chars().count() > 100 {
        return Err(AppError::bad(format!("{kind} name is too long")));
    }
    Ok(name)
}

fn ensure_unique_name(
    conn: &Connection,
    table: &str,
    name: &str,
    exclude_id: Option<i64>,
) -> AppResult<()> {
    let query = format!("SELECT id FROM {table} WHERE lower(name) = lower(?1)");
    let existing: Option<i64> = conn
        .query_row(&query, params![name], |row| row.get(0))
        .optional()?;
    if let Some(id) = existing {
        if Some(id) != exclude_id {
            return Err(AppError::bad("Name already used"));
        }
    }
    Ok(())
}

fn bool_to_int(value: bool) -> i64 {
    if value {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Record types
// ---------------------------------------------------------------------------

pub fn list_record_types(conn: &Connection, include_archived: bool) -> AppResult<Vec<RecordType>> {
    let filter = if include_archived {
        ""
    } else {
        "WHERE archived = 0"
    };
    let query = format!(
        "SELECT id, name, icon, color, end_color, gradient_angle, hidden,
                default_duration_secs, note, archived, sort_order
         FROM record_types {filter} ORDER BY sort_order, id"
    );
    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map([], |row| {
        Ok(RecordType {
            id: row.get(0)?,
            name: row.get(1)?,
            icon: row.get(2)?,
            color: row.get(3)?,
            end_color: row.get(4)?,
            gradient_angle: row.get(5)?,
            hidden: row.get::<_, i64>(6)? != 0,
            default_duration_secs: row.get(7)?,
            note: row.get(8)?,
            archived: row.get::<_, i64>(9)? != 0,
            sort_order: row.get(10)?,
            category_ids: Vec::new(),
            tag_ids: Vec::new(),
            default_tag_ids: Vec::new(),
        })
    })?;
    let mut types: Vec<RecordType> = rows.collect::<rusqlite::Result<_>>()?;
    let type_categories = relation_map(
        conn,
        "record_type_categories",
        "record_type_id",
        "category_id",
    )?;
    let type_tags = relation_map(conn, "record_type_tags", "record_type_id", "tag_id")?;
    let default_tags = relation_map(conn, "record_type_default_tags", "record_type_id", "tag_id")?;
    for record_type in &mut types {
        record_type.category_ids = type_categories
            .get(&record_type.id)
            .cloned()
            .unwrap_or_default();
        record_type.tag_ids = type_tags.get(&record_type.id).cloned().unwrap_or_default();
        record_type.default_tag_ids = default_tags
            .get(&record_type.id)
            .cloned()
            .unwrap_or_default();
    }
    Ok(types)
}

fn relation_map(
    conn: &Connection,
    table: &str,
    key_col: &str,
    value_col: &str,
) -> AppResult<HashMap<i64, Vec<i64>>> {
    let query = format!("SELECT {key_col}, {value_col} FROM {table} ORDER BY {value_col}");
    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        let (key, value) = row?;
        map.entry(key).or_default().push(value);
    }
    Ok(map)
}

pub fn get_record_type(conn: &Connection, id: i64) -> AppResult<RecordType> {
    list_record_types(conn, true)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| AppError::not_found("activity not found"))
}

struct NormalizedRecordType {
    name: String,
    icon: String,
    color: String,
    end_color: Option<String>,
    gradient_angle: Option<i64>,
    hidden: bool,
    default_duration_secs: i64,
    note: String,
    category_ids: Vec<i64>,
    tag_ids: Vec<i64>,
    default_tag_ids: Vec<i64>,
}

fn normalize_record_type_input(
    conn: &Connection,
    input: &RecordTypeInput,
    exclude_id: Option<i64>,
) -> AppResult<NormalizedRecordType> {
    let name = normalize_name(&input.name, "activity")?;
    ensure_unique_name(conn, "record_types", &name, exclude_id)?;
    let color = validate_color(&input.color)?;
    let end_color = validate_optional_color(input.end_color.as_deref())?;
    let gradient_angle = if end_color.is_some() {
        input.gradient_angle.map(|a| a.rem_euclid(360))
    } else {
        None
    };
    if input.default_duration_secs < 0 {
        return Err(AppError::bad("default duration must not be negative"));
    }
    if input.default_duration_secs > 86_400 {
        return Err(AppError::bad("default duration must not exceed 24 hours"));
    }
    let category_ids = existing_ids(conn, "categories", &input.category_ids)?;
    let tag_ids = existing_ids(conn, "record_tags", &input.tag_ids)?;
    let default_tag_ids = existing_ids(conn, "record_tags", &input.default_tag_ids)?;
    let mut icon = input.icon.trim().to_string();
    if icon.chars().count() > 32 {
        icon = icon.chars().take(32).collect();
    }
    Ok(NormalizedRecordType {
        name,
        icon,
        color,
        end_color,
        gradient_angle,
        hidden: input.hidden,
        default_duration_secs: input.default_duration_secs,
        note: input.note.trim().to_string(),
        category_ids,
        tag_ids,
        default_tag_ids,
    })
}

/// Keeps only ids that exist in `table`, removes duplicates, preserves order.
fn existing_ids(conn: &Connection, table: &str, ids: &[i64]) -> AppResult<Vec<i64>> {
    let mut result = Vec::new();
    for id in ids {
        if result.contains(id) {
            continue;
        }
        let exists: Option<i64> = conn
            .query_row(
                &format!("SELECT id FROM {table} WHERE id = ?1"),
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_some() {
            result.push(*id);
        }
    }
    Ok(result)
}

fn replace_relations(
    conn: &Connection,
    table: &str,
    key_col: &str,
    key: i64,
    value_col: &str,
    values: &[i64],
) -> AppResult<()> {
    conn.execute(
        &format!("DELETE FROM {table} WHERE {key_col} = ?1"),
        params![key],
    )?;
    for value in values {
        conn.execute(
            &format!("INSERT OR IGNORE INTO {table} ({key_col}, {value_col}) VALUES (?1, ?2)"),
            params![key, value],
        )?;
    }
    Ok(())
}

pub fn create_record_type(conn: &Connection, input: &RecordTypeInput) -> AppResult<RecordType> {
    let data = normalize_record_type_input(conn, input, None)?;
    let sort_order: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM record_types",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO record_types
            (name, icon, color, end_color, gradient_angle, hidden, default_duration_secs, note, archived, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9)",
        params![
            data.name,
            data.icon,
            data.color,
            data.end_color,
            data.gradient_angle,
            bool_to_int(data.hidden),
            data.default_duration_secs,
            data.note,
            sort_order
        ],
    )?;
    let id = conn.last_insert_rowid();
    replace_relations(
        conn,
        "record_type_categories",
        "record_type_id",
        id,
        "category_id",
        &data.category_ids,
    )?;
    replace_relations(
        conn,
        "record_type_tags",
        "record_type_id",
        id,
        "tag_id",
        &data.tag_ids,
    )?;
    replace_relations(
        conn,
        "record_type_default_tags",
        "record_type_id",
        id,
        "tag_id",
        &data.default_tag_ids,
    )?;
    get_record_type(conn, id)
}

pub fn update_record_type(
    conn: &Connection,
    id: i64,
    input: &RecordTypeInput,
) -> AppResult<RecordType> {
    get_record_type(conn, id)?;
    let data = normalize_record_type_input(conn, input, Some(id))?;
    conn.execute(
        "UPDATE record_types SET
            name = ?1, icon = ?2, color = ?3, end_color = ?4, gradient_angle = ?5,
            hidden = ?6, default_duration_secs = ?7, note = ?8
         WHERE id = ?9",
        params![
            data.name,
            data.icon,
            data.color,
            data.end_color,
            data.gradient_angle,
            bool_to_int(data.hidden),
            data.default_duration_secs,
            data.note,
            id
        ],
    )?;
    replace_relations(
        conn,
        "record_type_categories",
        "record_type_id",
        id,
        "category_id",
        &data.category_ids,
    )?;
    replace_relations(
        conn,
        "record_type_tags",
        "record_type_id",
        id,
        "tag_id",
        &data.tag_ids,
    )?;
    replace_relations(
        conn,
        "record_type_default_tags",
        "record_type_id",
        id,
        "tag_id",
        &data.default_tag_ids,
    )?;
    get_record_type(conn, id)
}

pub fn delete_record_type(conn: &Connection, id: i64) -> AppResult<()> {
    get_record_type(conn, id)?;
    conn.execute(
        "DELETE FROM record_type_goals WHERE owner_type = ?1 AND owner_id = ?2",
        params![GOAL_OWNER_ACTIVITY, id],
    )?;
    conn.execute(
        "UPDATE record_tags SET icon_color_source = 0 WHERE icon_color_source = ?1",
        params![id],
    )?;
    conn.execute("DELETE FROM record_types WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn reorder_record_types(conn: &Connection, ids: &[i64]) -> AppResult<()> {
    // Verify that the request covers known ids; ignore unknown ones.
    let existing: Vec<i64> = list_record_types_including_archived_ids(conn)?;
    let mut order: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| existing.contains(id))
        .collect();
    for id in &existing {
        if !order.contains(id) {
            order.push(*id);
        }
    }
    for (index, id) in order.iter().enumerate() {
        conn.execute(
            "UPDATE record_types SET sort_order = ?1 WHERE id = ?2",
            params![index as i64, id],
        )?;
    }
    Ok(())
}

fn list_record_types_including_archived_ids(conn: &Connection) -> AppResult<Vec<i64>> {
    let mut stmt =
        conn.prepare("SELECT id FROM record_types WHERE archived = 0 ORDER BY sort_order, id")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ---------------------------------------------------------------------------
// Categories
// ---------------------------------------------------------------------------

pub fn list_categories(conn: &Connection) -> AppResult<Vec<Category>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, color, note, sort_order FROM categories ORDER BY sort_order, id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Category {
            id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
            note: row.get(3)?,
            sort_order: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_category(conn: &Connection, id: i64) -> AppResult<Category> {
    list_categories(conn)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| AppError::not_found("category not found"))
}

pub fn create_category(conn: &Connection, input: &CategoryInput) -> AppResult<Category> {
    let name = normalize_name(&input.name, "category")?;
    ensure_unique_name(conn, "categories", &name, None)?;
    let color = validate_color(&input.color)?;
    let sort_order: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM categories",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO categories (name, color, note, sort_order) VALUES (?1, ?2, ?3, ?4)",
        params![name, color, input.note.trim(), sort_order],
    )?;
    get_category(conn, conn.last_insert_rowid())
}

pub fn update_category(conn: &Connection, id: i64, input: &CategoryInput) -> AppResult<Category> {
    get_category(conn, id)?;
    let name = normalize_name(&input.name, "category")?;
    ensure_unique_name(conn, "categories", &name, Some(id))?;
    let color = validate_color(&input.color)?;
    conn.execute(
        "UPDATE categories SET name = ?1, color = ?2, note = ?3 WHERE id = ?4",
        params![name, color, input.note.trim(), id],
    )?;
    get_category(conn, id)
}

pub fn delete_category(conn: &Connection, id: i64) -> AppResult<()> {
    get_category(conn, id)?;
    conn.execute(
        "DELETE FROM record_type_goals WHERE owner_type = ?1 AND owner_id = ?2",
        params![GOAL_OWNER_CATEGORY, id],
    )?;
    conn.execute("DELETE FROM categories WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Record tags
// ---------------------------------------------------------------------------

pub fn list_tags(conn: &Connection, include_archived: bool) -> AppResult<Vec<RecordTag>> {
    let filter = if include_archived {
        ""
    } else {
        "WHERE archived = 0"
    };
    let query = format!(
        "SELECT id, name, icon, color, icon_color_source, archived, note, value_type, value_suffix, sort_order
         FROM record_tags {filter} ORDER BY sort_order, id"
    );
    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map([], |row| {
        Ok(RecordTag {
            id: row.get(0)?,
            name: row.get(1)?,
            icon: row.get(2)?,
            color: row.get(3)?,
            icon_color_source: row.get(4)?,
            archived: row.get::<_, i64>(5)? != 0,
            note: row.get(6)?,
            value_type: row.get(7)?,
            value_suffix: row.get(8)?,
            sort_order: row.get(9)?,
            record_type_ids: Vec::new(),
        })
    })?;
    let mut tags: Vec<RecordTag> = rows.collect::<rusqlite::Result<_>>()?;
    let relations = relation_map(conn, "record_type_tags", "tag_id", "record_type_id")?;
    for tag in &mut tags {
        tag.record_type_ids = relations.get(&tag.id).cloned().unwrap_or_default();
    }
    Ok(tags)
}

pub fn get_tag(conn: &Connection, id: i64) -> AppResult<RecordTag> {
    list_tags(conn, true)?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| AppError::not_found("tag not found"))
}

pub fn create_tag(conn: &Connection, input: &RecordTagInput) -> AppResult<RecordTag> {
    let name = normalize_name(&input.name, "tag")?;
    ensure_unique_name(conn, "record_tags", &name, None)?;
    let color = validate_color(&input.color)?;
    let value_type = if input.value_type == 1 { 1 } else { 0 };
    let icon_color_source =
        if input.icon_color_source > 0 && get_record_type(conn, input.icon_color_source).is_ok() {
            input.icon_color_source
        } else {
            0
        };
    let sort_order: i64 = conn.query_row(
        "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM record_tags",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO record_tags
            (name, icon, color, icon_color_source, archived, note, value_type, value_suffix, sort_order)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8)",
        params![
            name,
            input.icon.trim(),
            color,
            icon_color_source,
            input.note.trim(),
            value_type,
            input.value_suffix.trim(),
            sort_order
        ],
    )?;
    let id = conn.last_insert_rowid();
    set_tag_record_types(conn, id, &input.record_type_ids)
}

pub fn update_tag(conn: &Connection, id: i64, input: &RecordTagInput) -> AppResult<RecordTag> {
    get_tag(conn, id)?;
    let name = normalize_name(&input.name, "tag")?;
    ensure_unique_name(conn, "record_tags", &name, Some(id))?;
    let color = validate_color(&input.color)?;
    let value_type = if input.value_type == 1 { 1 } else { 0 };
    let icon_color_source =
        if input.icon_color_source > 0 && get_record_type(conn, input.icon_color_source).is_ok() {
            input.icon_color_source
        } else {
            0
        };
    conn.execute(
        "UPDATE record_tags SET
            name = ?1, icon = ?2, color = ?3, icon_color_source = ?4, note = ?5,
            value_type = ?6, value_suffix = ?7
         WHERE id = ?8",
        params![
            name,
            input.icon.trim(),
            color,
            icon_color_source,
            input.note.trim(),
            value_type,
            input.value_suffix.trim(),
            id
        ],
    )?;
    set_tag_record_types(conn, id, &input.record_type_ids)
}

/// Replaces which activities a tag is restricted to.
/// `record_type_ids` empty means the tag is common (usable on every activity).
pub fn set_tag_record_types(conn: &Connection, id: i64, type_ids: &[i64]) -> AppResult<RecordTag> {
    let valid = existing_ids(conn, "record_types", type_ids)?;
    conn.execute(
        "DELETE FROM record_type_tags WHERE tag_id = ?1",
        params![id],
    )?;
    for type_id in &valid {
        conn.execute(
            "INSERT OR IGNORE INTO record_type_tags (record_type_id, tag_id) VALUES (?1, ?2)",
            params![type_id, id],
        )?;
    }
    get_tag(conn, id)
}

pub fn delete_tag(conn: &Connection, id: i64) -> AppResult<()> {
    get_tag(conn, id)?;
    conn.execute(
        "DELETE FROM record_type_goals WHERE owner_type = ?1 AND owner_id = ?2",
        params![GOAL_OWNER_TAG, id],
    )?;
    conn.execute("DELETE FROM record_tags WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Goals
// ---------------------------------------------------------------------------

pub fn list_goals(conn: &Connection) -> AppResult<Vec<Goal>> {
    let mut stmt = conn.prepare(
        "SELECT id, owner_type, owner_id, range, type, subtype, value, days_of_week
         FROM record_type_goals ORDER BY id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Goal {
            id: row.get(0)?,
            owner_type: row.get(1)?,
            owner_id: row.get(2)?,
            range: row.get(3)?,
            goal_type: row.get(4)?,
            subtype: row.get(5)?,
            value: row.get(6)?,
            days_of_week: row.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_goal(conn: &Connection, id: i64) -> AppResult<Goal> {
    list_goals(conn)?
        .into_iter()
        .find(|g| g.id == id)
        .ok_or_else(|| AppError::not_found("goal not found"))
}

fn normalize_goal_input(conn: &Connection, input: &GoalInput) -> AppResult<()> {
    if !(0..=2).contains(&input.owner_type) {
        return Err(AppError::bad("invalid goal owner type"));
    }
    let exists = match input.owner_type {
        GOAL_OWNER_ACTIVITY => get_record_type(conn, input.owner_id).is_ok(),
        GOAL_OWNER_CATEGORY => get_category(conn, input.owner_id).is_ok(),
        GOAL_OWNER_TAG => get_tag(conn, input.owner_id).is_ok(),
        _ => false,
    };
    if !exists {
        return Err(AppError::bad("goal owner does not exist"));
    }
    if !(0..=5).contains(&input.range) {
        return Err(AppError::bad("invalid goal range"));
    }
    if !(0..=1).contains(&input.goal_type) {
        return Err(AppError::bad("invalid goal type"));
    }
    if !(0..=1).contains(&input.subtype) {
        return Err(AppError::bad("invalid goal subtype"));
    }
    if input.value <= 0 {
        return Err(AppError::bad("goal target must be greater than zero"));
    }
    if input.goal_type == GOAL_TYPE_DURATION && input.value > 365 * 86_400 {
        return Err(AppError::bad("goal duration is too large"));
    }
    if input.days_of_week.len() != 7
        || !input.days_of_week.chars().all(|c| c == '0' || c == '1')
        || !input.days_of_week.contains('1')
    {
        return Err(AppError::bad(
            "days_of_week must be seven 0/1 characters with at least one active day",
        ));
    }
    Ok(())
}

pub fn create_goal(conn: &Connection, input: &GoalInput) -> AppResult<Goal> {
    normalize_goal_input(conn, input)?;
    conn.execute(
        "INSERT INTO record_type_goals (owner_type, owner_id, range, type, subtype, value, days_of_week)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            input.owner_type,
            input.owner_id,
            input.range,
            input.goal_type,
            input.subtype,
            input.value,
            input.days_of_week
        ],
    )?;
    get_goal(conn, conn.last_insert_rowid())
}

pub fn update_goal(conn: &Connection, id: i64, input: &GoalInput) -> AppResult<Goal> {
    get_goal(conn, id)?;
    normalize_goal_input(conn, input)?;
    conn.execute(
        "UPDATE record_type_goals SET
            owner_type = ?1, owner_id = ?2, range = ?3, type = ?4, subtype = ?5, value = ?6, days_of_week = ?7
         WHERE id = ?8",
        params![
            input.owner_type,
            input.owner_id,
            input.range,
            input.goal_type,
            input.subtype,
            input.value,
            input.days_of_week,
            id
        ],
    )?;
    get_goal(conn, id)
}

pub fn delete_goal(conn: &Connection, id: i64) -> AppResult<()> {
    get_goal(conn, id)?;
    conn.execute("DELETE FROM record_type_goals WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

fn record_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(Record, Option<i64>, Option<f64>)> {
    Ok((
        Record {
            id: row.get(0)?,
            type_id: row.get(1)?,
            time_started: row.get(2)?,
            time_ended: row.get(3)?,
            comment: row.get(4)?,
            tags: Vec::new(),
        },
        row.get(5).ok().flatten(),
        row.get(6).ok().flatten(),
    ))
}

fn group_record_rows(rows: Vec<(Record, Option<i64>, Option<f64>)>) -> Vec<Record> {
    let mut records: Vec<Record> = Vec::new();
    for (record, tag_id, value) in rows {
        let last_matches = records.last().map(|r| r.id == record.id).unwrap_or(false);
        if last_matches {
            if let (Some(tag_id), Some(last)) = (tag_id, records.last_mut()) {
                last.tags.push(TagValue { tag_id, value });
            }
        } else {
            let mut record = record;
            if let Some(tag_id) = tag_id {
                record.tags.push(TagValue { tag_id, value });
            }
            records.push(record);
        }
    }
    records
}

fn query_records(
    conn: &Connection,
    where_clause: &str,
    params: &[&dyn rusqlite::ToSql],
) -> AppResult<Vec<Record>> {
    let query = format!(
        "SELECT r.id, r.type_id, r.time_started, r.time_ended, r.comment, t.tag_id, t.numeric_value
         FROM records r
         LEFT JOIN record_to_record_tags t ON t.record_id = r.id
         {where_clause}
         ORDER BY r.time_started, r.id, t.tag_id"
    );
    let mut stmt = conn.prepare(&query)?;
    let rows = stmt.query_map(params, record_from_row)?;
    let collected: Vec<(Record, Option<i64>, Option<f64>)> =
        rows.collect::<rusqlite::Result<_>>()?;
    Ok(group_record_rows(collected))
}

pub fn list_all_records(conn: &Connection) -> AppResult<Vec<Record>> {
    query_records(conn, "", &[])
}

pub fn list_records_overlapping(conn: &Connection, from: i64, to: i64) -> AppResult<Vec<Record>> {
    query_records(
        conn,
        "WHERE r.time_ended > ?1 AND r.time_started < ?2",
        &[&from, &to],
    )
}

pub fn get_record(conn: &Connection, id: i64) -> AppResult<Record> {
    query_records(conn, "WHERE r.id = ?1", &[&id])?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::not_found("record not found"))
}

pub fn first_record_start(conn: &Connection) -> AppResult<Option<i64>> {
    let value: Option<i64> =
        conn.query_row("SELECT MIN(time_started) FROM records", [], |row| {
            row.get(0)
        })?;
    Ok(value)
}

fn normalize_record_input(
    conn: &Connection,
    input: &RecordInput,
) -> AppResult<(i64, i64, i64, String, Vec<TagValue>)> {
    get_record_type(conn, input.type_id)?;
    if input.time_ended <= input.time_started {
        return Err(AppError::bad("record end time must be after start time"));
    }
    if input.time_started < 0 {
        return Err(AppError::bad("record start time must not be negative"));
    }
    let tags = normalize_tags(conn, &input.tags)?;
    Ok((
        input.type_id,
        input.time_started,
        input.time_ended,
        input.comment.trim().to_string(),
        tags,
    ))
}

/// Validates tag ids and trims the list to known tags with a single entry per tag.
pub fn normalize_tags(conn: &Connection, tags: &[TagValue]) -> AppResult<Vec<TagValue>> {
    let mut result: Vec<TagValue> = Vec::new();
    for tag in tags {
        if result.iter().any(|t| t.tag_id == tag.tag_id) {
            continue;
        }
        let known = get_tag(conn, tag.tag_id).is_ok();
        if !known {
            return Err(AppError::bad(format!("tag {} does not exist", tag.tag_id)));
        }
        let tag_def = get_tag(conn, tag.tag_id)?;
        let value = if tag_def.value_type == 1 {
            match tag.value {
                Some(v) if v.is_finite() => Some(v),
                _ => None,
            }
        } else {
            None
        };
        result.push(TagValue {
            tag_id: tag.tag_id,
            value,
        });
    }
    Ok(result)
}

fn replace_record_tags(conn: &Connection, record_id: i64, tags: &[TagValue]) -> AppResult<()> {
    conn.execute(
        "DELETE FROM record_to_record_tags WHERE record_id = ?1",
        params![record_id],
    )?;
    for tag in tags {
        conn.execute(
            "INSERT OR REPLACE INTO record_to_record_tags (record_id, tag_id, numeric_value) VALUES (?1, ?2, ?3)",
            params![record_id, tag.tag_id, tag.value],
        )?;
    }
    Ok(())
}

pub fn create_record(conn: &Connection, input: &RecordInput) -> AppResult<Record> {
    let (type_id, started, ended, comment, tags) = normalize_record_input(conn, input)?;
    conn.execute(
        "INSERT INTO records (type_id, time_started, time_ended, comment) VALUES (?1, ?2, ?3, ?4)",
        params![type_id, started, ended, comment],
    )?;
    let id = conn.last_insert_rowid();
    replace_record_tags(conn, id, &tags)?;
    get_record(conn, id)
}

/// Inserts a record keeping its original id. Used by backup restore and duplicate.
pub fn insert_record_with_id(conn: &Connection, record: &Record) -> AppResult<()> {
    conn.execute(
        "INSERT INTO records (id, type_id, time_started, time_ended, comment) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            record.id,
            record.type_id,
            record.time_started,
            record.time_ended,
            record.comment
        ],
    )?;
    replace_record_tags(conn, record.id, &record.tags)?;
    Ok(())
}

pub fn update_record(conn: &Connection, id: i64, input: &RecordInput) -> AppResult<Record> {
    get_record(conn, id)?;
    let (type_id, started, ended, comment, tags) = normalize_record_input(conn, input)?;
    conn.execute(
        "UPDATE records SET type_id = ?1, time_started = ?2, time_ended = ?3, comment = ?4 WHERE id = ?5",
        params![type_id, started, ended, comment, id],
    )?;
    replace_record_tags(conn, id, &tags)?;
    get_record(conn, id)
}

pub fn delete_record(conn: &Connection, id: i64) -> AppResult<()> {
    get_record(conn, id)?;
    conn.execute("DELETE FROM records WHERE id = ?1", params![id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Running records
// ---------------------------------------------------------------------------

pub fn list_running(conn: &Connection) -> AppResult<Vec<RunningRecord>> {
    let mut stmt = conn.prepare(
        "SELECT rr.type_id, rr.time_started, rr.comment, t.tag_id, t.numeric_value
         FROM running_records rr
         LEFT JOIN running_record_to_record_tags t ON t.running_record_id = rr.type_id
         ORDER BY rr.time_started, rr.type_id, t.tag_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, Option<f64>>(4)?,
        ))
    })?;
    let mut result: Vec<RunningRecord> = Vec::new();
    for row in rows {
        let (type_id, time_started, comment, tag_id, value) = row?;
        if let Some(last) = result.last_mut().filter(|r| r.type_id == type_id) {
            if let Some(tag_id) = tag_id {
                last.tags.push(TagValue { tag_id, value });
            }
        } else {
            let mut record = RunningRecord {
                type_id,
                time_started,
                comment,
                tags: Vec::new(),
            };
            if let Some(tag_id) = tag_id {
                record.tags.push(TagValue { tag_id, value });
            }
            result.push(record);
        }
    }
    Ok(result)
}

pub fn get_running(conn: &Connection, type_id: i64) -> AppResult<Option<RunningRecord>> {
    Ok(list_running(conn)?
        .into_iter()
        .find(|r| r.type_id == type_id))
}

pub fn replace_running_tags(conn: &Connection, type_id: i64, tags: &[TagValue]) -> AppResult<()> {
    conn.execute(
        "DELETE FROM running_record_to_record_tags WHERE running_record_id = ?1",
        params![type_id],
    )?;
    for tag in tags {
        conn.execute(
            "INSERT OR REPLACE INTO running_record_to_record_tags (running_record_id, tag_id, numeric_value)
             VALUES (?1, ?2, ?3)",
            params![type_id, tag.tag_id, tag.value],
        )?;
    }
    Ok(())
}

pub fn upsert_running(conn: &Connection, record: &RunningRecord) -> AppResult<()> {
    conn.execute(
        "INSERT INTO running_records (type_id, time_started, comment) VALUES (?1, ?2, ?3)
         ON CONFLICT(type_id) DO UPDATE SET time_started = excluded.time_started, comment = excluded.comment",
        params![record.type_id, record.time_started, record.comment],
    )?;
    replace_running_tags(conn, record.type_id, &record.tags)
}

pub fn delete_running(conn: &Connection, type_id: i64) -> AppResult<()> {
    conn.execute(
        "DELETE FROM running_records WHERE type_id = ?1",
        params![type_id],
    )?;
    Ok(())
}

/// Appends the running record tags to the default tags of the activity.
/// Returns the merged list, default tags first.
pub fn merge_default_tags(
    conn: &Connection,
    type_id: i64,
    tags: &[TagValue],
) -> AppResult<Vec<TagValue>> {
    let record_type = get_record_type(conn, type_id)?;
    let mut merged: Vec<TagValue> = Vec::new();
    for tag_id in record_type.default_tag_ids {
        get_tag(conn, tag_id)?;
        merged.push(TagValue {
            tag_id,
            value: None,
        });
    }
    for tag in tags {
        if !merged.iter().any(|t| t.tag_id == tag.tag_id) {
            merged.push(tag.clone());
        }
    }
    Ok(merged)
}
