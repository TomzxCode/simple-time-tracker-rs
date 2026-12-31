//! Reader and writer for the Android Simple Time Tracker backup file format.
//!
//! The format is a UTF-8 text file with one row per line and tab-separated
//! fields. The first line is always `app simple time tracker`. Every following
//! line starts with a row type:
//!
//! ```text
//! recordType         id name icon colorId hidden - colorInt - - - defaultDuration note endColorId endColorInt angle
//! record             id typeId timeStarted timeEnded comment -
//! category           id name colorId colorInt note
//! typeCategory       recordTypeId categoryId
//! recordTag          id - name archived colorId colorInt icon iconColorSource note valueType valueSuffix
//! recordToRecordTag  recordId tagId numericValue
//! typeToRecordTag    recordTypeId tagId
//! typeToDefaultTag   recordTypeId tagId
//! recordTypeGoal     id typeId range type value categoryId daysOfWeek subtype tagId
//! prefs              key value
//! ```
//!
//! Rows for features this port does not have (shortcuts, filters, reminders,
//! complex rules, favourite comments, colors and icons) are ignored on import
//! and never written on export. Newlines inside notes and comments are stored
//! as `␤` and tabs are replaced with spaces. Colors are stored as a palette
//! index (`colorId`) or as a signed 32-bit ARGB integer in decimal (`colorInt`).
//! Weekday masks are seven characters, Sunday first.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rusqlite::{params, Connection};

use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::transfer::{wipe_all, RestoreReport};

pub const BACKUP_IDENTIFICATION: &str = "app simple time tracker";

/// Palette order used by the Android app. The index is the `colorId` value.
pub const ANDROID_PALETTE: [&str; 19] = [
    "#000000", "#F53639", "#E91E63", "#9C27B0", "#673AB7", "#3F51B5", "#2196F3", "#03A9F4",
    "#00BCD4", "#009688", "#4CAF50", "#8BC34A", "#CDDC39", "#FFEB3B", "#FFC107", "#FF9800",
    "#FF5722", "#785248", "#607D8B",
];

const MATERIAL_ICONS: &str = include_str!("../assets/material_icons.txt");
const ANDROID_ICONS: &str = include_str!("../assets/android_icons.txt");

/// Material icon names this port uses in presets that the Android app does not
/// bundle as drawables, mapped to the closest drawable it does have.
const ICON_TO_ANDROID_FALLBACK: &[(&str, &str)] = &[
    ("headphones", "headset"),
    ("smart_display", "ondemand_video"),
    ("coffee", "local_cafe"),
    ("bed", "hotel"),
    ("auto_stories", "menu_book"),
];

fn material_icons() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| MATERIAL_ICONS.lines().collect())
}

fn android_icons() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| ANDROID_ICONS.lines().collect())
}

// ---------------------------------------------------------------------------
// Field encoding helpers
// ---------------------------------------------------------------------------

fn clean_tabs(value: &str) -> String {
    value.replace('\t', " ")
}

fn escape_newlines(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                // A CRLF pair becomes a single marker, like in the Android app.
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\u{2424}');
            }
            '\n' => out.push('\u{2424}'),
            other => out.push(other),
        }
    }
    out
}

fn restore_newlines(value: &str) -> String {
    value.replace('\u{2424}', "\n")
}

/// Single line text: tabs and every newline form become spaces.
fn clean_line(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ")
}

/// Multi-line text that stays on one row: tabs become spaces, newlines become `␤`.
fn escape_text(value: &str) -> String {
    escape_newlines(&clean_tabs(value))
}

fn row(row_type: &str, fields: &[String]) -> String {
    let mut line = String::from(row_type);
    for field in fields {
        line.push('\t');
        line.push_str(field);
    }
    line.push('\n');
    line
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

// ---------------------------------------------------------------------------
// Colors
// ---------------------------------------------------------------------------

fn parse_hex(hex: &str) -> [u8; 3] {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() >= 6 && clean[..6].chars().all(|c| c.is_ascii_hexdigit()) {
        [
            u8::from_str_radix(&clean[0..2], 16).unwrap_or(0),
            u8::from_str_radix(&clean[2..4], 16).unwrap_or(0),
            u8::from_str_radix(&clean[4..6], 16).unwrap_or(0),
        ]
    } else {
        [0, 0, 0]
    }
}

/// Converts `#RRGGBB` to the signed 32-bit ARGB integer used by Android.
fn hex_to_argb(hex: &str) -> i32 {
    let [r, g, b] = parse_hex(hex);
    (0xFF00_0000u32 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32) as i32
}

/// Returns the `(colorId, colorInt)` fields for a color. Palette colors are
/// written as an index with an empty custom value, like the Android app does.
fn color_to_fields(hex: &str) -> (String, String) {
    if let Some(index) = ANDROID_PALETTE
        .iter()
        .position(|c| c.eq_ignore_ascii_case(hex))
    {
        (index.to_string(), String::new())
    } else {
        ("0".to_string(), hex_to_argb(hex).to_string())
    }
}

/// Reads a color from `(colorId, colorInt)` fields. A non-empty `colorInt`
/// wins; otherwise the palette entry at `colorId` is used. Falls back to black.
fn color_from_fields(color_id: &str, color_int: &str) -> String {
    let custom = color_int.trim();
    if !custom.is_empty() {
        if let Ok(value) = custom.parse::<i64>() {
            return format!("#{:06X}", (value as u32) & 0x00FF_FFFF);
        }
        let hex = custom.trim_start_matches('#');
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return format!("#{}", hex.to_uppercase());
        }
    }
    if let Ok(index) = color_id.trim().parse::<usize>() {
        if let Some(color) = ANDROID_PALETTE.get(index) {
            return color.to_string();
        }
    }
    "#000000".to_string()
}

