use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;

use crate::error::{AppError, AppResult};

/// Parses an IANA time zone name. Missing values default to UTC.
pub fn parse_tz(name: Option<&str>) -> AppResult<Tz> {
    match name {
        None | Some("") => Ok(Tz::UTC),
        Some(value) => value
            .parse::<Tz>()
            .map_err(|_| AppError::bad(format!("unknown time zone: {value}"))),
    }
}

pub fn floor_sec(ms: i64) -> i64 {
    ms - ms.rem_euclid(1000)
}

/// Converts a local wall-clock time to epoch milliseconds.
pub fn local_to_ms(tz: Tz, naive: NaiveDateTime) -> i64 {
    match tz.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => dt.timestamp_millis(),
        chrono::LocalResult::Ambiguous(first, _) => first.timestamp_millis(),
        // A wall-clock time inside a DST gap does not exist locally. Approximate
        // it with the offset in effect at that wall time.
        chrono::LocalResult::None => {
            let approx = tz.from_utc_datetime(&naive);
            let offset = chrono::Offset::fix(approx.offset());
            (naive - offset).and_utc().timestamp_millis()
        }
    }
}

pub fn date_start_ms(tz: Tz, date: NaiveDate) -> i64 {
    local_to_ms(tz, date.and_hms_opt(0, 0, 0).expect("valid midnight"))
}

pub fn date_from_ymd(value: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| AppError::bad(format!("invalid date, expected YYYY-MM-DD: {value}")))
}

pub fn ms_to_date(tz: Tz, ms: i64) -> NaiveDate {
    tz.timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| tz.timestamp_millis_opt(0).unwrap().date_naive())
}

pub fn ms_to_local(tz: Tz, ms: i64) -> NaiveDateTime {
    tz.timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.naive_local())
        .unwrap_or_default()
}

/// Weekday index with Monday = 0 and Sunday = 6.
pub fn weekday_index(date: NaiveDate) -> usize {
    date.weekday().num_days_from_monday() as usize
}

pub fn first_day_index(first_day_of_week: u8) -> u32 {
    // ISO weekday 1..=7 (Monday..Sunday) to Monday-based index 0..=6.
    (first_day_of_week.clamp(1, 7) - 1) as u32
}

/// Returns the first date of the week containing `date`.
pub fn week_start(date: NaiveDate, first_day_of_week: u8) -> NaiveDate {
    let offset = (weekday_index(date) as u32 + 7 - first_day_index(first_day_of_week)) % 7;
    date.checked_sub_days(Days::new(offset as u64))
        .unwrap_or(date)
}

pub fn add_days(date: NaiveDate, days: i64) -> NaiveDate {
    if days >= 0 {
        date.checked_add_days(Days::new(days as u64))
            .unwrap_or(date)
    } else {
        date.checked_sub_days(Days::new((-days) as u64))
            .unwrap_or(date)
    }
}

pub fn add_months(date: NaiveDate, months: i64) -> AppResult<NaiveDate> {
    let result = if months >= 0 {
        date.checked_add_months(Months::new(months as u32))
    } else {
        date.checked_sub_months(Months::new((-months) as u32))
    };
    result.ok_or_else(|| AppError::bad("date out of range"))
}

pub fn month_start(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).unwrap_or(date)
}

/// Start of the logical day that contains `now_ms`, honoring a shift in minutes.
/// A positive shift moves the start of the day forward (a day starts earlier in
/// real time only with a negative shift), matching the Android app: the shift is
/// subtracted from timestamps before mapping to a date.
pub fn shifted_now_date(tz: Tz, now_ms: i64, start_of_day_shift_mins: i64) -> NaiveDate {
    ms_to_date(tz, now_ms - start_of_day_shift_mins * 60_000)
}

/// Logical day boundaries [start, end) in milliseconds for the day containing `now_ms`.
pub fn shifted_day_bounds(
    tz: Tz,
    now_ms: i64,
    start_of_day_shift_mins: i64,
    position: i64,
) -> (i64, i64) {
    let shift_ms = start_of_day_shift_mins * 60_000;
    let date = add_days(
        shifted_now_date(tz, now_ms, start_of_day_shift_mins),
        position,
    );
    let from = date_start_ms(tz, date) + shift_ms;
    let to = date_start_ms(tz, add_days(date, 1)) + shift_ms;
    (from, to)
}

/// Milliseconds from local midnight for a timestamp, used by untracked time windows.
pub fn ms_of_day(tz: Tz, ms: i64) -> i64 {
    let local = ms_to_local(tz, ms);
    (local.num_seconds_from_midnight() as i64) * 1000
        + (local.nanosecond() as i64 % 1_000_000_000) / 1_000_000
}

pub fn format_csv_datetime(ms: i64, tz: Tz, utc: bool) -> String {
    if utc {
        chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
            .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_default()
    } else {
        tz.timestamp_millis_opt(ms)
            .single()
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    }
}

/// Parses the date formats the Android app writes to CSV exports.
pub fn parse_csv_datetime(value: &str, tz: Tz) -> Option<i64> {
    let value = value.trim();
    const FORMATS: [&str; 6] = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%Y/%m/%d %H:%M:%S",
        "%m/%d/%Y %H:%M:%S",
        "%d.%m.%Y %H:%M:%S",
    ];
    for format in FORMATS {
        if let Ok(naive) = NaiveDateTime::parse_from_str(value, format) {
            return Some(local_to_ms(tz, naive));
        }
        if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
            return Some(date_start_ms(tz, date));
        }
    }
    if let Ok(ms) = value.parse::<i64>() {
        return Some(ms);
    }
    None
}

/// Normalizes a timestamp to the start of its local day.
pub fn date_start_from_ms(tz: Tz, ms: i64) -> i64 {
    date_start_ms(tz, ms_to_date(tz, ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn week_start_respects_first_day() {
        // 2026-12-31 is a Thursday.
        let date = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        assert_eq!(
            week_start(date, 1),
            NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()
        );
        assert_eq!(
            week_start(date, 7),
            NaiveDate::from_ymd_opt(2026, 12, 27).unwrap()
        );
    }

    #[test]
    fn local_midnight_round_trips() {
        let tz: Tz = "America/Toronto".parse().unwrap();
        let date = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
        let ms = date_start_ms(tz, date);
        assert_eq!(ms_to_date(tz, ms), date);
        assert_eq!(
            ms_to_date(tz, ms - 1),
            NaiveDate::from_ymd_opt(2026, 6, 30).unwrap()
        );
    }

    #[test]
    fn dst_day_bounds_are_23_hours() {
        let tz: Tz = "America/Toronto".parse().unwrap();
        // 2026-03-08 is the spring forward date in Toronto.
        let start = date_start_ms(tz, NaiveDate::from_ymd_opt(2026, 3, 8).unwrap());
        let end = date_start_ms(tz, NaiveDate::from_ymd_opt(2026, 3, 9).unwrap());
        assert_eq!((end - start) / 3_600_000, 23);
    }
}
