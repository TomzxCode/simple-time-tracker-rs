use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::models::Settings;
use crate::timeutil::{
    add_days, add_months, date_from_ymd, date_start_ms, month_start, shifted_now_date, week_start,
};

#[derive(Debug, Clone, Deserialize)]
pub struct RangeParams {
    #[serde(default = "default_range")]
    pub range: String,
    #[serde(default)]
    pub position: i64,
    pub days: Option<i64>,
    /// Inclusive first date (YYYY-MM-DD) for custom ranges.
    pub from: Option<String>,
    /// Inclusive last date (YYYY-MM-DD) for custom ranges.
    pub to: Option<String>,
    pub tz: Option<String>,
    pub now: Option<i64>,
}

fn default_range() -> String {
    "day".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RangeSpec {
    Day,
    Week,
    Month,
    Year,
    All,
    Last(i64),
    Custom { from: NaiveDate, to: NaiveDate },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRange {
    pub spec: RangeSpec,
    pub position: i64,
    /// Start in epoch milliseconds. Zero when `all` is true.
    pub from: i64,
    /// End in epoch milliseconds (exclusive). Zero when `all` is true.
    pub to: i64,
}

impl ResolvedRange {
    pub fn is_all(&self) -> bool {
        matches!(self.spec, RangeSpec::All)
    }

    pub fn contains(&self, start: i64, end: i64) -> bool {
        if self.is_all() {
            return true;
        }
        start < self.to && end > self.from
    }
}

fn check_position(position: i64) -> AppResult<()> {
    if position.abs() > 100_000 {
        return Err(AppError::bad("position out of range"));
    }
    Ok(())
}

/// Computes the absolute range boundaries for a range selector value.
pub fn resolve_range(
    params: &RangeParams,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> AppResult<ResolvedRange> {
    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
    let position = params.position;
    check_position(position)?;

    let day_bounds = |date: NaiveDate| -> (i64, i64) {
        (
            date_start_ms(tz, date) + shift_ms,
            date_start_ms(tz, add_days(date, 1)) + shift_ms,
        )
    };

    let (spec, from, to) =
        match params.range.as_str() {
            "day" => {
                let date = add_days(today, position);
                let (from, to) = day_bounds(date);
                (RangeSpec::Day, from, to)
            }
            "week" => {
                let start = add_days(week_start(today, settings.first_day_of_week), position * 7);
                (
                    RangeSpec::Week,
                    date_start_ms(tz, start) + shift_ms,
                    date_start_ms(tz, add_days(start, 7)) + shift_ms,
                )
            }
            "month" => {
                let start = add_months(month_start(today), position)?;
                let next = add_months(start, 1)?;
                (
                    RangeSpec::Month,
                    date_start_ms(tz, start) + shift_ms,
                    date_start_ms(tz, next) + shift_ms,
                )
            }
            "year" => {
                let year = today
                    .year()
                    .checked_add(position as i32)
                    .ok_or_else(|| AppError::bad("year out of range"))?;
                let start = NaiveDate::from_ymd_opt(year, 1, 1)
                    .ok_or_else(|| AppError::bad("year out of range"))?;
                let next = NaiveDate::from_ymd_opt(year + 1, 1, 1)
                    .ok_or_else(|| AppError::bad("year out of range"))?;
                (
                    RangeSpec::Year,
                    date_start_ms(tz, start) + shift_ms,
                    date_start_ms(tz, next) + shift_ms,
                )
            }
            "all" => (RangeSpec::All, 0, 0),
            "last" => {
                let days = params.days.unwrap_or(10).clamp(1, 3660);
                let end_date = add_days(today, position * days);
                let start_date = add_days(end_date, -(days - 1));
                (
                    RangeSpec::Last(days),
                    date_start_ms(tz, start_date) + shift_ms,
                    date_start_ms(tz, add_days(end_date, 1)) + shift_ms,
                )
            }
            "custom" => {
                let from_date =
                    date_from_ymd(params.from.as_deref().ok_or_else(|| {
                        AppError::bad("custom range requires from and to dates")
                    })?)?;
                let to_date =
                    date_from_ymd(params.to.as_deref().ok_or_else(|| {
                        AppError::bad("custom range requires from and to dates")
                    })?)?;
                if to_date < from_date {
                    return Err(AppError::bad("custom range end date is before start date"));
                }
                (
                    RangeSpec::Custom {
                        from: from_date,
                        to: to_date,
                    },
                    date_start_ms(tz, from_date) + shift_ms,
                    date_start_ms(tz, add_days(to_date, 1)) + shift_ms,
                )
            }
            other => return Err(AppError::bad(format!("unknown range: {other}"))),
        };

    let position = if matches!(&spec, RangeSpec::All | RangeSpec::Custom { .. }) {
        0
    } else {
        position
    };
    Ok(ResolvedRange {
        spec,
        position,
        from,
        to,
    })
}

/// Range boundaries of the goal period (day, week, month, year, overall)
/// containing `now_ms`. Returns None for the session range.
pub fn goal_period_bounds(
    goal_range: i64,
    tz: Tz,
    now_ms: i64,
    settings: &Settings,
) -> Option<(i64, i64)> {
    let shift_ms = settings.start_of_day_shift_mins * 60_000;
    let today = shifted_now_date(tz, now_ms, settings.start_of_day_shift_mins);
    match goal_range {
        crate::models::GOAL_RANGE_DAILY => Some((
            date_start_ms(tz, today) + shift_ms,
            date_start_ms(tz, add_days(today, 1)) + shift_ms,
        )),
        crate::models::GOAL_RANGE_WEEKLY => {
            let start = week_start(today, settings.first_day_of_week);
            Some((
                date_start_ms(tz, start) + shift_ms,
                date_start_ms(tz, add_days(start, 7)) + shift_ms,
            ))
        }
        crate::models::GOAL_RANGE_MONTHLY => {
            let start = month_start(today);
            let next = add_months(start, 1).ok()?;
            Some((
                date_start_ms(tz, start) + shift_ms,
                date_start_ms(tz, next) + shift_ms,
            ))
        }
        crate::models::GOAL_RANGE_YEARLY => {
            let start = NaiveDate::from_ymd_opt(today.year(), 1, 1)?;
            let next = NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?;
            Some((
                date_start_ms(tz, start) + shift_ms,
                date_start_ms(tz, next) + shift_ms,
            ))
        }
        crate::models::GOAL_RANGE_OVERALL => Some((i64::MIN / 4, i64::MAX / 4)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn params(range: &str) -> RangeParams {
        RangeParams {
            range: range.to_string(),
            position: 0,
            days: None,
            from: None,
            to: None,
            tz: None,
            now: None,
        }
    }

    fn utc(y: i32, m: u32, d: u32, h: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis()
    }

    #[test]
    fn day_range_uses_local_midnight() {
        let tz: Tz = "America/Toronto".parse().unwrap();
        let settings = Settings::default();
        // 2026-01-15 03:00 UTC is still 2026-01-14 22:00 in Toronto.
        let now = utc(2026, 1, 15, 3);
        let resolved = resolve_range(&params("day"), tz, now, &settings).unwrap();
        assert_eq!(resolved.from, utc(2026, 1, 14, 5));
        assert_eq!(resolved.to, utc(2026, 1, 15, 5));
    }

    #[test]
    fn week_range_respects_first_day_of_week() {
        let tz = Tz::UTC;
        let now = utc(2026, 12, 31, 12); // Thursday
        let mut settings = Settings::default();
        let monday = resolve_range(&params("week"), tz, now, &settings).unwrap();
        assert_eq!(monday.from, utc(2026, 12, 28, 0));
        assert_eq!(monday.to, utc(2027, 1, 4, 0));
        settings.first_day_of_week = 7;
        let sunday = resolve_range(&params("week"), tz, now, &settings).unwrap();
        assert_eq!(sunday.from, utc(2026, 12, 27, 0));
        assert_eq!(sunday.to, utc(2027, 1, 3, 0));
    }

    #[test]
    fn month_and_year_ranges_handle_year_boundaries() {
        let tz = Tz::UTC;
        let settings = Settings::default();
        let now = utc(2026, 12, 31, 12);
        let month = resolve_range(&params("month"), tz, now, &settings).unwrap();
        assert_eq!(month.from, utc(2026, 12, 1, 0));
        assert_eq!(month.to, utc(2027, 1, 1, 0));
        let year = resolve_range(&params("year"), tz, now, &settings).unwrap();
        assert_eq!(year.from, utc(2026, 1, 1, 0));
        assert_eq!(year.to, utc(2027, 1, 1, 0));
    }

    #[test]
    fn previous_position_shifts_backwards() {
        let tz = Tz::UTC;
        let settings = Settings::default();
        let now = utc(2026, 3, 15, 12);
        let mut p = params("day");
        p.position = -2;
        let resolved = resolve_range(&p, tz, now, &settings).unwrap();
        assert_eq!(resolved.from, utc(2026, 3, 13, 0));
        assert_eq!(resolved.to, utc(2026, 3, 14, 0));
    }

    #[test]
    fn last_days_range_ends_today() {
        let tz = Tz::UTC;
        let settings = Settings::default();
        let now = utc(2026, 3, 15, 12);
        let mut p = params("last");
        p.days = Some(10);
        let resolved = resolve_range(&p, tz, now, &settings).unwrap();
        assert_eq!(resolved.from, utc(2026, 3, 6, 0));
        assert_eq!(resolved.to, utc(2026, 3, 16, 0));
    }

    #[test]
    fn start_of_day_shift_moves_boundaries() {
        let tz = Tz::UTC;
        let mut settings = Settings::default();
        settings.start_of_day_shift_mins = 120;
        // 01:00 belongs to the previous logical day when the day starts at 02:00.
        let now = utc(2026, 3, 15, 1);
        let resolved = resolve_range(&params("day"), tz, now, &settings).unwrap();
        assert_eq!(resolved.from, utc(2026, 3, 14, 2));
        assert_eq!(resolved.to, utc(2026, 3, 15, 2));
    }

    #[test]
    fn custom_range_validates_order() {
        let tz = Tz::UTC;
        let settings = Settings::default();
        let now = utc(2026, 3, 15, 12);
        let mut p = params("custom");
        p.from = Some("2026-03-10".into());
        p.to = Some("2026-03-09".into());
        assert!(resolve_range(&p, tz, now, &settings).is_err());
        p.to = Some("2026-03-10".into());
        let resolved = resolve_range(&p, tz, now, &settings).unwrap();
        assert_eq!(resolved.from, utc(2026, 3, 10, 0));
        assert_eq!(resolved.to, utc(2026, 3, 11, 0));
    }
}
