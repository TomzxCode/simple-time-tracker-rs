use std::collections::{HashMap, HashSet};

use chrono_tz::Tz;
use rusqlite::Connection;
use serde::Serialize;

use crate::db;
use crate::error::AppResult;
use crate::models::*;
use crate::ranges::goal_period_bounds;
use crate::timeutil::{floor_sec, shifted_day_bounds, shifted_now_date, weekday_index};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub duration_ms: i64,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GoalProgress {
    pub goal: Goal,
    pub owner_name: String,
    pub owner_color: String,
    pub owner_icon: String,
    pub period_from: i64,
    pub period_to: i64,
    /// Seconds for duration goals, record count for count goals.
    pub current: i64,
    pub current_ms: i64,
    pub target: i64,
    pub reached: bool,
    pub is_limit: bool,
    /// 0..1 progress ratio towards the target (limits can exceed 1).
    pub ratio: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TodayProgress {
    pub duration_secs: i64,
    pub count: i64,
}

fn overlap(start: i64, end: i64, from: i64, to: i64) -> i64 {
    let s = start.max(from);
    let e = end.min(to);
    (e - s).max(0)
}

/// Progress of a single goal owner (activity, category or tag) within [from, to).
pub fn owner_progress(
    conn: &Connection,
    owner_type: i64,
    owner_id: i64,
    from: i64,
    to: i64,
    now_ms: i64,
) -> AppResult<Progress> {
    let now = floor_sec(now_ms);
    let records = db::list_records_overlapping(conn, from, to)?;
    let running = db::list_running(conn)?;
    let category_type_ids: HashSet<i64> = match owner_type {
        GOAL_OWNER_CATEGORY => {
            let mut stmt = conn.prepare(
                "SELECT record_type_id FROM record_type_categories WHERE category_id = ?1",
            )?;
            let rows = stmt.query_map([owner_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
        _ => HashSet::new(),
    };

    let matches = |type_id: i64, tags: &[TagValue]| -> bool {
        match owner_type {
            GOAL_OWNER_ACTIVITY => type_id == owner_id,
            GOAL_OWNER_CATEGORY => category_type_ids.contains(&type_id),
            GOAL_OWNER_TAG => tags.iter().any(|t| t.tag_id == owner_id),
            _ => false,
        }
    };

    let mut progress = Progress::default();
    for record in &records {
        if !matches(record.type_id, &record.tags) {
            continue;
        }
        let ms = overlap(record.time_started, record.time_ended, from, to);
        if ms > 0 {
            progress.duration_ms += ms;
            progress.count += 1;
        }
    }
    for record in &running {
        if !matches(record.type_id, &record.tags) {
            continue;
        }
        let ms = overlap(record.time_started, now, from, to);
        if ms > 0 {
            progress.duration_ms += ms;
            progress.count += 1;
        }
    }
    Ok(progress)
}

/// Progress per activity for the logical day containing `now_ms`.
pub fn today_progress(
    conn: &Connection,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<HashMap<i64, TodayProgress>> {
    let (from, to) = shifted_day_bounds(tz, now_ms, settings.start_of_day_shift_mins, 0);
    let now = floor_sec(now_ms);
    let mut result: HashMap<i64, TodayProgress> = HashMap::new();
    for record in db::list_records_overlapping(conn, from, to)? {
        let ms = overlap(record.time_started, record.time_ended, from, to);
        if ms > 0 {
            let entry = result.entry(record.type_id).or_default();
            entry.duration_secs += ms / 1000;
            entry.count += 1;
        }
    }
    for record in db::list_running(conn)? {
        let ms = overlap(record.time_started, now, from, to);
        if ms > 0 {
            let entry = result.entry(record.type_id).or_default();
            entry.duration_secs += ms / 1000;
            entry.count += 1;
        }
    }
    Ok(result)
}

/// Lists active goals with their current progress.
pub fn list_goals_view(
    conn: &Connection,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<Vec<GoalProgress>> {
    let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
    let weekday = weekday_index(today);
    let types = db::list_record_types(conn, true)?;
    let categories = db::list_categories(conn)?;
    let tags = db::list_tags(conn, true)?;
    let mut result = Vec::new();

    for goal in db::list_goals(conn)? {
        let Some((from, to)) = goal_period_bounds(goal.range, tz, now_ms, settings) else {
            continue;
        };
        if goal.days_of_week.as_bytes().get(weekday).copied() != Some(b'1') {
            continue;
        }
        let owner = match goal.owner_type {
            GOAL_OWNER_ACTIVITY => types.iter().find(|t| t.id == goal.owner_id).map(|t| {
                if t.archived {
                    None
                } else {
                    Some((t.name.clone(), t.color.clone(), t.icon.clone()))
                }
            }),
            GOAL_OWNER_CATEGORY => categories
                .iter()
                .find(|c| c.id == goal.owner_id)
                .map(|c| Some((c.name.clone(), c.color.clone(), String::new()))),
            GOAL_OWNER_TAG => tags.iter().find(|t| t.id == goal.owner_id).map(|t| {
                if t.archived {
                    None
                } else {
                    let source = types.iter().find(|ty| ty.id == t.icon_color_source);
                    let color = source
                        .map(|ty| ty.color.clone())
                        .unwrap_or_else(|| t.color.clone());
                    let icon = source
                        .map(|ty| ty.icon.clone())
                        .unwrap_or_else(|| t.icon.clone());
                    Some((t.name.clone(), color, icon))
                }
            }),
            _ => None,
        };
        let Some(Some((owner_name, owner_color, owner_icon))) = owner else {
            continue;
        };

        let progress = owner_progress(conn, goal.owner_type, goal.owner_id, from, to, now_ms)?;
        let current = if goal.goal_type == GOAL_TYPE_DURATION {
            progress.duration_ms / 1000
        } else {
            progress.count
        };
        let reached = current >= goal.value;
        let ratio = if goal.value > 0 {
            current as f64 / goal.value as f64
        } else {
            0.0
        };
        result.push(GoalProgress {
            goal: goal.clone(),
            owner_name,
            owner_color,
            owner_icon,
            period_from: from,
            period_to: to,
            current,
            current_ms: progress.duration_ms,
            target: goal.value,
            reached,
            is_limit: goal.subtype == GOAL_SUBTYPE_LIMIT,
            ratio,
        });
    }
    // Goals already reached come first, limits that were hit are shown last.
    result.sort_by(|a, b| {
        let key = |g: &GoalProgress| -> i64 {
            if g.is_limit {
                if g.reached {
                    2
                } else {
                    1
                }
            } else if g.reached {
                0
            } else {
                1
            }
        };
        key(a).cmp(&key(b)).then(a.goal.id.cmp(&b.goal.id))
    });
    Ok(result)
}
