use chrono::DateTime;
use chrono_tz::Tz;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::ranges::ResolvedRange;
use crate::timeutil::{floor_sec, format_csv_datetime, parse_csv_datetime};

// ---------------------------------------------------------------------------
// CSV writing / parsing
// ---------------------------------------------------------------------------

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn csv_write_row(fields: &[String]) -> String {
    let mut row = fields
        .iter()
        .map(|f| csv_escape(f))
        .collect::<Vec<_>>()
        .join(",");
    row.push_str("\r\n");
    row
}

/// Parses RFC 4180 style CSV, handling a UTF-8 BOM and CRLF or LF line endings.
pub fn parse_csv(input: &str) -> AppResult<Vec<Vec<String>>> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut after_closing_quote = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                    after_closing_quote = true;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        if after_closing_quote {
            match c {
                ',' => {
                    row.push(std::mem::take(&mut field));
                    after_closing_quote = false;
                    field_started = false;
                }
                '\r' | '\n' => {
                    if c == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    after_closing_quote = false;
                    field_started = false;
                }
                other => {
                    return Err(AppError::bad(format!(
                        "unexpected character after closing CSV quote: {other}"
                    )))
                }
            }
            continue;
        }
        match c {
            '"' => {
                if field_started && !field.is_empty() {
                    return Err(AppError::bad("quote inside an unquoted CSV field"));
                }
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            other => {
                field.push(other);
                field_started = true;
            }
        }
    }
    if in_quotes {
        return Err(AppError::bad("unclosed quoted CSV field"));
    }
    if field_started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn format_tag_value(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn record_tag_full_names(record: &Record, tags: &[RecordTag]) -> String {
    let mut parts = Vec::new();
    for tag_value in &record.tags {
        let Some(tag) = tags.iter().find(|t| t.id == tag_value.tag_id) else {
            continue;
        };
        match tag_value.value {
            Some(value) => parts.push(format!(
                "{} ({}{})",
                tag.name,
                format_tag_value(value),
                tag.value_suffix
            )),
            None => parts.push(tag.name.clone()),
        }
    }
    parts.join(", ")
}

pub const CSV_HEADER: &str = "activity name,time started,time ended,comment,categories,record tags,duration,duration minutes\r\n";

/// Exports records as CSV using the same columns as the Android app.
pub fn export_csv(
    conn: &Connection,
    range: Option<&ResolvedRange>,
    tz: Tz,
    utc: bool,
) -> AppResult<String> {
    let types = db::list_record_types(conn, true)?;
    let categories = db::list_categories(conn)?;
    let tags = db::list_tags(conn, true)?;
    let type_categories: std::collections::HashMap<i64, Vec<&Category>> = {
        let mut map: std::collections::HashMap<i64, Vec<&Category>> =
            std::collections::HashMap::new();
        for record_type in &types {
            for category_id in &record_type.category_ids {
                if let Some(category) = categories.iter().find(|c| c.id == *category_id) {
                    map.entry(record_type.id).or_default().push(category);
                }
            }
        }
        map
    };

    let mut records = match range {
        Some(r) if !r.is_all() => db::list_records_overlapping(conn, r.from, r.to)?,
        _ => db::list_all_records(conn)?,
    };
    records.sort_by_key(|r| (r.time_started, r.id));

    let mut out = String::from("\u{feff}");
    out.push_str(CSV_HEADER);
    for record in &records {
        let Some(record_type) = types.iter().find(|t| t.id == record.type_id) else {
            continue;
        };
        let category_names = type_categories
            .get(&record.type_id)
            .map(|cats| {
                cats.iter()
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let duration_ms = (record.time_ended - record.time_started).max(0);
        let hours = duration_ms / 3_600_000;
        let minutes = (duration_ms % 3_600_000) / 60_000;
        let seconds = (duration_ms % 60_000) / 1000;
        let fields = vec![
            record_type.name.clone(),
            format_csv_datetime(record.time_started, tz, utc),
            format_csv_datetime(record.time_ended, tz, utc),
            record.comment.clone(),
            category_names,
            record_tag_full_names(record, &tags),
            format!("{hours}:{minutes}:{seconds}"),
            (duration_ms / 60_000).to_string(),
        ];
        out.push_str(&csv_write_row(&fields));
    }
    Ok(out)
}

fn parse_export_datetime(value: &str, tz: Tz) -> Option<i64> {
    let trimmed = value.trim();
    if trimmed.ends_with('Z') || trimmed.contains('+') || trimmed.matches('-').count() > 2 {
        if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
            return Some(dt.timestamp_millis());
        }
    }
    parse_csv_datetime(trimmed, tz)
}

#[derive(Debug, Clone, Serialize)]
pub struct CsvImportResult {
    pub added: i64,
    pub skipped: i64,
    pub created_types: i64,
}

/// Imports records from a CSV file. Unknown activity names create activities.
pub fn import_csv(conn: &Connection, input: &str, tz: Tz) -> AppResult<CsvImportResult> {
    let rows = parse_csv(input)?;
    let mut types = db::list_record_types(conn, true)?;
    let mut added = 0i64;
    let mut skipped = 0i64;
    let mut created_types = 0i64;
    let palette = [
        "#F53639", "#E91E63", "#9C27B0", "#673AB7", "#3F51B5", "#2196F3", "#00BCD4", "#009688",
        "#4CAF50", "#FF9800", "#607D8B",
    ];

    for (index, row) in rows.iter().enumerate() {
        if row.len() < 4 {
            if index > 0 {
                skipped += 1;
            }
            continue;
        }
        let type_name = row[0].trim();
        if type_name.is_empty() {
            if index > 0 {
                skipped += 1;
            }
            continue;
        }
        let Some(start) = parse_export_datetime(&row[1], tz) else {
            skipped += 1;
            continue;
        };
        let Some(end) = parse_export_datetime(&row[2], tz) else {
            skipped += 1;
            continue;
        };
        let start = floor_sec(start);
        let end = floor_sec(end);
        if end <= start {
            skipped += 1;
            continue;
        }
        let type_id = match types.iter().find(|t| t.name == type_name) {
            Some(existing) => existing.id,
            None => {
                let color = palette[types.len() % palette.len()].to_string();
                let created = db::create_record_type(
                    conn,
                    &RecordTypeInput {
                        name: type_name.to_string(),
                        icon: String::new(),
                        color,
                        end_color: None,
                        gradient_angle: None,
                        hidden: false,
                        default_duration_secs: 0,
                        note: String::new(),
                        category_ids: vec![],
                        tag_ids: vec![],
                        default_tag_ids: vec![],
                    },
                )?;
                types.push(created.clone());
                created_types += 1;
                created.id
            }
        };
        db::create_record(
            conn,
            &RecordInput {
                type_id,
                time_started: start,
                time_ended: end,
                comment: row[3].trim().to_string(),
                tags: vec![],
            },
        )?;
        added += 1;
    }
    Ok(CsvImportResult {
        added,
        skipped,
        created_types,
    })
}

// ---------------------------------------------------------------------------
// JSON backup
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub exported_at: i64,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub record_types: Vec<RecordType>,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub tags: Vec<RecordTag>,
    #[serde(default)]
    pub goals: Vec<Goal>,
    #[serde(default)]
    pub records: Vec<Record>,
}

pub const BACKUP_FORMAT: &str = "simple-time-tracker-rs";
pub const BACKUP_VERSION: u32 = 1;

pub fn export_backup(
    conn: &Connection,
    include_records: bool,
    now_ms: i64,
) -> AppResult<BackupFile> {
    Ok(BackupFile {
        format: BACKUP_FORMAT.to_string(),
        version: BACKUP_VERSION,
        exported_at: now_ms,
        settings: Some(db::get_settings(conn)),
        record_types: db::list_record_types(conn, true)?,
        categories: db::list_categories(conn)?,
        tags: db::list_tags(conn, true)?,
        goals: db::list_goals(conn)?,
        records: if include_records {
            db::list_all_records(conn)?
        } else {
            Vec::new()
        },
    })
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct RestoreReport {
    pub record_types: i64,
    pub categories: i64,
    pub tags: i64,
    pub goals: i64,
    pub records: i64,
    pub skipped_records: i64,
    pub skipped_goals: i64,
    /// Number of settings applied from a backup (Android `prefs` rows).
    pub prefs_restored: i64,
    /// Rows for features or keys this port does not know about.
    pub ignored_rows: i64,
    /// `android` for the Android text format, `json` for the legacy JSON format.
    pub source_format: String,
}

pub(crate) fn wipe_all(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "DELETE FROM running_record_to_record_tags;
         DELETE FROM running_records;
         DELETE FROM record_to_record_tags;
         DELETE FROM records;
         DELETE FROM record_type_default_tags;
         DELETE FROM record_type_tags;
         DELETE FROM record_type_categories;
         DELETE FROM record_type_goals;
         DELETE FROM record_tags;
         DELETE FROM categories;
         DELETE FROM record_types;
         DELETE FROM sqlite_sequence;",
    )?;
    Ok(())
}

/// Replaces all data with the contents of a backup file.
/// Settings are restored only when `restore_settings` is true.
pub fn restore_backup(
    conn: &Connection,
    backup: &BackupFile,
    restore_settings: bool,
) -> AppResult<RestoreReport> {
    if backup.format != BACKUP_FORMAT {
        return Err(AppError::bad("not a simple-time-tracker-rs backup file"));
    }
    if backup.version > BACKUP_VERSION {
        return Err(AppError::bad(
            "backup was created by a newer version of the app",
        ));
    }
    let tx = conn.unchecked_transaction()?;
    wipe_all(&tx)?;

    let mut report = RestoreReport {
        source_format: "json".to_string(),
        ..RestoreReport::default()
    };

    for category in &backup.categories {
        if category.id <= 0 || category.name.trim().is_empty() {
            continue;
        }
        let color = db::validate_color(&category.color).unwrap_or_else(|_| "#607D8B".to_string());
        tx.execute(
            "INSERT OR REPLACE INTO categories (id, name, color, note, sort_order) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![category.id, category.name.trim(), color, category.note, category.sort_order],
        )?;
        report.categories += 1;
    }

    for tag in &backup.tags {
        if tag.id <= 0 || tag.name.trim().is_empty() {
            continue;
        }
        let color = db::validate_color(&tag.color).unwrap_or_else(|_| "#607D8B".to_string());
        tx.execute(
            "INSERT OR REPLACE INTO record_tags
                (id, name, icon, color, icon_color_source, archived, note, value_type, value_suffix, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                tag.id,
                tag.name.trim(),
                tag.icon,
                color,
                if tag.icon_color_source > 0 { tag.icon_color_source } else { 0 },
                if tag.archived { 1 } else { 0 },
                tag.note,
                if tag.value_type == 1 { 1 } else { 0 },
                tag.value_suffix,
                tag.sort_order
            ],
        )?;
        report.tags += 1;
    }

    let category_ids: Vec<i64> = backup.categories.iter().map(|c| c.id).collect();
    let tag_ids: Vec<i64> = backup.tags.iter().map(|t| t.id).collect();
    let type_ids: Vec<i64> = backup.record_types.iter().map(|t| t.id).collect();

    for (index, record_type) in backup.record_types.iter().enumerate() {
        if record_type.id <= 0 || record_type.name.trim().is_empty() {
            continue;
        }
        let color =
            db::validate_color(&record_type.color).unwrap_or_else(|_| "#607D8B".to_string());
        let end_color = record_type
            .end_color
            .as_deref()
            .and_then(|c| db::validate_color(c).ok());
        tx.execute(
            "INSERT OR REPLACE INTO record_types
                (id, name, icon, color, end_color, gradient_angle, hidden, default_duration_secs, note, archived, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                record_type.id,
                record_type.name.trim(),
                record_type.icon,
                color,
                end_color,
                record_type.gradient_angle,
                if record_type.hidden { 1 } else { 0 },
                record_type.default_duration_secs.max(0),
                record_type.note,
                if record_type.archived { 1 } else { 0 },
                if record_type.sort_order == 0 { index as i64 } else { record_type.sort_order }
            ],
        )?;
        for category_id in &record_type.category_ids {
            if category_ids.contains(category_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_type_categories (record_type_id, category_id) VALUES (?1, ?2)",
                    params![record_type.id, category_id],
                )?;
            }
        }
        for tag_id in &record_type.tag_ids {
            if tag_ids.contains(tag_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_type_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                    params![record_type.id, tag_id],
                )?;
            }
        }
        for tag_id in &record_type.default_tag_ids {
            if tag_ids.contains(tag_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_type_default_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                    params![record_type.id, tag_id],
                )?;
            }
        }
        report.record_types += 1;
    }

    for tag in &backup.tags {
        if !tag_ids.contains(&tag.id) || tag.name.trim().is_empty() {
            continue;
        }
        for type_id in &tag.record_type_ids {
            if type_ids.contains(type_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_type_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                    params![type_id, tag.id],
                )?;
            }
        }
        if tag.icon_color_source > 0 && !type_ids.contains(&tag.icon_color_source) {
            tx.execute(
                "UPDATE record_tags SET icon_color_source = 0 WHERE id = ?1",
                params![tag.id],
            )?;
        }
    }

    for goal in &backup.goals {
        let owner_exists = match goal.owner_type {
            GOAL_OWNER_ACTIVITY => type_ids.contains(&goal.owner_id),
            GOAL_OWNER_CATEGORY => category_ids.contains(&goal.owner_id),
            GOAL_OWNER_TAG => tag_ids.contains(&goal.owner_id),
            _ => false,
        };
        let valid = owner_exists
            && (0..=5).contains(&goal.range)
            && (0..=1).contains(&goal.goal_type)
            && (0..=1).contains(&goal.subtype)
            && goal.value > 0
            && goal.days_of_week.len() == 7
            && goal.days_of_week.chars().all(|c| c == '0' || c == '1')
            && goal.days_of_week.contains('1');
        if !valid {
            report.skipped_goals += 1;
            continue;
        }
        tx.execute(
            "INSERT INTO record_type_goals (id, owner_type, owner_id, range, type, subtype, value, days_of_week)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                goal.id,
                goal.owner_type,
                goal.owner_id,
                goal.range,
                goal.goal_type,
                goal.subtype,
                goal.value,
                goal.days_of_week
            ],
        )?;
        report.goals += 1;
    }

    for record in &backup.records {
        if record.id <= 0
            || !type_ids.contains(&record.type_id)
            || record.time_ended <= record.time_started
            || record.time_started < 0
        {
            report.skipped_records += 1;
            continue;
        }
        tx.execute(
            "INSERT OR REPLACE INTO records (id, type_id, time_started, time_ended, comment)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                record.id,
                record.type_id,
                record.time_started,
                record.time_ended,
                record.comment
            ],
        )?;
        for tag in &record.tags {
            if tag_ids.contains(&tag.tag_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_to_record_tags (record_id, tag_id, numeric_value)
                     VALUES (?1, ?2, ?3)",
                    params![record.id, tag.tag_id, tag.value.filter(|v| v.is_finite())],
                )?;
            }
        }
        report.records += 1;
    }

    if restore_settings {
        if let Some(settings) = &backup.settings {
            db::save_settings(&tx, &settings.clone().sanitize())?;
            report.prefs_restored = 1;
        }
    }
    db::set_meta_i64(&tx, db::META_POMODORO_STARTED, 0)?;
    db::set_meta_i64(&tx, db::META_POMODORO_PAUSED, 0)?;
    tx.commit()?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Other data operations