fn normalize_angle(angle: i64) -> i64 {
    angle.rem_euclid(360)
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

/// Converts an icon stored by this port to the string the Android app keeps in
/// its database: `ic_<name>_24px` for bundled drawables, raw text otherwise.
pub fn our_icon_to_android(icon: &str) -> String {
    let icon = icon.trim();
    if icon.is_empty() {
        return String::new();
    }
    if material_icons().contains(icon) {
        if android_icons().contains(icon) {
            return format!("ic_{icon}_24px");
        }
        if let Some((_, fallback)) = ICON_TO_ANDROID_FALLBACK
            .iter()
            .find(|(ours, _)| *ours == icon)
        {
            return format!("ic_{fallback}_24px");
        }
        return String::new();
    }
    clean_line(icon)
}

/// Converts an icon from an Android backup to this port's representation:
/// bundled drawable names become Material icon names, anything else is text.
pub fn android_icon_to_ours(icon: &str) -> String {
    let icon = icon.trim();
    if icon.is_empty() {
        return String::new();
    }
    if let Some(rest) = icon.strip_prefix("ic_") {
        let name = rest.strip_suffix("_24px").unwrap_or(rest);
        if material_icons().contains(name) {
            return name.to_string();
        }
        // A drawable this port has no font glyph for: leave the icon empty
        // rather than showing the raw drawable name as text.
        return String::new();
    }
    icon.to_string()
}

// ---------------------------------------------------------------------------
// Weekdays
// ---------------------------------------------------------------------------

/// Converts this port's Monday-first weekday mask to the Android Sunday-first mask.
pub fn days_to_android(ours: &str) -> String {
    (0..7)
        .map(|i| {
            if ours.as_bytes().get((i + 6) % 7) == Some(&b'1') {
                '1'
            } else {
                '0'
            }
        })
        .collect()
}

/// Converts an Android Sunday-first weekday mask to this port's Monday-first mask.
/// Missing characters count as selected, matching the Android app's parser.
pub fn days_from_android(android: &str) -> String {
    let mut result = ['1'; 7];
    for i in 0..7 {
        // Android index 0 is Sunday; this port's index 0 is Monday.
        let selected = matches!(android.as_bytes().get(i), None | Some(&b'1'));
        result[(i + 6) % 7] = if selected { '1' } else { '0' };
    }
    result.iter().collect()
}

/// ISO weekday (1 = Monday .. 7 = Sunday) to the Java Calendar constant used by
/// Android (1 = Sunday, 2 = Monday, .. 7 = Saturday).
pub fn first_day_to_android(ours: u8) -> i64 {
    let day = ours.clamp(1, 7);
    if day == 7 {
        1
    } else {
        day as i64 + 1
    }
}

pub fn first_day_from_android(android: i64) -> Option<u8> {
    match android {
        1 => Some(7),
        2..=7 => Some((android - 1) as u8),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Settings <-> prefs rows
// ---------------------------------------------------------------------------

fn bool_pref(value: bool) -> String {
    if value {
        "1".to_string()
    } else {
        "0".to_string()
    }
}

/// Settings written as Android `prefs` rows.
pub fn settings_to_prefs(settings: &Settings) -> Vec<(&'static str, String)> {
    let s = settings;
    let dark = match s.dark_mode.as_str() {
        "dark" => "1",
        "light" => "2",
        _ => "0",
    };
    let duration = match s.duration_format.as_str() {
        "proportional" => "1",
        "minutes" => "2",
        "days" => "3",
        _ => "0",
    };
    let order = match s.type_order.as_str() {
        "color" => "1",
        "manual" => "2",
        _ => "0",
    };
    let filter = match s.chart_filter_type.as_str() {
        "category" => "1",
        "tag" => "2",
        _ => "0",
    };
    vec![
        ("darkMode2", dark.to_string()),
        ("useMilitaryTimeFormat", bool_pref(s.use_24h)),
        ("showSeconds", bool_pref(s.show_seconds)),
        ("durationPresentationFormat", duration.to_string()),
        (
            "firstDayOfWeek",
            first_day_to_android(s.first_day_of_week).to_string(),
        ),
        (
            "startOfDayShift",
            (s.start_of_day_shift_mins * 60_000).to_string(),
        ),
        ("enableRepeatButton", bool_pref(s.show_repeat_button)),
        (
            "repeatButtonType",
            if s.repeat_button_mode == "before_last" {
                "1"
            } else {
                "0"
            }
            .to_string(),
        ),
        (
            "showUntrackedInRecords",
            bool_pref(s.show_untracked_in_records),
        ),
        (
            "showUntrackedInStatistics",
            bool_pref(s.show_untracked_in_statistics),
        ),
        (
            "ignoreShortUntrackedDuration",
            s.ignore_short_untracked_secs.max(0).to_string(),
        ),
        (
            "untrackedDaysOfWeek",
            days_to_android(&s.untracked_days_of_week),
        ),
        (
            "untrackedRangeEnabled",
            bool_pref(s.untracked_range_enabled),
        ),
        (
            "untrackedRangeStart",
            (s.untracked_range_start_secs.max(0) * 1000).to_string(),
        ),
        (
            "untrackedRangeEnd",
            (s.untracked_range_end_secs.max(0) * 1000).to_string(),
        ),
        ("allowMultitasking", bool_pref(s.allow_multitasking)),
        (
            "ignoreShortRecordsDuration",
            s.ignore_short_records_secs.max(0).to_string(),
        ),
        ("enablePomodoroMode", bool_pref(s.enable_pomodoro)),
        (
            "pomodoroFocusTime",
            s.pomodoro.focus_secs.max(0).to_string(),
        ),
        (
            "pomodoroBreakTime",
            s.pomodoro.break_secs.max(0).to_string(),
        ),
        (
            "pomodoroLongBreakTime",
            s.pomodoro.long_break_secs.max(0).to_string(),
        ),
        (
            "pomodoroPeriodsUntilLongBreak",
            s.pomodoro.periods_until_long_break.max(0).to_string(),
        ),
        (
            "autostartPomodoroActivities",
            s.pomodoro
                .auto_start_type_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(","),
        ),
        ("showGoalsSeparately", bool_pref(s.show_goals_tab)),
        ("numberOfCards", s.cards_per_row.to_string()),
        ("cardOrder", order.to_string()),
        ("keepStatisticsRange", bool_pref(s.keep_statistics_range)),
        ("chartFilterType", filter.to_string()),
    ]
}

/// Applies one Android `prefs` row to settings. Returns true when the key is
/// understood by this port.
pub fn apply_pref(settings: &mut Settings, key: &str, value: &str) -> bool {
    let value = value.trim();
    let number = || value.parse::<i64>().ok();
    let flag = || value.parse::<i64>().ok().map(|n| n == 1);
    match key {
        "darkMode2" => match number() {
            Some(0) => settings.dark_mode = "system".to_string(),
            Some(1) => settings.dark_mode = "dark".to_string(),
            Some(2) => settings.dark_mode = "light".to_string(),
            _ => return false,
        },
        "useMilitaryTimeFormat" => match flag() {
            Some(v) => settings.use_24h = v,
            None => return false,
        },
        "showSeconds" => match flag() {
            Some(v) => settings.show_seconds = v,
            None => return false,
        },
        "durationPresentationFormat" => match number() {
            Some(0) => settings.duration_format = "hours".to_string(),
            Some(1) => settings.duration_format = "proportional".to_string(),
            Some(2) => settings.duration_format = "minutes".to_string(),
            Some(3) => settings.duration_format = "days".to_string(),
            _ => return false,
        },
        "firstDayOfWeek" => match number().and_then(first_day_from_android) {
            Some(day) => settings.first_day_of_week = day,
            None => return false,
        },
        "startOfDayShift" => match number() {
            Some(ms) => settings.start_of_day_shift_mins = ms / 60_000,
            None => return false,
        },
        "enableRepeatButton" => match flag() {
            Some(v) => settings.show_repeat_button = v,
            None => return false,
        },
        "repeatButtonType" => match number() {
            Some(0) => settings.repeat_button_mode = "last".to_string(),
            Some(1) => settings.repeat_button_mode = "before_last".to_string(),
            _ => return false,
        },
        "showUntrackedInRecords" => match flag() {
            Some(v) => settings.show_untracked_in_records = v,
            None => return false,
        },
        "showUntrackedInStatistics" => match flag() {
            Some(v) => settings.show_untracked_in_statistics = v,
            None => return false,
        },
        "ignoreShortUntrackedDuration" => match number() {
            Some(v) => settings.ignore_short_untracked_secs = v.max(0),
            None => return false,
        },
        "untrackedDaysOfWeek" => settings.untracked_days_of_week = days_from_android(value),
        "untrackedRangeEnabled" => match flag() {
            Some(v) => settings.untracked_range_enabled = v,
            None => return false,
        },
        "untrackedRangeStart" => match number() {
            Some(ms) => settings.untracked_range_start_secs = ms / 1000,
            None => return false,
        },
        "untrackedRangeEnd" => match number() {
            Some(ms) => settings.untracked_range_end_secs = ms / 1000,
            None => return false,
        },
        "allowMultitasking" => match flag() {
            Some(v) => settings.allow_multitasking = v,
            None => return false,
        },
        "ignoreShortRecordsDuration" => match number() {
            Some(v) => settings.ignore_short_records_secs = v.max(0),
            None => return false,
        },
        "enablePomodoroMode" => match flag() {
            Some(v) => settings.enable_pomodoro = v,
            None => return false,
        },
        "pomodoroFocusTime" => match number() {
            Some(v) if v >= 0 => settings.pomodoro.focus_secs = v,
            _ => return false,
        },
        "pomodoroBreakTime" => match number() {
            Some(v) if v >= 0 => settings.pomodoro.break_secs = v,
            _ => return false,
        },
        "pomodoroLongBreakTime" => match number() {
            Some(v) if v >= 0 => settings.pomodoro.long_break_secs = v,
            _ => return false,
        },
        "pomodoroPeriodsUntilLongBreak" => match number() {
            Some(v) if v >= 0 => settings.pomodoro.periods_until_long_break = v,
            _ => return false,
        },
        "autostartPomodoroActivities" => {
            let ids: Vec<i64> = value
                .split(',')
                .filter_map(|part| part.trim().parse::<i64>().ok())
                .filter(|id| *id > 0)
                .collect();
            settings.pomodoro.auto_start_type_ids = ids;
        }
        "showGoalsSeparately" => match flag() {
            Some(v) => settings.show_goals_tab = v,
            None => return false,
        },
        "numberOfCards" => match number() {
            Some(0) => settings.cards_per_row = Settings::default().cards_per_row,
            Some(v) if (1..=6).contains(&v) => settings.cards_per_row = v as u8,
            _ => return false,
        },
        "cardOrder" => match number() {
            Some(0) => settings.type_order = "name".to_string(),
            Some(1) => settings.type_order = "color".to_string(),
            Some(2) => settings.type_order = "manual".to_string(),
            _ => return false,
        },
        "keepStatisticsRange" => match flag() {
            Some(v) => settings.keep_statistics_range = v,
            None => return false,
        },
        "chartFilterType" => match number() {
            Some(0) => settings.chart_filter_type = "activity".to_string(),
            Some(1) => settings.chart_filter_type = "category".to_string(),
            Some(2) => settings.chart_filter_type = "tag".to_string(),
            _ => return false,
        },
        _ => return false,
    }
    true
}

/// Parses Android manual order pref entries (`"<id>_<order>"` joined by commas).
fn parse_manual_order(value: &str) -> HashMap<i64, i64> {
    value
        .split(',')
        .filter_map(|entry| {
            let (id, order) = entry.trim().split_once('_')?;
            Some((
                id.trim().parse::<i64>().ok()?,
                order.trim().parse::<i64>().ok()?,
            ))
        })
        .collect()
}

fn manual_order_string(ids_and_orders: &[(i64, i64)]) -> String {
    ids_and_orders
        .iter()
        .map(|(id, order)| format!("{id}_{order}"))
        .collect::<Vec<_>>()
        .join(",")
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/// Writes a backup in the Android app's text format. The result can be
/// restored by the Android app and by this port.
pub fn export_android_backup(conn: &Connection, include_records: bool) -> AppResult<String> {
    let settings = db::get_settings(conn);

    let mut types = db::list_record_types(conn, true)?;
    types.sort_by_key(|t| t.id);
    let mut categories = db::list_categories(conn)?;
    categories.sort_by_key(|c| c.id);
    let mut tags = db::list_tags(conn, true)?;
    tags.sort_by_key(|t| t.id);
    let goals = db::list_goals(conn)?;
    let records = if include_records {
        let mut records = db::list_all_records(conn)?;
        records.sort_by_key(|r| r.id);
        records
    } else {
        Vec::new()
    };

    let mut out = String::new();
    out.push_str(BACKUP_IDENTIFICATION);
    out.push('\n');

    for record_type in &types {
        let (color_id, color_int) = color_to_fields(&record_type.color);
        let (end_id, end_int, angle) = match &record_type.end_color {
            Some(end) => {
                let (id, int) = color_to_fields(end);
                (
                    id,
                    int,
                    normalize_angle(record_type.gradient_angle.unwrap_or(0)).to_string(),
                )
            }
            None => (String::new(), String::new(), String::new()),
        };
        let fields = [
            record_type.id.to_string(),
            clean_line(&record_type.name),
            our_icon_to_android(&record_type.icon),
            color_id,
            if record_type.hidden || record_type.archived {
                "1"
            } else {
                "0"
            }
            .to_string(),
            String::new(),
            color_int,
            String::new(),
            String::new(),
            String::new(),
            record_type.default_duration_secs.max(0).to_string(),
            escape_text(&record_type.note),
            end_id,
            end_int,
            angle,
        ];
        out.push_str(&row("recordType", &fields));
    }

    if include_records {
        for record in &records {
            let fields = [
                record.id.to_string(),
                record.type_id.to_string(),
                record.time_started.to_string(),
                record.time_ended.to_string(),
                escape_text(&record.comment),
                String::new(),
            ];
            out.push_str(&row("record", &fields));
        }
    }

    for category in &categories {
        let (color_id, color_int) = color_to_fields(&category.color);
        let fields = [
            category.id.to_string(),
            clean_line(&category.name),
            color_id,
            color_int,
            escape_text(&category.note),
        ];
        out.push_str(&row("category", &fields));
    }

    for record_type in &types {
        for category_id in &record_type.category_ids {
            out.push_str(&row(
                "typeCategory",
                &[record_type.id.to_string(), category_id.to_string()],
            ));
        }
    }

    for tag in &tags {
        let (color_id, color_int) = color_to_fields(&tag.color);
        let fields = [
            tag.id.to_string(),
            String::new(),
            clean_line(&tag.name),
            if tag.archived { "1" } else { "0" }.to_string(),
            color_id,
            color_int,
            our_icon_to_android(&tag.icon),
            tag.icon_color_source.to_string(),
            escape_text(&tag.note),
            if tag.value_type == 1 { "1" } else { "0" }.to_string(),
            clean_line(&tag.value_suffix),
        ];
        out.push_str(&row("recordTag", &fields));
    }

    if include_records {
        for record in &records {
            for tag in &record.tags {
                let value = tag
                    .value
                    .filter(|v| v.is_finite())
                    .map(format_number)
                    .unwrap_or_default();
                out.push_str(&row(
                    "recordToRecordTag",
                    &[record.id.to_string(), tag.tag_id.to_string(), value],
                ));
            }
        }
    }

    for tag in &tags {
        for type_id in &tag.record_type_ids {
            out.push_str(&row(
                "typeToRecordTag",
                &[type_id.to_string(), tag.id.to_string()],
            ));
        }
    }

    for record_type in &types {
        for tag_id in &record_type.default_tag_ids {
            out.push_str(&row(
                "typeToDefaultTag",
                &[record_type.id.to_string(), tag_id.to_string()],
            ));
        }
    }

    for goal in &goals {
        let (type_id, category_id, tag_id) = match goal.owner_type {
            GOAL_OWNER_ACTIVITY => (goal.owner_id, 0, 0),
            GOAL_OWNER_CATEGORY => (0, goal.owner_id, 0),
            _ => (0, 0, goal.owner_id),
        };
        let fields = [
            goal.id.to_string(),
            type_id.to_string(),
            goal.range.to_string(),
            goal.goal_type.to_string(),
            goal.value.to_string(),
            category_id.to_string(),
            days_to_android(&goal.days_of_week),
            goal.subtype.to_string(),
            tag_id.to_string(),
        ];
        out.push_str(&row("recordTypeGoal", &fields));
    }

    // Manual sort orders live in prefs as "<id>_<order>" entries.
    let mut type_sorted = types.clone();
    type_sorted.sort_by_key(|t| (t.sort_order, t.id));
    let card_order_manual = manual_order_string(
        &type_sorted
            .iter()
            .enumerate()
            .map(|(index, t)| (t.id, index as i64))
            .collect::<Vec<_>>(),
    );
    let mut category_sorted = categories.clone();
    category_sorted.sort_by_key(|c| (c.sort_order, c.id));
    let category_order_manual = manual_order_string(
        &category_sorted
            .iter()
            .enumerate()
            .map(|(index, c)| (c.id, index as i64))
            .collect::<Vec<_>>(),
    );
    let mut tag_sorted = tags.clone();
    tag_sorted.sort_by_key(|t| (t.sort_order, t.id));
    let tag_order_manual = manual_order_string(
        &tag_sorted
            .iter()
            .enumerate()
            .map(|(index, t)| (t.id, index as i64))
            .collect::<Vec<_>>(),
    );

    for (key, value) in settings_to_prefs(&settings) {
        out.push_str(&format!("prefs\t{key}\t{value}\n"));
    }
    out.push_str(&format!("prefs\tcardOrderManual\t{card_order_manual}\n"));
    out.push_str(&format!(
        "prefs\tcategoryOrderManual\t{category_order_manual}\n"
    ));
    out.push_str(&format!("prefs\ttagOrderManual\t{tag_order_manual}\n"));

    Ok(out)
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

struct AndroidRecordType {
    id: i64,
    name: String,
    icon: String,
    color: String,
    hidden: bool,
    default_duration_secs: i64,
    note: String,
    end_color: Option<String>,
    gradient_angle: Option<i64>,
    legacy_goals: Vec<(i64, i64)>,
}

struct AndroidRecord {
    id: i64,
    type_id: i64,
    time_started: i64,
    time_ended: i64,
    comment: String,
    legacy_tag_id: Option<i64>,
}

struct AndroidCategory {
    id: i64,
    name: String,
    color: String,
    note: String,
}

struct AndroidTag {
    id: i64,
    name: String,
    archived: bool,
    color: String,
    icon: String,
    icon_color_source: i64,
    note: String,
    value_type: i64,
    value_suffix: String,
}

struct AndroidGoal {
    id: i64,
    owner_type: i64,
    owner_id: i64,
    range: i64,
    goal_type: i64,
    subtype: i64,
    value: i64,
    days_of_week: String,
}

#[derive(Default)]
struct ParsedBackup {
    record_types: Vec<AndroidRecordType>,
    records: Vec<AndroidRecord>,
    categories: Vec<AndroidCategory>,
    type_categories: Vec<(i64, i64)>,
    tags: Vec<AndroidTag>,
    record_tags: Vec<(i64, i64, Option<f64>)>,
    type_tags: Vec<(i64, i64)>,
    type_default_tags: Vec<(i64, i64)>,
    goals: Vec<AndroidGoal>,
    prefs: Vec<(String, String)>,
    legacy_tag_types: Vec<(i64, i64)>,
    ignored_rows: i64,
}

fn field<'a>(parts: &'a [&'a str], index: usize) -> &'a str {
    parts.get(index).copied().unwrap_or("")
}

fn int_field(parts: &[&str], index: usize) -> Option<i64> {
    field(parts, index).trim().parse::<i64>().ok()
}

/// Short, readable preview of a line for error messages. Non-ASCII and control
/// characters are escaped so encoding problems are visible.
fn line_preview(value: &str) -> String {
    let mut out = String::new();
    for (index, c) in value.chars().enumerate() {
        if index >= 40 {
            out.push('…');
            break;
        }
        if c.is_ascii_graphic() || c == ' ' {
            out.push(c);
        } else {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        }
    }
    out
}

/// Splits backup text into lines. Accepts LF, CRLF and lone CR line endings and
/// an optional UTF-8 byte order mark, like a BufferedReader on Android does.
fn backup_lines(text: &str) -> Vec<&str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                lines.push(&text[start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                start = i;
            }
            b'\n' => {
                lines.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn parse_backup(text: &str) -> AppResult<ParsedBackup> {
    let lines = backup_lines(text);
    let mut iter = lines.iter().enumerate();
    // Skip leading blank lines that some editors add before the first row.
    let first = loop {
        match iter.next() {
            Some((_, line)) if line.trim().is_empty() => continue,
            Some((_, line)) => break *line,
            None => break "",
        }
    };
    let header = first.trim();
    if header != BACKUP_IDENTIFICATION {
        let message = if header.is_empty() {
            format!(
                "not a Simple Time Tracker backup file: the file is empty or starts with blank lines instead of \"{BACKUP_IDENTIFICATION}\""
            )
        } else {
            format!(
                "not a Simple Time Tracker backup file: expected the first line \"{BACKUP_IDENTIFICATION}\", found \"{}\"",
                line_preview(header)
            )
        };
        return Err(AppError::bad(message));
    }
    let mut parsed = ParsedBackup::default();

    for line in iter.map(|(_, line)| *line) {
        if line.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[0] {
            "recordType" => {
                let Some(id) = int_field(&parts, 1).filter(|id| *id > 0) else {
                    parsed.ignored_rows += 1;
                    continue;
                };
                let name = clean_line(field(&parts, 2));
                if name.trim().is_empty() {
                    parsed.ignored_rows += 1;
                    continue;
                }
                // Gradient fields exist only in newer backups; all three must be present.
                let (end_color, gradient_angle) = if let Some(end_id) = int_field(&parts, 13) {
                    if parts.len() > 14 {
                        if let Some(angle) = int_field(&parts, 15) {
                            let _ = end_id;
                            (
                                Some(color_from_fields(field(&parts, 13), field(&parts, 14))),
                                Some(normalize_angle(angle)),
                            )
                        } else {
                            (None, None)
                        }
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };
                let mut legacy_goals = Vec::new();
                // Old backups kept goal durations on the activity row:
                // session, daily, weekly and monthly goal times in seconds.
                for (index, range) in [(6usize, 0i64), (8, 1), (9, 2), (10, 3)] {
                    if let Some(seconds) = int_field(&parts, index).filter(|v| *v > 0) {
                        legacy_goals.push((range, seconds));
                    }
                }
                parsed.record_types.push(AndroidRecordType {
                    id,
                    name,
                    icon: android_icon_to_ours(field(&parts, 3)),
                    color: color_from_fields(field(&parts, 4), field(&parts, 7)),
                    hidden: int_field(&parts, 5) == Some(1),
                    default_duration_secs: int_field(&parts, 11).unwrap_or(0).max(0),
                    note: restore_newlines(field(&parts, 12)),
                    end_color,
                    gradient_angle,
                    legacy_goals,
                });
            }
            "record" => {
                let Some(id) = int_field(&parts, 1).filter(|id| *id > 0) else {
                    parsed.ignored_rows += 1;
                    continue;
                };
                parsed.records.push(AndroidRecord {
                    id,
                    type_id: int_field(&parts, 2).unwrap_or(1),
                    time_started: int_field(&parts, 3).unwrap_or(0),
                    time_ended: int_field(&parts, 4).unwrap_or(0),
                    comment: restore_newlines(field(&parts, 5)),
                    // Old backups stored a single tag id on the record row.
                    legacy_tag_id: int_field(&parts, 6).filter(|id| *id != 0),
                });
            }
            "category" => {
                let Some(id) = int_field(&parts, 1).filter(|id| *id > 0) else {
                    parsed.ignored_rows += 1;
                    continue;
                };
                let name = clean_line(field(&parts, 2));
                if name.trim().is_empty() {
                    parsed.ignored_rows += 1;
                    continue;
                }
                parsed.categories.push(AndroidCategory {
                    id,
                    name,
                    color: color_from_fields(field(&parts, 3), field(&parts, 4)),
                    note: restore_newlines(field(&parts, 5)),
                });
            }
            "typeCategory" => {
                if let (Some(type_id), Some(category_id)) =
                    (int_field(&parts, 1), int_field(&parts, 2))
                {
                    parsed.type_categories.push((type_id, category_id));
                }
            }
            "recordTag" => {
                let Some(id) = int_field(&parts, 1).filter(|id| *id > 0) else {
                    parsed.ignored_rows += 1;
                    continue;
                };
                let name = clean_line(field(&parts, 3));
                if name.trim().is_empty() {
                    parsed.ignored_rows += 1;
                    continue;
                }
                let legacy_type_id = int_field(&parts, 2).filter(|id| *id != 0);
                parsed.tags.push(AndroidTag {
                    id,
                    name,
                    archived: int_field(&parts, 4) == Some(1),
                    color: color_from_fields(field(&parts, 5), field(&parts, 6)),
                    icon: android_icon_to_ours(field(&parts, 7)),
                    icon_color_source: int_field(&parts, 8).unwrap_or(0),
                    note: restore_newlines(field(&parts, 9)),
                    value_type: if int_field(&parts, 10) == Some(1) {
                        1
                    } else {
                        0
                    },
                    value_suffix: field(&parts, 11).to_string(),
                });
                if let Some(type_id) = legacy_type_id {
                    parsed.legacy_tag_types.push((id, type_id));
                }
            }
            "recordToRecordTag" => {
                if let (Some(record_id), Some(tag_id)) =
                    (int_field(&parts, 1), int_field(&parts, 2))
                {
                    let value = field(&parts, 3)
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite());
                    parsed.record_tags.push((record_id, tag_id, value));
                }
            }
            "typeToRecordTag" => {
                if let (Some(type_id), Some(tag_id)) = (int_field(&parts, 1), int_field(&parts, 2))
                {
                    parsed.type_tags.push((type_id, tag_id));
                }
            }
            "typeToDefaultTag" => {
                if let (Some(type_id), Some(tag_id)) = (int_field(&parts, 1), int_field(&parts, 2))
                {
                    parsed.type_default_tags.push((type_id, tag_id));
                }
            }
            "recordTypeGoal" => {
                let id = int_field(&parts, 1).unwrap_or(0);
                let type_id = int_field(&parts, 2).unwrap_or(0);
                let category_id = int_field(&parts, 6).unwrap_or(0);
                let tag_id = int_field(&parts, 9).unwrap_or(0);
                let (owner_type, owner_id) = if type_id != 0 {
                    (GOAL_OWNER_ACTIVITY, type_id)
                } else if category_id != 0 {
                    (GOAL_OWNER_CATEGORY, category_id)
                } else {
                    (GOAL_OWNER_TAG, tag_id)
                };
                let range = int_field(&parts, 3)
                    .filter(|v| (0..=5).contains(v))
                    .unwrap_or(0);
                let goal_type = match int_field(&parts, 4) {
                    Some(1) => GOAL_TYPE_COUNT,
                    _ => GOAL_TYPE_DURATION,
                };
                let value = int_field(&parts, 5).unwrap_or(0);
                let subtype = if int_field(&parts, 8) == Some(1) {
                    GOAL_SUBTYPE_LIMIT
                } else {
                    GOAL_SUBTYPE_GOAL
                };
                parsed.goals.push(AndroidGoal {
                    id,
                    owner_type,
                    owner_id,
                    range,
                    goal_type,
                    subtype,
                    value,
                    days_of_week: days_from_android(field(&parts, 7)),
                });
            }
            "prefs" => {
                parsed
                    .prefs
                    .push((field(&parts, 1).to_string(), field(&parts, 2).to_string()));
            }
            // Rows for Android-only features (recordShortcut, activityFilter,
            // favouriteComment, complexRule, scheduledReminder, ...) are skipped.
            _ => {
                parsed.ignored_rows += 1;
            }
        }
    }
    Ok(parsed)
}

/// Restores an Android Simple Time Tracker backup. All existing data is
/// replaced. Settings are restored from the `prefs` rows when `restore_settings`
/// is true, starting from defaults so missing keys behave like on Android.
pub fn import_android_backup(
    conn: &Connection,
    text: &str,
    restore_settings: bool,
) -> AppResult<RestoreReport> {
    let parsed = parse_backup(text)?;
    let tx = conn.unchecked_transaction()?;
    wipe_all(&tx)?;

    let mut report = RestoreReport {
        source_format: "android".to_string(),
        ignored_rows: parsed.ignored_rows,
        ..RestoreReport::default()
    };

    // Categories.
    for (index, category) in parsed.categories.iter().enumerate() {
        tx.execute(
            "INSERT OR REPLACE INTO categories (id, name, color, note, sort_order) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![category.id, category.name.trim(), category.color, category.note, index as i64],
        )?;
        report.categories += 1;
    }

    // Activities.
    for (index, record_type) in parsed.record_types.iter().enumerate() {
        tx.execute(
            "INSERT OR REPLACE INTO record_types
                (id, name, icon, color, end_color, gradient_angle, hidden, default_duration_secs, note, archived, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)",
            params![
                record_type.id,
                record_type.name.trim(),
                record_type.icon,
                record_type.color,
                record_type.end_color,
                record_type.gradient_angle,
                if record_type.hidden { 1 } else { 0 },
                record_type.default_duration_secs,
                record_type.note,
                index as i64
            ],
        )?;
        report.record_types += 1;
    }

    // Tags.
    for (index, tag) in parsed.tags.iter().enumerate() {
        tx.execute(
            "INSERT OR REPLACE INTO record_tags
                (id, name, icon, color, icon_color_source, archived, note, value_type, value_suffix, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                tag.id,
                tag.name.trim(),
                tag.icon,
                tag.color,
                tag.icon_color_source,
                if tag.archived { 1 } else { 0 },
                tag.note,
                tag.value_type,
                tag.value_suffix,
                index as i64
            ],
        )?;
        report.tags += 1;
    }

    let category_ids: HashSet<i64> = parsed.categories.iter().map(|c| c.id).collect();
    let type_ids: HashSet<i64> = parsed.record_types.iter().map(|t| t.id).collect();
    let tag_ids: HashSet<i64> = parsed.tags.iter().map(|t| t.id).collect();

    for (type_id, category_id) in &parsed.type_categories {
        if type_ids.contains(type_id) && category_ids.contains(category_id) {
            tx.execute(
                "INSERT OR IGNORE INTO record_type_categories (record_type_id, category_id) VALUES (?1, ?2)",
                params![type_id, category_id],
            )?;
        }
    }

    // Typed tags: relations listed explicitly and the legacy type id column.
    for (type_id, tag_id) in &parsed.type_tags {
        if type_ids.contains(type_id) && tag_ids.contains(tag_id) {
            tx.execute(
                "INSERT OR IGNORE INTO record_type_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                params![type_id, tag_id],
            )?;
        }
    }
    // The Android app migrates tags from old backups: a tag that used to belong
    // to one activity takes that activity's icon and color.
    for (tag_id, type_id) in &parsed.legacy_tag_types {
        if tag_ids.contains(tag_id) && type_ids.contains(type_id) {
            tx.execute(
                "INSERT OR IGNORE INTO record_type_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                params![type_id, tag_id],
            )?;
            if let Some(record_type) = parsed.record_types.iter().find(|t| t.id == *type_id) {
                tx.execute(
                    "UPDATE record_tags SET icon = ?1, color = ?2, icon_color_source = ?3 WHERE id = ?4",
                    params![record_type.icon, record_type.color, type_id, tag_id],
                )?;
            }
        }
    }

    for (type_id, tag_id) in &parsed.type_default_tags {
        if type_ids.contains(type_id) && tag_ids.contains(tag_id) {
            tx.execute(
                "INSERT OR IGNORE INTO record_type_default_tags (record_type_id, tag_id) VALUES (?1, ?2)",
                params![type_id, tag_id],
            )?;
        }
    }

    // Goals: explicit rows first, then goals migrated from old activity rows.
    let owner_exists = |owner_type: i64, owner_id: i64| -> bool {
        match owner_type {
            GOAL_OWNER_ACTIVITY => type_ids.contains(&owner_id),
            GOAL_OWNER_CATEGORY => category_ids.contains(&owner_id),
            GOAL_OWNER_TAG => tag_ids.contains(&owner_id),
            _ => false,
        }
    };
    for goal in &parsed.goals {
        let valid = owner_exists(goal.owner_type, goal.owner_id)
            && goal.value > 0
            && goal.days_of_week.contains('1');
        if !valid {
            report.skipped_goals += 1;
            continue;
        }
        if goal.id > 0 {
            tx.execute(
                "INSERT OR REPLACE INTO record_type_goals (id, owner_type, owner_id, range, type, subtype, value, days_of_week)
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
        } else {
            tx.execute(
                "INSERT INTO record_type_goals (owner_type, owner_id, range, type, subtype, value, days_of_week)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    goal.owner_type,
                    goal.owner_id,
                    goal.range,
                    goal.goal_type,
                    goal.subtype,
                    goal.value,
                    goal.days_of_week
                ],
            )?;
        }
        report.goals += 1;
    }
    for record_type in &parsed.record_types {
        for (range, seconds) in &record_type.legacy_goals {
            if *seconds <= 0 {
                continue;
            }
            tx.execute(
                "INSERT INTO record_type_goals (owner_type, owner_id, range, type, subtype, value, days_of_week)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '1111111')",
                params![
                    GOAL_OWNER_ACTIVITY,
                    record_type.id,
                    range,
                    GOAL_TYPE_DURATION,
                    GOAL_SUBTYPE_GOAL,
                    seconds
                ],
            )?;
            report.goals += 1;
        }
    }

    // Records.
    let mut record_ids: HashSet<i64> = HashSet::new();
    for record in &parsed.records {
        if record.id <= 0
            || !type_ids.contains(&record.type_id)
            || record.time_started < 0
            || record.time_ended <= record.time_started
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
        record_ids.insert(record.id);
        if let Some(tag_id) = record.legacy_tag_id {
            if tag_ids.contains(&tag_id) {
                tx.execute(
                    "INSERT OR IGNORE INTO record_to_record_tags (record_id, tag_id, numeric_value) VALUES (?1, ?2, NULL)",
                    params![record.id, tag_id],
                )?;
            }
        }
        report.records += 1;
    }
    for (record_id, tag_id, value) in &parsed.record_tags {
        if record_ids.contains(record_id) && tag_ids.contains(tag_id) {
            tx.execute(
                "INSERT OR REPLACE INTO record_to_record_tags (record_id, tag_id, numeric_value) VALUES (?1, ?2, ?3)",
                params![record_id, tag_id, value],
            )?;
        }
    }

    // Manual sort orders.
    let apply_manual_order = |table: &str, pref_key: &str, valid_ids: &[i64]| -> AppResult<()> {
        let Some((_, value)) = parsed.prefs.iter().find(|(key, _)| key == pref_key) else {
            return Ok(());
        };
        let order = parse_manual_order(value);
        if order.is_empty() {
            return Ok(());
        }
        let mut ids: Vec<i64> = valid_ids.to_vec();
        ids.sort_by_key(|id| (order.get(id).copied().unwrap_or(i64::MAX), *id));
        for (index, id) in ids.iter().enumerate() {
            tx.execute(
                &format!("UPDATE {table} SET sort_order = ?1 WHERE id = ?2"),
                params![index as i64, id],
            )?;
        }
        Ok(())
    };
    let all_type_ids: Vec<i64> = parsed.record_types.iter().map(|t| t.id).collect();
    let all_category_ids: Vec<i64> = parsed.categories.iter().map(|c| c.id).collect();
    let all_tag_ids: Vec<i64> = parsed.tags.iter().map(|t| t.id).collect();
    apply_manual_order("record_types", "cardOrderManual", &all_type_ids)?;
    apply_manual_order("categories", "categoryOrderManual", &all_category_ids)?;
    apply_manual_order("record_tags", "tagOrderManual", &all_tag_ids)?;

    // Settings.
    if restore_settings {
        let mut settings = Settings::default();
        let mut applied = 0i64;
        for (key, value) in &parsed.prefs {
            if apply_pref(&mut settings, key, value) {
                applied += 1;
            }
        }
        db::save_settings(&tx, &settings.sanitize())?;
        report.prefs_restored = applied;
    }

    db::set_meta_i64(&tx, db::META_POMODORO_STARTED, 0)?;
    db::set_meta_i64(&tx, db::META_POMODORO_PAUSED, 0)?;
    tx.commit()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip_through_palette_and_custom_values() {
        let (id, custom) = color_to_fields("#F53639");
        assert_eq!((id.as_str(), custom.as_str()), ("1", ""));
        assert_eq!(color_from_fields(&id, &custom), "#F53639");

        let (id, custom) = color_to_fields("#123456");
        assert_eq!(id, "0");
        assert_eq!(custom.parse::<i32>().unwrap(), 0xFF12_3456u32 as i32);
        assert_eq!(color_from_fields(&id, &custom), "#123456");
        // Signed decimal values written by Android restore to the same color.
        let signed = (0xFF12_3456u32 as i32).to_string();
        assert_eq!(color_from_fields("0", &signed), "#123456");
        assert_eq!(color_from_fields("4", ""), "#673AB7");
        assert_eq!(color_from_fields("99", ""), "#000000");
    }

    #[test]
    fn weekdays_convert_between_sunday_first_and_monday_first() {
        // Monday to Friday in this port is "1111100" (Mon..Sun).
        assert_eq!(days_to_android("1111100"), "0111110");
        assert_eq!(days_from_android("0111110"), "1111100");
        assert_eq!(days_to_android("1111111"), "1111111");
        // Sunday only.
        assert_eq!(days_to_android("0000001"), "1000000");
        assert_eq!(days_from_android("1000000"), "0000001");
        // Missing characters count as selected, matching Android.
        assert_eq!(days_from_android(""), "1111111");
        assert_eq!(days_from_android("0"), "1111110");
    }

    #[test]
    fn first_day_of_week_uses_java_calendar_numbers() {
        assert_eq!(first_day_to_android(1), 2); // Monday
        assert_eq!(first_day_to_android(6), 7); // Saturday
        assert_eq!(first_day_to_android(7), 1); // Sunday
        assert_eq!(first_day_from_android(1), Some(7));
        assert_eq!(first_day_from_android(2), Some(1));
        assert_eq!(first_day_from_android(7), Some(6));
        assert_eq!(first_day_from_android(0), None);
        assert_eq!(first_day_from_android(8), None);
    }

    #[test]
    fn icons_convert_between_formats() {
        assert_eq!(our_icon_to_android("book"), "ic_book_24px");
        assert_eq!(our_icon_to_android("headphones"), "ic_headset_24px");
        assert_eq!(our_icon_to_android("coffee"), "ic_local_cafe_24px");
        assert_eq!(our_icon_to_android("📚"), "📚");
        assert_eq!(our_icon_to_android(""), "");
        assert_eq!(android_icon_to_ours("ic_book_24px"), "book");
        assert_eq!(android_icon_to_ours("ic_headset_24px"), "headset");
        assert_eq!(android_icon_to_ours("ic_not_a_real_icon_24px"), "");
        assert_eq!(android_icon_to_ours("AB"), "AB");
        assert_eq!(android_icon_to_ours(""), "");
    }

    #[test]
    fn settings_round_trip_through_prefs() {
        let settings = Settings {
            dark_mode: "light".into(),
            use_24h: false,
            show_seconds: true,
            duration_format: "days".into(),
            first_day_of_week: 7,
            start_of_day_shift_mins: -90,
            show_repeat_button: false,
            repeat_button_mode: "before_last".into(),
            show_untracked_in_records: false,
            show_untracked_in_statistics: true,
            ignore_short_untracked_secs: 120,
            untracked_days_of_week: "1111100".into(),
            untracked_range_enabled: true,
            untracked_range_start_secs: 8 * 3600,
            untracked_range_end_secs: 17 * 3600,
            allow_multitasking: false,
            ignore_short_records_secs: 30,
            enable_pomodoro: false,
            show_goals_tab: true,
            cards_per_row: 3,
            type_order: "manual".into(),
            keep_statistics_range: true,
            chart_filter_type: "tag".into(),
            pomodoro: PomodoroSettings {
                focus_secs: 1200,
                break_secs: 240,
                long_break_secs: 600,
                periods_until_long_break: 3,
                auto_start_type_ids: vec![2, 5],
            },
            ..Settings::default()
        };
        let prefs = settings_to_prefs(&settings);
        let mut restored = Settings::default();
        for (key, value) in &prefs {
            assert!(
                apply_pref(&mut restored, key, value),
                "pref {key} not applied"
            );
        }
        assert_eq!(restored.sanitize(), settings.clone().sanitize());
        // Raw encodings Android expects.
        let lookup = |key: &str| prefs.iter().find(|(k, _)| *k == key).unwrap().1.clone();
        assert_eq!(lookup("darkMode2"), "2");
        assert_eq!(lookup("firstDayOfWeek"), "1");
        assert_eq!(lookup("startOfDayShift"), "-5400000");
        assert_eq!(lookup("untrackedDaysOfWeek"), "0111110");
        assert_eq!(lookup("untrackedRangeStart"), "28800000");
        assert_eq!(lookup("autostartPomodoroActivities"), "2,5");
        assert_eq!(lookup("numberOfCards"), "3");
        assert_eq!(lookup("cardOrder"), "2");
        assert_eq!(lookup("chartFilterType"), "2");
    }

    #[test]
    fn manual_order_entries_round_trip() {
        let value = manual_order_string(&[(4, 0), (2, 1), (9, 2)]);
        assert_eq!(value, "4_0,2_1,9_2");
        let parsed = parse_manual_order(&value);
        assert_eq!(parsed.get(&4), Some(&0));
        assert_eq!(parsed.get(&2), Some(&1));
        assert_eq!(parsed.get(&9), Some(&2));
    }
}
