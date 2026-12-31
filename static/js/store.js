import { api, env } from './api.js';

// Central application state: everything from GET /api/state plus helpers used
// by every view. Views call `store.reload()` after mutations; the router
// assigns it at boot.

export const store = {
  state: null,
  tickHandler: null,
  reload: async () => {},

  async refresh() {
    this.state = await api('/api/state', { query: { tz: env.tz } });
    applyTheme();
    return this.state;
  },

  get settings() {
    return this.state?.settings || {};
  },

  get now() {
    return this.state?.now || Date.now();
  },

  /** All activities, including archived ones by default. */
  types({ includeArchived = true, includeHidden = true } = {}) {
    const list = this.state?.record_types || [];
    return list.filter((t) => (includeArchived || !t.archived) && (includeHidden || !t.hidden));
  },

  /** Visible activities in the configured order (for cards and pickers). */
  sortedTypes({ includeHidden = false } = {}) {
    const order = this.settings.type_order || 'manual';
    let list = this.types({ includeArchived: false, includeHidden });
    if (order === 'name') {
      list = [...list].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
    } else if (order === 'color') {
      list = [...list].sort((a, b) => colorHue(a.color) - colorHue(b.color) || a.name.localeCompare(b.name));
    }
    return list;
  },

  type(id) {
    return (this.state?.record_types || []).find((t) => t.id === id) || null;
  },

  category(id) {
    return (this.state?.categories || []).find((c) => c.id === id) || null;
  },

  tag(id) {
    return (this.state?.tags || []).find((t) => t.id === id) || null;
  },

  /** Tags (not archived) that can be attached to records of an activity. */
  selectableTags(typeId) {
    return (this.state?.tags || []).filter(
      (t) => !t.archived && (t.record_type_ids.length === 0 || t.record_type_ids.includes(typeId)),
    );
  },

  /** Tags auto-assigned when starting an activity. */
  defaultTags(typeId) {
    const type = this.type(typeId);
    if (!type) return [];
    return type.default_tag_ids.map((id) => this.tag(id)).filter((t) => t && !t.archived);
  },

  running() {
    return this.state?.running || [];
  },

  runningFor(typeId) {
    return this.running().find((r) => r.type_id === typeId) || null;
  },

  isRunning(typeId) {
    return !!this.runningFor(typeId);
  },

  todayProgress(typeId) {
    return this.state?.today_progress?.[String(typeId)] || { duration_secs: 0, count: 0 };
  },

  goalsFor(ownerType, ownerId) {
    return (this.state?.goals || []).filter((g) => g.owner_type === ownerType && g.owner_id === ownerId);
  },

  pomodoro() {
    return this.state?.pomodoro || null;
  },

  setTick(fn) {
    this.tickHandler = fn;
  },

  tick() {
    if (this.tickHandler) {
      try {
        this.tickHandler();
      } catch (err) {
        console.error(err);
      }
    }
  },
};

function colorHue(hex) {
  const clean = String(hex || '#607D8B').replace('#', '');
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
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

export function applyTheme() {
  const settings = store.state?.settings;
  const mode = settings?.dark_mode || 'system';
  const prefersDark = window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches;
  const dark = mode === 'dark' || (mode === 'system' && prefersDark);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
  if (settings) {
    document.documentElement.style.setProperty('--cards', String(settings.cards_per_row || 5));
  }
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.setAttribute('content', dark ? '#121212' : '#ffffff');
}

if (window.matchMedia) {
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  const onSchemeChange = () => {
    if ((store.settings.dark_mode || 'system') === 'system') {
      applyTheme();
      if (store.onThemeChange) store.onThemeChange();
    }
  };
  if (media.addEventListener) media.addEventListener('change', onSchemeChange);
  else if (media.addListener) media.addListener(onSchemeChange);
}

// ---------------------------------------------------------------------------
// Statistics preferences kept in localStorage
// ---------------------------------------------------------------------------

const STATS_KEY = 'stt.statistics.v1';

export function defaultStatsPrefs() {
  return {
    range: 'day',
    position: 0,
    lastDays: 10,
    customFrom: '',
    customTo: '',
    filter: 'activity',
    exclude: { activity: [], category: [], tag: [] },
    detailPeriod: { day: 'day', week: 'day', month: 'day', year: 'month', all: 'day', last: 'day', custom: 'day' },
    detailLength: 10,
  };
}

export function loadStatsPrefs() {
  try {
    const raw = localStorage.getItem(STATS_KEY);
    if (!raw) return defaultStatsPrefs();
    const parsed = JSON.parse(raw);
    return { ...defaultStatsPrefs(), ...parsed, exclude: { ...defaultStatsPrefs().exclude, ...(parsed.exclude || {}) } };
  } catch {
    return defaultStatsPrefs();
  }
}

export function saveStatsPrefs(prefs) {
  try {
    localStorage.setItem(STATS_KEY, JSON.stringify(prefs));
  } catch {
    // Storage may be unavailable (private mode); preferences are then per-session only.
  }
}