// ---------------------------------------------------------------------------

pub fn delete_all_records(conn: &Connection) -> AppResult<i64> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM records", [], |row| row.get(0))?;
    conn.execute_batch(
        "DELETE FROM running_record_to_record_tags;
         DELETE FROM running_records;
         DELETE FROM record_to_record_tags;
         DELETE FROM records;
         DELETE FROM sqlite_sequence WHERE name IN ('records');",
    )?;
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, 0)?;
    db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    Ok(count)
}

/// Removes activities, categories, tags, goals and records. Settings are kept.
pub fn clear_all_data(conn: &Connection) -> AppResult<()> {
    wipe_all(conn)?;
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, 0)?;
    db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    Ok(())
}

fn ics_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

fn ics_utc(ms: i64) -> String {
    DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .map(|dt| dt.format("%Y%m%dT%H%M%SZ").to_string())
        .unwrap_or_default()
}

/// Exports records as calendar events.
pub fn export_ics(
    conn: &Connection,
    range: Option<&ResolvedRange>,
    now_ms: i64,
) -> AppResult<String> {
    let types = db::list_record_types(conn, true)?;
    let tags = db::list_tags(conn, true)?;
    let mut records = match range {
        Some(r) if !r.is_all() => db::list_records_overlapping(conn, r.from, r.to)?,
        _ => db::list_all_records(conn)?,
    };
    records.sort_by_key(|r| (r.time_started, r.id));
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//TomzxCode//Simple Time Tracker//EN\r\nCALSCALE:GREGORIAN\r\n");
    let stamp = ics_utc(now_ms);
    for record in &records {
        let Some(record_type) = types.iter().find(|t| t.id == record.type_id) else {
            continue;
        };
        let mut description = record.comment.clone();
        let tag_names = record_tag_full_names(record, &tags);
        if !tag_names.is_empty() {
            if !description.is_empty() {
                description.push('\n');
            }
            description.push_str(&tag_names);
        }
        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&format!("UID:stt-{}@simple-time-tracker-rs\r\n", record.id));
        out.push_str(&format!("DTSTAMP:{stamp}\r\n"));
        out.push_str(&format!("DTSTART:{}\r\n", ics_utc(record.time_started)));
        out.push_str(&format!("DTEND:{}\r\n", ics_utc(record.time_ended)));
        out.push_str(&format!("SUMMARY:{}\r\n", ics_escape(&record_type.name)));
        if !description.is_empty() {
            out.push_str(&format!("DESCRIPTION:{}\r\n", ics_escape(&description)));
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_round_trip_handles_quotes_and_commas() {
        let input = "\u{feff}a,b,c\r\n\"x, y\",\"say \"\"hi\"\"\",\"line\nbreak\"\r\n";
        let rows = parse_csv(input).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1], vec!["x, y", "say \"hi\"", "line\nbreak"]);
    }

    #[test]
    fn csv_writer_quotes_when_needed() {
        let row = csv_write_row(&["a".into(), "b,c".into(), "d\"e".into()]);
        assert_eq!(row, "a,\"b,c\",\"d\"\"e\"\r\n");
    }

    #[test]
    fn csv_unclosed_quote_is_an_error() {
        assert!(parse_csv("a,\"b").is_err());
    }
}
