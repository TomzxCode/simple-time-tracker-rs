use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::db;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::ranges::ResolvedRange;
use crate::records::untracked_ranges;
use crate::timeutil::{
    add_days, add_months, date_start_ms, floor_sec, month_start, ms_to_date, shifted_now_date,
    week_start,
};

#[derive(Debug, Clone)]
struct Entry {
    type_id: i64,
    start: i64,
    end: i64,
    tag_ids: Vec<i64>,
    running: bool,
}

fn overlap(start: i64, end: i64, from: i64, to: i64) -> i64 {
    (end.min(to) - start.max(from)).max(0)
}

impl Entry {
    fn duration_in(&self, range: &ResolvedRange) -> i64 {
        if range.is_all() {
            (self.end - self.start).max(0)
        } else {
            overlap(self.start, self.end, range.from, range.to)
        }
    }
}

/// Loads tracked and running records, plus untracked gaps when requested, as
/// time entries ready for statistics.
fn build_entries(
    conn: &Connection,
    tz: Tz,
    range: &ResolvedRange,
    now_ms: i64,
    settings: &Settings,
    include_untracked: bool,
) -> AppResult<Vec<Entry>> {
    let now = floor_sec(now_ms);
    let records = if range.is_all() {
        db::list_all_records(conn)?
    } else {
        db::list_records_overlapping(conn, range.from, range.to)?
    };
    let mut entries: Vec<Entry> = records
        .into_iter()
        .map(|r| Entry {
            type_id: r.type_id,
            start: r.time_started,
            end: r.time_ended,
            tag_ids: r.tags.iter().map(|t| t.tag_id).collect(),
            running: false,
        })
        .collect();

    for running in db::list_running(conn)? {
        let in_range = range.is_all() || (running.time_started < range.to && now > range.from);
        if in_range && now > running.time_started {
            entries.push(Entry {
                type_id: running.type_id,
                start: running.time_started,
                end: now,
                tag_ids: running.tags.iter().map(|t| t.tag_id).collect(),
                running: true,
            });
        }
    }

    if include_untracked {
        let busy: Vec<(i64, i64)> = entries.iter().map(|e| (e.start, e.end)).collect();
        let gaps = untracked_ranges(
            conn,
            tz,
            now_ms,
            settings,
            if range.is_all() {
                None
            } else {
                Some((range.from, range.to))
            },
            &busy,
        )?;
        for (start, end) in gaps {
            entries.push(Entry {
                type_id: UNTRACKED_ITEM_ID,
                start,
                end,
                tag_ids: Vec::new(),
                running: false,
            });
        }
    }
    Ok(entries)
}

// ---------------------------------------------------------------------------
// Statistics main screen
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StatsItem {
    pub id: i64,
    pub duration_ms: i64,
    pub count: i64,
    pub running_count: i64,
    pub share: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsResponse {
    pub filter: String,
    pub from: i64,
    pub to: i64,
    pub is_all: bool,
    pub items: Vec<StatsItem>,
    /// Sum of tracked items, excluding untracked time.
    pub total_duration_ms: i64,
    pub untracked_duration_ms: i64,
    pub all_filtered_out: bool,
}

#[derive(Default, Clone)]
struct Accumulator {
    duration_ms: i64,
    count: i64,
    running_count: i64,
}

fn category_map(conn: &Connection) -> AppResult<HashMap<i64, Vec<i64>>> {
    let mut stmt =
        conn.prepare("SELECT record_type_id, category_id FROM record_type_categories")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        let (type_id, category_id) = row?;
        map.entry(type_id).or_default().push(category_id);
    }
    Ok(map)
}

/// Group keys an entry contributes to under the chart filter type.
fn group_keys(entry: &Entry, filter: &str, type_categories: &HashMap<i64, Vec<i64>>) -> Vec<i64> {
    let untracked = entry.type_id == UNTRACKED_ITEM_ID;
    match filter {
        "activity" => vec![entry.type_id],
        "category" => {
            if untracked {
                vec![UNTRACKED_ITEM_ID]
            } else {
                match type_categories.get(&entry.type_id) {
                    Some(categories) if !categories.is_empty() => categories.clone(),
                    _ => vec![UNCATEGORIZED_ITEM_ID],
                }
            }
        }
        "tag" => {
            if untracked {
                vec![UNTRACKED_ITEM_ID]
            } else if entry.tag_ids.is_empty() {
                vec![UNCATEGORIZED_ITEM_ID]
            } else {
                entry.tag_ids.clone()
            }
        }
        _ => Vec::new(),
    }
}

