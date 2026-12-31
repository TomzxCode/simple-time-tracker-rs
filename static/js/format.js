import { store } from './store.js';
import { ICON_SET } from './icons.js';

const MONTHS_SHORT = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MONTHS_LONG = [
  'January', 'February', 'March', 'April', 'May', 'June',
  'July', 'August', 'September', 'October', 'November', 'December',
];
const WEEKDAYS_SHORT = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const WEEKDAYS_LONG = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
export const WEEKDAYS_MONDAY_FIRST = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

export function esc(value) {
  return String(value ?? '').replace(/[&<>"']/g, (c) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[c]);
}

export function isMaterialIcon(icon) {
  return !!icon && ICON_SET.has(icon);
}

export function iconHtml(icon, cls = '') {
  if (!icon) return '';
  if (ICON_SET.has(icon)) {
    return `<span class="ms ${cls}" aria-hidden="true">${icon}</span>`;
  }
  return `<span class="icon-text ${cls}" aria-hidden="true">${esc(icon)}</span>`;
}

// ---------------------------------------------------------------------------
// Duration and time formatting
// ---------------------------------------------------------------------------

export function formatDuration(ms, opts = {}) {
  const settings = store.settings || {};
  const showSeconds = opts.showSeconds ?? settings.show_seconds ?? false;
  const format = opts.format ?? settings.duration_format ?? 'hours';
  const negative = ms < 0;
  let left = Math.abs(Math.round(ms));
  let days = 0;
  if (format === 'days') {
    days = Math.floor(left / 86400000);
    left -= days * 86400000;
  }
  let hr = 0;
  if (format !== 'minutes') {
    hr = Math.floor(left / 3600000);
    left -= hr * 3600000;
  }
  const min = Math.floor(left / 60000);
  left -= min * 60000;
  const sec = Math.floor(left / 1000);
  let result;
  if (format === 'proportional') {
    result = `${(hr + min / 60).toFixed(2)}h`;
  } else {
    const willShowDays = format === 'days' && days !== 0;
    const willShowHours = willShowDays || hr !== 0;
    let willShowMinutes;
    let willShowSeconds;
    if (showSeconds) {
      willShowMinutes = willShowHours || min !== 0;
      willShowSeconds = true;
    } else {
      willShowMinutes = true;
      willShowSeconds = false;
    }
    const parts = [];
    if (willShowDays) parts.push(`${days}d`);
    if (willShowHours) parts.push(`${hr}h`);
    if (willShowMinutes) parts.push(`${min}m`);
    if (willShowSeconds) parts.push(`${sec}s`);
    result = parts.join(' ');
  }
  return negative ? `-${result}` : result;
}

export function formatDurationSeconds(seconds, opts = {}) {
  return formatDuration((seconds || 0) * 1000, opts);
}

/** Countdown formatting for the pomodoro timer: MM:SS or H:MM:SS. */
export function formatCountdown(ms) {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${pad2(m)}:${pad2(s)}`;
  return `${pad2(m)}:${pad2(s)}`;
}

export function pad2(n) {
  return String(n).padStart(2, '0');
}

export function formatTime(ms, opts = {}) {
  const settings = store.settings || {};
  const use24h = opts.use24h ?? settings.use_24h ?? true;
  const d = new Date(ms);
  const h = d.getHours();
  const m = d.getMinutes();
  const s = d.getSeconds();
  const seconds = opts.seconds ? `:${pad2(s)}` : '';
  if (use24h) return `${pad2(h)}:${pad2(m)}${seconds}`;
  const h12 = h % 12 || 12;
  return `${h12}:${pad2(m)}${seconds} ${h < 12 ? 'AM' : 'PM'}`;
}

export function formatTimeRange(start, end, opts = {}) {
  return `${formatTime(start, opts)} - ${formatTime(end, opts)}`;
}

/** Formats seconds from midnight as a clock time (for untracked windows). */
export function formatSecondsOfDay(seconds) {
  const total = ((Math.round(seconds) % 86400) + 86400) % 86400;
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  return formatTime(new Date(2000, 0, 1, h, m, 0).getTime());
}

// ---------------------------------------------------------------------------
// Date helpers (browser local time, matching the tz sent to the server)
// ---------------------------------------------------------------------------

export function dateStr(dateOrMs) {
  const d = dateOrMs instanceof Date ? dateOrMs : new Date(dateOrMs);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

export function parseDateStr(str) {
  const [y, m, d] = String(str).split('-').map(Number);
  return new Date(y, (m || 1) - 1, d || 1, 12, 0, 0, 0);
}

export function todayStr() {
  return dateStr(new Date());
}

export function addDaysStr(str, days) {
  const d = parseDateStr(str);
  d.setDate(d.getDate() + days);
  return dateStr(d);
}

export function diffDaysStr(a, b) {
  return Math.round((parseDateStr(a) - parseDateStr(b)) / 86400000);
}

/** Day of week with Monday = 0 .. Sunday = 6. */
export function weekdayIndexMon(str) {
  return (parseDateStr(str).getDay() + 6) % 7;
}

export function weekdayShort(str) {
  return WEEKDAYS_SHORT[parseDateStr(str).getDay()];
}

export function weekdayLong(str) {
  return WEEKDAYS_LONG[parseDateStr(str).getDay()];
}

export function dayOfMonth(str) {
  return parseDateStr(str).getDate();
}

export function monthShortOf(str) {
  return MONTHS_SHORT[parseDateStr(str).getMonth()];
}

export function monthLongOf(str) {
  return MONTHS_LONG[parseDateStr(str).getMonth()];
}

export function yearOf(str) {
  return parseDateStr(str).getFullYear();
}

/** "Tue, Mar 10, 2026" (year is omitted when it is the current year). */
export function formatDateMedium(str, opts = {}) {
  const d = parseDateStr(str);
  const includeYear = opts.year ?? (d.getFullYear() !== new Date().getFullYear());
  const base = `${WEEKDAYS_SHORT[d.getDay()]}, ${MONTHS_SHORT[d.getMonth()]} ${d.getDate()}`;
  return includeYear ? `${base}, ${d.getFullYear()}` : base;
}

export function formatDayTitle(str) {
  const today = todayStr();
  if (str === today) return 'Today';
  if (str === addDaysStr(today, -1)) return 'Yesterday';
  if (str === addDaysStr(today, 1)) return 'Tomorrow';
  return formatDateMedium(str);
}

export function dayBounds(dateString) {
  const d = parseDateStr(dateString);
  const shiftMs = (store.settings?.start_of_day_shift_mins || 0) * 60000;
  const start = new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0).getTime() + shiftMs;
  const next = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1, 0, 0, 0, 0).getTime() + shiftMs;
  return { start, end: next };
}

/** Local midnight timestamp of a date, with the configured day shift applied. */
export function logicalDayStart(dateString) {
  return dayBounds(dateString).start;
}

/** Effective first and last local dates covered by a resolved range. */
export function rangeDates(from, to) {
  const shiftMs = (store.settings?.start_of_day_shift_mins || 0) * 60000;
  return {
    first: dateStr(from - shiftMs),
    last: dateStr(to - 1 - shiftMs),
  };
}

export function rangeTitle(range, from, to, position = 0, days = 10) {
  if (range === 'all') return 'All time';
  if (!from && !to) return '';
  const { first, last } = rangeDates(from, to);
  const today = todayStr();
  if (range === 'day') {
    if (first === today) return 'Today';
    if (first === addDaysStr(today, -1)) return 'Yesterday';
    if (first === addDaysStr(today, 1)) return 'Tomorrow';
    return formatDateMedium(first);
  }
  if (range === 'week') {
    const a = parseDateStr(first);
    const b = parseDateStr(last);
    const left = `${MONTHS_SHORT[a.getMonth()]} ${a.getDate()}`;
    const right = `${MONTHS_SHORT[b.getMonth()]} ${b.getDate()}`;
    if (a.getFullYear() !== b.getFullYear()) {
      return `${left}, ${a.getFullYear()} - ${right}, ${b.getFullYear()}`;
    }
    return `${left} - ${right}, ${b.getFullYear()}`;
  }
  if (range === 'month') {
    const d = parseDateStr(first);
    return `${MONTHS_LONG[d.getMonth()]} ${d.getFullYear()}`;
  }
  if (range === 'year') return String(yearOf(first));
  if (range === 'last') {
    const a = parseDateStr(first);
    const b = parseDateStr(last);
    return `${MONTHS_SHORT[a.getMonth()]} ${a.getDate()} - ${MONTHS_SHORT[b.getMonth()]} ${b.getDate()}, ${b.getFullYear()}`;
  }
  if (range === 'custom') {
    const a = parseDateStr(first);
    const b = parseDateStr(last);
    if (first === last) return formatDateMedium(first);
    if (a.getFullYear() !== b.getFullYear()) {
      return `${MONTHS_SHORT[a.getMonth()]} ${a.getDate()}, ${a.getFullYear()} - ${MONTHS_SHORT[b.getMonth()]} ${b.getDate()}, ${b.getFullYear()}`;
    }
    return `${MONTHS_SHORT[a.getMonth()]} ${a.getDate()} - ${MONTHS_SHORT[b.getMonth()]} ${b.getDate()}, ${b.getFullYear()}`;
  }
  return '';
}

/** Short label of a chart bucket, e.g. "26.11" for daily or "Nov" for monthly. */
export function bucketLabel(from, to, period) {
  const shiftMs = (store.settings?.start_of_day_shift_mins || 0) * 60000;
  const a = new Date(from - shiftMs);
  if (period === 'month') return MONTHS_SHORT[a.getMonth()];
  if (period === 'year') return String(a.getFullYear());
  if (period === 'week') return `${pad2(a.getDate())}.${pad2(a.getMonth() + 1)}`;
  return `${pad2(a.getDate())}.${pad2(a.getMonth() + 1)}`;
}

/** Longer label for the highlighted bar tooltip, e.g. "04.12 1.4h" / "Thu, Dec 4". */
export function bucketTooltipDate(from, period) {
  const shiftMs = (store.settings?.start_of_day_shift_mins || 0) * 60000;
  const a = new Date(from - shiftMs);
  if (period === 'month') return `${MONTHS_LONG[a.getMonth()]} ${a.getFullYear()}`;
  if (period === 'year') return String(a.getFullYear());
  if (period === 'week') {
    const b = new Date(a);
    b.setDate(b.getDate() + 6);
    return `${MONTHS_SHORT[a.getMonth()]} ${a.getDate()} - ${MONTHS_SHORT[b.getMonth()]} ${b.getDate()}`;
  }
  return `${WEEKDAYS_SHORT[a.getDay()]}, ${MONTHS_SHORT[a.getMonth()]} ${a.getDate()}`;
}

/** Converts a timestamp to the value of an <input type="datetime-local">. */
export function toDateTimeLocal(ms) {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}

export function fromDateTimeLocal(value) {
  if (!value) return null;
  const ms = new Date(value).getTime();
  return Number.isFinite(ms) ? ms : null;
}

export function toDateInput(dateString) {
  return dateString;
}

// ---------------------------------------------------------------------------
// Colors
// ---------------------------------------------------------------------------

export function parseHex(hex) {
  const clean = String(hex || '#607D8B').replace('#', '');
  const value = clean.length === 3 ? clean.split('').map((c) => c + c).join('') : clean.padEnd(6, '0').slice(0, 6);
  return [parseInt(value.slice(0, 2), 16), parseInt(value.slice(2, 4), 16), parseInt(value.slice(4, 6), 16)];
}

export function rgbToHex(r, g, b) {
  const to = (v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, '0');
  return `#${to(r)}${to(g)}${to(b)}`;
}

export function shade(hex, factor) {
  if (factor === 1) return hex;
  const [r, g, b] = parseHex(hex);
  return rgbToHex(r * factor, g * factor, b * factor);
}

export function isDarkTheme() {
  return document.documentElement.dataset.theme !== 'light';
}

/** Darkens card colors in dark theme like the Android app does. */
export function themedColor(hex) {
  const factor = isDarkTheme() ? parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--card-shade')) || 0.8 : 1;
  return shade(hex, factor);
}

export function backgroundFor(color, endColor, angle) {
  if (endColor) {
    const a = ((angle ?? 0) % 360 + 360) % 360;
    return `linear-gradient(${a}deg, ${themedColor(color)}, ${themedColor(endColor)})`;
  }
  return themedColor(color);
}

export function wallBackground(type) {
  return backgroundFor(type.color, type.end_color, type.gradient_angle);
}

export function untrackedColor() {
  return isDarkTheme() ? '#455A64' : '#90A4AE';
}

export function contrastText(hex) {
  const [r, g, b] = parseHex(hex).map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return luminance > 0.55 ? '#1a1a1a' : '#ffffff';
}

export function colorHue(hex) {
  const [r, g, b] = parseHex(hex).map((v) => v / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  if (d === 0) return 0;
  let h;
  if (max === r) h = ((g - b) / d) % 6;
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return ((h * 60) + 360) % 360;
}

// ---------------------------------------------------------------------------
// Domain labels
// ---------------------------------------------------------------------------

export const FILTER_LABELS = {
  activity: 'Activity',
  category: 'Category',
  tag: 'Tags',
};

export const GOAL_RANGE_LABELS = {
  0: 'session',
  1: 'daily',
  2: 'weekly',
  3: 'monthly',
  4: 'yearly',
  5: 'overall',
};

export const GOAL_RANGE_NAMES = ['Session', 'Daily', 'Weekly', 'Monthly', 'Yearly', 'Overall'];

export function formatTagValue(tag, value) {
  if (value === null || value === undefined) return '';
  const text = Number.isInteger(value) ? String(value) : String(Math.round(value * 100) / 100);
  return `${text}${tag?.value_suffix || ''}`;
}

export function tagDisplayName(tag, value) {
  if (value !== null && value !== undefined) return `${tag.name} (${formatTagValue(tag, value)})`;
  return tag.name;
}

export function resolveTagStyle(tag) {
  if (tag.icon_color_source) {
    const source = store.type(tag.icon_color_source);
    if (source) {
      return { color: source.color, icon: source.icon || tag.icon };
    }
  }
  return { color: tag.color, icon: tag.icon };
}

/** Name, icon and color of a statistics item (activity, category, tag or pseudo item). */
export function statsItemMeta(filter, id) {
  if (id === -1) {
    return { name: 'Untracked', icon: 'help', color: untrackedColor(), special: true };
  }
  if (id === -2) {
    if (filter === 'category') return { name: 'Uncategorized', icon: 'help', color: untrackedColor(), special: true };
    if (filter === 'tag') return { name: 'Untagged', icon: 'help', color: untrackedColor(), special: true };
    return { name: 'Uncategorized', icon: 'help', color: untrackedColor(), special: true };
  }
  if (filter === 'activity') {
    const type = store.type(id);
    if (type) return { name: type.name, icon: type.icon, color: type.color, endColor: type.end_color, angle: type.gradient_angle, special: false };
  } else if (filter === 'category') {
    const category = store.category(id);
    if (category) return { name: category.name, icon: 'category', color: category.color, special: false };
  } else if (filter === 'tag') {
    const tag = store.tag(id);
    if (tag) {
      const style = resolveTagStyle(tag);
      return { name: tag.name, icon: style.icon, color: style.color, special: false, archived: tag.archived };
    }
  }
  return { name: `#${id}`, icon: 'help', color: untrackedColor(), special: true };
}

export function plural(count, singular, pluralForm = `${singular}s`) {
  return `${count} ${count === 1 ? singular : pluralForm}`;
}

/** "25m" style compact durations for goal targets. */
export function compactDuration(seconds) {
  const totalMinutes = Math.round((seconds || 0) / 60);
  const h = Math.floor(totalMinutes / 60);
  const m = totalMinutes % 60;
  if (h > 0 && m > 0) return `${h}h ${m}m`;
  if (h > 0) return `${h}h`;
  if (totalMinutes > 0) return `${totalMinutes}m`;
  return `${seconds || 0}s`;
}

export function goalTargetText(goal) {
  if (goal.goal_type === 0) return compactDuration(goal.value);
  return plural(goal.value, 'record');
}

export function goalSummary(goal) {
  const range = GOAL_RANGE_LABELS[goal.range] || '';
  const kind = goal.subtype === 1 ? 'limit' : 'goal';
  return `${goalTargetText(goal)} ${range} ${kind}`;
}

export function goalCurrentText(goal, progress) {
  if (goal.goal_type === 0) return formatDurationSeconds(progress.current_secs ?? Math.floor((progress.current_ms || 0) / 1000));
  return String(progress.current);
}

export function percentText(ratio) {
  return `${Math.round(ratio * 100)}%`;
}

export function activeDaysText(daysOfWeek) {
  if (!daysOfWeek || daysOfWeek === '1111111') return 'Every day';
  const labels = WEEKDAYS_MONDAY_FIRST.filter((_, i) => daysOfWeek[i] === '1');
  return labels.join(', ');
}
