use rusqlite::Connection;
use serde::Serialize;

use crate::db;
use crate::error::AppResult;
use crate::models::PomodoroSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CycleType {
    Focus,
    Break,
    LongBreak,
}

impl CycleType {
    pub fn as_str(&self) -> &'static str {
        match self {
            CycleType::Focus => "focus",
            CycleType::Break => "break",
            CycleType::LongBreak => "long_break",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CycleResult {
    pub cycle_type: CycleType,
    pub prev_cycle_type: CycleType,
    pub next_cycle_type: CycleType,
    /// Time spent inside the current cycle.
    pub elapsed_ms: i64,
}

pub fn full_period_ms(settings: &PomodoroSettings) -> i64 {
    let focus = settings.focus_secs.max(0) * 1000;
    let brk = settings.break_secs.max(0) * 1000;
    let long = settings.long_break_secs.max(0) * 1000;
    let n = settings.periods_until_long_break.max(0);
    if n > 0 {
        focus * n + brk * (n - 1) + long
    } else {
        focus + brk
    }
}

pub fn cycle_duration_ms(cycle: CycleType, settings: &PomodoroSettings) -> i64 {
    match cycle {
        CycleType::Focus => settings.focus_secs.max(0) * 1000,
        CycleType::Break => settings.break_secs.max(0) * 1000,
        CycleType::LongBreak => settings.long_break_secs.max(0) * 1000,
    }
}

/// Port of the Android app's PomodoroCycleDurationsMapper.
pub fn map_cycle(time_since_start_ms: i64, settings: &PomodoroSettings) -> CycleResult {
    let focus = settings.focus_secs.max(0) * 1000;
    let brk = settings.break_secs.max(0) * 1000;
    let long = settings.long_secs();
    let n = settings.periods_until_long_break.max(0);
    let period = full_period_ms(settings);
    if period <= 0 || focus + brk <= 0 {
        return CycleResult {
            cycle_type: CycleType::Focus,
            prev_cycle_type: CycleType::Focus,
            next_cycle_type: CycleType::Focus,
            elapsed_ms: 0,
        };
    }
    let t = time_since_start_ms.rem_euclid(period);
    let current_period = t % period;
    let short = current_period % (focus + brk);

    if n > 0 {
        let long_break_start = period - long;
        if long > 0 && current_period >= long_break_start {
            CycleResult {
                cycle_type: CycleType::LongBreak,
                prev_cycle_type: CycleType::Focus,
                next_cycle_type: CycleType::Focus,
                elapsed_ms: current_period - long_break_start,
            }
        } else if short < focus {
            let prev = if current_period <= focus {
                if long > 0 {
                    CycleType::LongBreak
                } else if brk > 0 {
                    CycleType::Break
                } else {
                    CycleType::Focus
                }
            } else if brk > 0 {
                CycleType::Break
            } else {
                CycleType::Focus
            };
            let next = if current_period >= long_break_start - focus {
                if long > 0 {
                    CycleType::LongBreak
                } else if brk > 0 {
                    CycleType::Break
                } else {
                    CycleType::Focus
                }
            } else if brk > 0 {
                CycleType::Break
            } else {
                CycleType::Focus
            };
            CycleResult {
                cycle_type: CycleType::Focus,
                prev_cycle_type: prev,
                next_cycle_type: next,
                elapsed_ms: short,
            }
        } else {
            CycleResult {
                cycle_type: CycleType::Break,
                prev_cycle_type: CycleType::Focus,
                next_cycle_type: CycleType::Focus,
                elapsed_ms: short - focus,
            }
        }
    } else if current_period < focus {
        let prev_or_next = if brk > 0 {
            CycleType::Break
        } else {
            CycleType::Focus
        };
        CycleResult {
            cycle_type: CycleType::Focus,
            prev_cycle_type: prev_or_next,
            next_cycle_type: prev_or_next,
            elapsed_ms: current_period,
        }
    } else {
        CycleResult {
            cycle_type: CycleType::Break,
            prev_cycle_type: CycleType::Focus,
            next_cycle_type: CycleType::Focus,
            elapsed_ms: current_period - focus,
        }
    }
}

impl PomodoroSettings {
    fn long_secs(&self) -> i64 {
        self.long_break_secs.max(0) * 1000
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PomodoroState {
    pub enabled: bool,
    pub running: bool,
    pub paused: bool,
    pub started_at_ms: i64,
    pub paused_at_ms: i64,
    pub cycle_type: String,
    pub prev_cycle_type: String,
    pub next_cycle_type: String,
    pub elapsed_ms: i64,
    pub cycle_duration_ms: i64,
    pub remaining_ms: i64,
    /// 1-based index of the focus period inside a full cycle.
    pub period_index: i64,
    pub periods_until_long_break: i64,
    pub full_period_ms: i64,
    pub settings: PomodoroSettings,
}

pub fn effective_now(conn: &Connection) -> AppResult<(i64, i64, bool)> {
    let started = db::get_meta_i64(conn, db::META_POMODORO_STARTED)?;
    let paused = db::get_meta_i64(conn, db::META_POMODORO_PAUSED)?;
    let running = started != 0;
    let is_paused = running && paused != 0;
    Ok((started, if is_paused { paused } else { 0 }, is_paused))
}

pub fn state(conn: &Connection, now_ms: i64) -> AppResult<PomodoroState> {
    let settings = db::get_settings(conn);
    let (started, paused, is_paused) = effective_now(conn)?;
    let running = started != 0;
    // A stopped pomodoro previews the start of a focus cycle.
    let effective = if !running {
        0
    } else if is_paused {
        paused
    } else {
        now_ms
    };
    let since_start = if running {
        (effective - started).max(0)
    } else {
        0
    };
    let result = map_cycle(since_start, &settings.pomodoro);
    let duration = cycle_duration_ms(result.cycle_type, &settings.pomodoro);
    let elapsed = result.elapsed_ms.clamp(0, duration.max(0));
    let remaining = (duration - elapsed).max(0);

    let focus = settings.pomodoro.focus_secs.max(0) * 1000;
    let brk = settings.pomodoro.break_secs.max(0) * 1000;
    let period = full_period_ms(&settings.pomodoro);
    let n = settings.pomodoro.periods_until_long_break.max(0);
    let period_index = if n > 0 && focus + brk > 0 && period > 0 {
        let t = since_start.rem_euclid(period);
        (t / (focus + brk)).min(n - 1) + 1
    } else {
        1
    };

    Ok(PomodoroState {
        enabled: settings.enable_pomodoro,
        running,
        paused: is_paused,
        started_at_ms: started,
        paused_at_ms: if is_paused { paused } else { 0 },
        cycle_type: result.cycle_type.as_str().to_string(),
        prev_cycle_type: result.prev_cycle_type.as_str().to_string(),
        next_cycle_type: result.next_cycle_type.as_str().to_string(),
        elapsed_ms: elapsed,
        cycle_duration_ms: duration,
        remaining_ms: remaining,
        period_index,
        periods_until_long_break: n,
        full_period_ms: period,
        settings: settings.pomodoro.clone(),
    })
}

pub fn start(conn: &Connection, now_ms: i64) -> AppResult<()> {
    if db::get_meta_i64(conn, db::META_POMODORO_STARTED)? == 0 {
        db::set_meta_i64(conn, db::META_POMODORO_STARTED, now_ms)?;
        db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    }
    Ok(())
}

pub fn stop(conn: &Connection) -> AppResult<()> {
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, 0)?;
    db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    Ok(())
}

pub fn pause(conn: &Connection, now_ms: i64) -> AppResult<()> {
    let started = db::get_meta_i64(conn, db::META_POMODORO_STARTED)?;
    let paused = db::get_meta_i64(conn, db::META_POMODORO_PAUSED)?;
    if started != 0 && paused == 0 {
        db::set_meta_i64(conn, db::META_POMODORO_PAUSED, now_ms)?;
    }
    Ok(())
}

pub fn resume(conn: &Connection, now_ms: i64) -> AppResult<()> {
    let started = db::get_meta_i64(conn, db::META_POMODORO_STARTED)?;
    let paused = db::get_meta_i64(conn, db::META_POMODORO_PAUSED)?;
    if started != 0 && paused != 0 {
        let shift = (now_ms - paused).max(0);
        db::set_meta_i64(conn, db::META_POMODORO_STARTED, started + shift)?;
        db::set_meta_i64(conn, db::META_POMODORO_PAUSED, 0)?;
    }
    Ok(())
}

/// Moves to the next cycle (lands 1 ms before the end of the current cycle,
/// exactly like the Android app).
pub fn next(conn: &Connection, now_ms: i64) -> AppResult<()> {
    let settings = db::get_settings(conn);
    let (started, paused, is_paused) = effective_now(conn)?;
    if started == 0 {
        return Ok(());
    }
    let effective = if is_paused { paused } else { now_ms };
    let result = map_cycle((effective - started).max(0), &settings.pomodoro);
    let duration = cycle_duration_ms(result.cycle_type, &settings.pomodoro);
    let new_started = started + result.elapsed_ms - duration + 1;
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, new_started)?;
    Ok(())
}

/// Moves to the previous cycle.
pub fn prev(conn: &Connection, now_ms: i64) -> AppResult<()> {
    let settings = db::get_settings(conn);
    let (started, paused, is_paused) = effective_now(conn)?;
    if started == 0 {
        return Ok(());
    }
    let effective = if is_paused { paused } else { now_ms };
    let result = map_cycle((effective - started).max(0), &settings.pomodoro);
    let prev_duration = cycle_duration_ms(result.prev_cycle_type, &settings.pomodoro);
    let mut new_started = started + result.elapsed_ms + prev_duration + 1;
    let period = full_period_ms(&settings.pomodoro);
    if new_started > effective && period > 0 {
        new_started -= period;
    }
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, new_started)?;
    Ok(())
}

/// Restarts the current cycle from its beginning.
pub fn restart_cycle(conn: &Connection, now_ms: i64) -> AppResult<()> {
    let settings = db::get_settings(conn);
    let (started, paused, is_paused) = effective_now(conn)?;
    if started == 0 {
        // Starting a stopped pomodoro behaves like the start button.
        return start(conn, now_ms);
    }
    let effective = if is_paused { paused } else { now_ms };
    let result = map_cycle((effective - started).max(0), &settings.pomodoro);
    db::set_meta_i64(conn, db::META_POMODORO_STARTED, started + result.elapsed_ms)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(focus: i64, brk: i64, long: i64, n: i64) -> PomodoroSettings {
        PomodoroSettings {
            focus_secs: focus,
            break_secs: brk,
            long_break_secs: long,
            periods_until_long_break: n,
            auto_start_type_ids: vec![],
        }
    }

    #[test]
    fn period_layout_matches_android_mapper() {
        let s = settings(25 * 60, 5 * 60, 15 * 60, 2);
        // Period: focus 25, break 5, focus 25, long break 15 = 70 minutes.
        assert_eq!(full_period_ms(&s), 70 * 60_000);
        let m = |min: i64| map_cycle(min * 60_000, &s);

        let r = m(0);
        assert_eq!(r.cycle_type, CycleType::Focus);
        assert_eq!(r.prev_cycle_type, CycleType::LongBreak);
        assert_eq!(r.next_cycle_type, CycleType::Break);
        assert_eq!(r.elapsed_ms, 0);

        let r = m(20);
        assert_eq!(r.cycle_type, CycleType::Focus);
        assert_eq!(r.next_cycle_type, CycleType::Break);
        let r = m(25);
        assert_eq!(r.cycle_type, CycleType::Break);
        assert_eq!(r.elapsed_ms, 0);
        let r = m(27);
        assert_eq!(r.cycle_type, CycleType::Break);
        assert_eq!(r.elapsed_ms, 2 * 60_000);
        assert_eq!(r.prev_cycle_type, CycleType::Focus);
        assert_eq!(r.next_cycle_type, CycleType::Focus);

        let r = m(30);
        assert_eq!(r.cycle_type, CycleType::Focus);
        assert_eq!(r.elapsed_ms, 0);
        let r = m(45);
        assert_eq!(r.cycle_type, CycleType::Focus);
        assert_eq!(r.next_cycle_type, CycleType::LongBreak);

        let r = m(55);
        assert_eq!(r.cycle_type, CycleType::LongBreak);
        assert_eq!(r.elapsed_ms, 0);
        let r = m(60);
        assert_eq!(r.cycle_type, CycleType::LongBreak);
        assert_eq!(r.elapsed_ms, 5 * 60_000);
        // Wraps around.
        let r = m(70 + 3);
        assert_eq!(r.cycle_type, CycleType::Focus);
        assert_eq!(r.elapsed_ms, 3 * 60_000);
    }

    #[test]
    fn long_breaks_disabled() {
        let s = settings(25 * 60, 5 * 60, 0, 0);
        assert_eq!(full_period_ms(&s), 30 * 60_000);
        let r = map_cycle(26 * 60_000, &s);
        assert_eq!(r.cycle_type, CycleType::Break);
        assert_eq!(r.elapsed_ms, 60_000);
        let r = map_cycle(0, &s);
        assert_eq!(r.prev_cycle_type, CycleType::Break);
        assert_eq!(r.next_cycle_type, CycleType::Break);
    }

    #[test]
    fn zero_durations_do_not_panic() {
        let s = settings(0, 0, 0, 4);
        let r = map_cycle(1000, &s);
        assert_eq!(r.cycle_type, CycleType::Focus);
    }
}