fn validate_filter(filter: &str) -> AppResult<()> {
    match filter {
        "activity" | "category" | "tag" => Ok(()),
        other => Err(AppError::bad(format!("unknown statistics filter: {other}"))),
    }
}

/// Ids that exist as chart choices for the filter, used to detect when a
/// filter hides every choice.
fn choice_ids(conn: &Connection, filter: &str) -> AppResult<Vec<i64>> {
    match filter {
        "activity" => Ok(db::list_record_types(conn, false)?
            .into_iter()
            .map(|t| t.id)
            .collect()),
        "category" => Ok(db::list_categories(conn)?
            .into_iter()
            .map(|c| c.id)
            .collect()),
        "tag" => Ok(db::list_tags(conn, false)?
            .into_iter()
            .map(|t| t.id)
            .collect()),
        _ => Ok(Vec::new()),
    }
}

pub fn compute_stats(
    conn: &Connection,
    tz: Tz,
    range: &ResolvedRange,
    filter: &str,
    exclude: &[i64],
    now_ms: i64,
    settings: &Settings,
) -> AppResult<StatsResponse> {
    validate_filter(filter)?;
    let include_untracked = settings.show_untracked_in_statistics;
    let entries = build_entries(conn, tz, range, now_ms, settings, include_untracked)?;
    let type_categories = category_map(conn)?;

    let mut grouped: HashMap<i64, Accumulator> = HashMap::new();
    for entry in &entries {
        let duration = entry.duration_in(range);
        if duration <= 0 {
            continue;
        }
        for key in group_keys(entry, filter, &type_categories) {
            let acc = grouped.entry(key).or_default();
            acc.duration_ms += duration;
            acc.count += 1;
            if entry.running {
                acc.running_count += 1;
            }
        }
    }

    let untracked_duration_ms = grouped
        .get(&UNTRACKED_ITEM_ID)
        .map(|a| a.duration_ms)
        .unwrap_or(0);
    let grand_total: i64 = grouped.values().map(|a| a.duration_ms).sum::<i64>().max(0);

    let mut items: Vec<StatsItem> = grouped
        .into_iter()
        .filter(|(id, acc)| acc.duration_ms > 0 && !exclude.contains(id))
        .map(|(id, acc)| StatsItem {
            id,
            duration_ms: acc.duration_ms,
            count: acc.count,
            running_count: acc.running_count,
            share: if grand_total > 0 {
                acc.duration_ms as f64 / grand_total as f64
            } else {
                0.0
            },
        })
        .collect();
    items.sort_by(|a, b| {
        b.duration_ms
            .cmp(&a.duration_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    let total_duration_ms = items
        .iter()
        .filter(|i| i.id != UNTRACKED_ITEM_ID)
        .map(|i| i.duration_ms)
        .sum();

    let existing = choice_ids(conn, filter)?;
    let all_filtered_out = !exclude.is_empty()
        && existing.iter().all(|id| exclude.contains(id))
        && (exclude.contains(&UNTRACKED_ITEM_ID) || !include_untracked);

    Ok(StatsResponse {
        filter: filter.to_string(),
        from: range.from,
        to: range.to,
        is_all: range.is_all(),
        items,
        total_duration_ms,
        untracked_duration_ms,
        all_filtered_out,
    })
}

// ---------------------------------------------------------------------------
// Statistics detail screen
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct DetailQuery {
    #[serde(default)]
    pub filter: String,
    pub id: Option<i64>,
    #[serde(default)]
    pub period: Option<String>,
    pub length: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DetailBucket {
    pub from: i64,
    pub to: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetailResponse {
    pub filter: String,
    pub id: i64,
    pub from: i64,
    pub to: i64,
    pub is_all: bool,
    pub period: String,
    pub length: i64,
    pub buckets: Vec<DetailBucket>,
    pub total_duration_ms: i64,
    pub total_count: i64,
    pub average_per_bucket_ms: i64,
    pub average_non_empty_ms: i64,
    pub non_empty_buckets: i64,
    pub shortest_ms: Option<i64>,
    pub average_record_ms: Option<i64>,
    pub longest_ms: Option<i64>,
    pub first_record_ms: Option<i64>,
    pub last_record_ms: Option<i64>,
    pub streak_longest_days: i64,
    pub streak_current_days: i64,
    pub days_tracked: i64,
}

fn period_start(date: NaiveDate, period: &str, first_day_of_week: u8) -> NaiveDate {
    match period {
        "week" => week_start(date, first_day_of_week),
        "month" => month_start(date),
        "year" => NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap_or(date),
        _ => date,
    }
}

fn next_period(start: NaiveDate, period: &str) -> AppResult<NaiveDate> {
    match period {
        "week" => Ok(add_days(start, 7)),
        "month" => add_months(start, 1),
        "year" => NaiveDate::from_ymd_opt(start.year() + 1, 1, 1)
            .ok_or_else(|| AppError::bad("date out of range")),
        _ => Ok(add_days(start, 1)),
    }
}

fn prev_period(start: NaiveDate, period: &str) -> AppResult<NaiveDate> {
    match period {
        "week" => Ok(add_days(start, -7)),
        "month" => add_months(start, -1),
        "year" => NaiveDate::from_ymd_opt(start.year() - 1, 1, 1)
            .ok_or_else(|| AppError::bad("date out of range")),
        _ => Ok(add_days(start, -1)),
    }
}

/// Builds the chart buckets of the detail screen.
pub fn build_buckets(
    range: &ResolvedRange,
    period: &str,
    length: i64,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<Vec<(i64, i64)>> {
    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let fdw = settings.first_day_of_week;
    let mut buckets: Vec<(i64, i64)> = Vec::new();
    const MAX_BUCKETS: usize = 400;

    if range.is_all() {
        let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
        let mut start = period_start(today, period, fdw);
        let count = length.clamp(1, MAX_BUCKETS as i64);
        for _ in 0..(count - 1) {
            start = prev_period(start, period)?;
        }
        for _ in 0..count {
            let next = next_period(start, period)?;
            buckets.push((
                date_start_ms(tz, start) + shift_ms,
                date_start_ms(tz, next) + shift_ms,
            ));
            start = next;
        }
    } else {
        let start_date = ms_to_date(tz, range.from - shift_ms);
        let mut start = period_start(start_date, period, fdw);
        while date_start_ms(tz, start) + shift_ms < range.to && buckets.len() < MAX_BUCKETS {
            let next = next_period(start, period)?;
            let natural_from = date_start_ms(tz, start) + shift_ms;
            let natural_to = date_start_ms(tz, next) + shift_ms;
            if natural_to > range.from {
                buckets.push((natural_from.max(range.from), natural_to.min(range.to)));
            }
            start = next;
        }
    }
    Ok(buckets)
}

fn entry_matches(
    entry: &Entry,
    filter: &str,
    id: i64,
    type_categories: &HashMap<i64, Vec<i64>>,
) -> bool {
    let untracked = entry.type_id == UNTRACKED_ITEM_ID;
    if id == UNTRACKED_ITEM_ID {
        return untracked;
    }
    if untracked {
        return false;
    }
    match filter {
        "activity" => entry.type_id == id,
        "category" => {
            let categories = type_categories.get(&entry.type_id);
            if id == UNCATEGORIZED_ITEM_ID {
                categories.map(|c| c.is_empty()).unwrap_or(true)
            } else {
                categories.map(|c| c.contains(&id)).unwrap_or(false)
            }
        }
        "tag" => {
            if id == UNCATEGORIZED_ITEM_ID {
                entry.tag_ids.is_empty()
            } else {
                entry.tag_ids.contains(&id)
            }
        }
        _ => false,
    }
}

pub fn compute_detail(
    conn: &Connection,
    tz: Tz,
    range: &ResolvedRange,
    query: &DetailQuery,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<DetailResponse> {
    validate_filter(&query.filter)?;
    let id = query
        .id
        .ok_or_else(|| AppError::bad("statistics detail requires an id"))?;
    let period = match query.period.as_deref() {
        None | Some("") | Some("auto") => match range.spec {
            crate::ranges::RangeSpec::Year => "month",
            _ => "day",
        }
        .to_string(),
        Some(p @ ("day" | "week" | "month" | "year")) => p.to_string(),
        Some(other) => return Err(AppError::bad(format!("unknown chart period: {other}"))),
    };
    let length = match query.length {
        None => 10,
        Some(n) if n > 0 => n,
        Some(_) => return Err(AppError::bad("chart length must be positive")),
    };

    let include_untracked = id == UNTRACKED_ITEM_ID && settings.show_untracked_in_statistics;
    let all_entries = build_entries(conn, tz, range, now_ms, settings, include_untracked)?;
    let type_categories = category_map(conn)?;
    let matched: Vec<&Entry> = all_entries
        .iter()
        .filter(|e| entry_matches(e, &query.filter, id, &type_categories))
        .filter(|e| e.duration_in(range) > 0)
        .collect();

    let bucket_bounds = build_buckets(range, &period, length, tz, now_ms, settings)?;
    let buckets: Vec<DetailBucket> = bucket_bounds
        .iter()
        .map(|&(from, to)| {
            let duration_ms: i64 = matched
                .iter()
                .map(|e| overlap(e.start, e.end, from, to))
                .sum();
            DetailBucket {
                from,
                to,
                duration_ms,
            }
        })
        .collect();

    let total_duration_ms: i64 = matched.iter().map(|e| e.duration_in(range)).sum();
    let total_count = matched.len() as i64;
    let non_empty_buckets = buckets.iter().filter(|b| b.duration_ms > 0).count() as i64;
    let bucket_count = buckets.len() as i64;
    let average_per_bucket_ms = if bucket_count > 0 {
        total_duration_ms / bucket_count
    } else {
        0
    };
    let average_non_empty_ms = if non_empty_buckets > 0 {
        total_duration_ms / non_empty_buckets
    } else {
        0
    };

    // Record length statistics use the duration inside the selected range.
    let lengths: Vec<i64> = matched.iter().map(|e| e.duration_in(range)).collect();
    let shortest_ms = lengths.iter().min().copied();
    let longest_ms = lengths.iter().max().copied();
    let average_record_ms = if total_count > 0 {
        Some(total_duration_ms / total_count)
    } else {
        None
    };
    let first_record_ms = matched
        .iter()
        .map(|e| {
            if range.is_all() {
                e.start
            } else {
                e.start.max(range.from)
            }
        })
        .min();
    let last_record_ms = matched
        .iter()
        .map(|e| {
            if range.is_all() {
                e.end
            } else {
                e.end.min(range.to)
            }
        })
        .max();

    // Daily distribution for streaks, using logical days.
    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
    let (window_start, window_end) = if range.is_all() {
        match matched.iter().map(|e| e.start).min() {
            Some(first) => (ms_to_date(tz, first - shift_ms), today),
            None => (today, today),
        }
    } else {
        (
            ms_to_date(tz, range.from - shift_ms),
            ms_to_date(tz, range.to - 1 - shift_ms),
        )
    };
    let mut daily: BTreeMap<NaiveDate, i64> = BTreeMap::new();
    if !matched.is_empty() && window_end >= window_start {
        for entry in &matched {
            let start = if range.is_all() {
                entry.start
            } else {
                entry.start.max(range.from)
            };
            let end = if range.is_all() {
                entry.end
            } else {
                entry.end.min(range.to)
            };
            if end <= start {
                continue;
            }
            let mut date = ms_to_date(tz, start - shift_ms).max(window_start);
            loop {
                if date > window_end {
                    break;
                }
                let day_from = date_start_ms(tz, date) + shift_ms;
                let day_to = date_start_ms(tz, add_days(date, 1)) + shift_ms;
                let ms = overlap(start, end, day_from, day_to);
                if ms > 0 {
                    *daily.entry(date).or_insert(0) += ms;
                }
                if day_to >= end {
                    break;
                }
                date = add_days(date, 1);
            }
        }
    }
    let days_tracked = daily.len() as i64;
    let mut longest = 0i64;
    let mut run = 0i64;
    let mut date = window_start;
    while date <= window_end {
        if daily.get(&date).copied().unwrap_or(0) > 0 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
        date = add_days(date, 1);
    }
    // The current streak ends at the end of the selected range. When the range
    // includes today, a day that has not been tracked yet does not break it.
    let range_includes_today = range.is_all() || (range.from <= now_ms && now_ms < range.to);
    let mut anchor = if range_includes_today {
        if daily.get(&today).copied().unwrap_or(0) > 0 {
            today
        } else {
            add_days(today, -1)
        }
    } else {
        window_end
    };
    let mut current = 0i64;
    while anchor >= window_start && daily.get(&anchor).copied().unwrap_or(0) > 0 {
        current += 1;
        anchor = add_days(anchor, -1);
    }

    Ok(DetailResponse {
        filter: query.filter.clone(),
        id,
        from: range.from,
        to: range.to,
        is_all: range.is_all(),
        period,
        length,
        buckets,
        total_duration_ms,
        total_count,
        average_per_bucket_ms,
        average_non_empty_ms,
        non_empty_buckets,
        shortest_ms,
        average_record_ms,
        longest_ms,
        first_record_ms,
        last_record_ms,
        streak_longest_days: longest,
        streak_current_days: current,
        days_tracked,
    })
}
