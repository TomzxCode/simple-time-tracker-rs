import { api, env } from '../api.js';
import { store, loadStatsPrefs, saveStatsPrefs } from '../store.js';
import {
  esc, iconHtml, formatDuration, rangeTitle, statsItemMeta, themedColor,
  backgroundFor, isMaterialIcon, todayStr, addDaysStr,
} from '../format.js';
import { showError, toast, patchSettings } from '../ui.js';
import { rangeQueryParams, excludeString, openRangeChooser, openChartFilterDialog } from './stats_ui.js';
import { goalCardHtml, bindGoalClicks } from './goals.js';
import { FILTER_LABELS } from '../format.js';

function barBackground(meta, special) {
  if (special) return meta.color;
  return backgroundFor(meta.color, meta.endColor, meta.angle);
}

function donutSvg(items, filter) {
  const total = items.reduce((sum, i) => sum + i.duration_ms, 0);
  if (!total) {
    return `<svg class="donut-chart" viewBox="0 0 200 200" role="img" aria-label="No data">
      <circle cx="100" cy="100" r="70" fill="none" stroke="var(--surface-2)" stroke-width="30"></circle>
    </svg>`;
  }
  const r = 70;
  const cx = 100;
  const cy = 100;
  const C = 2 * Math.PI * r;
  let offset = 0;
  let slices = '';
  let icons = '';
  for (const item of items) {
    const frac = item.duration_ms / total;
    if (frac <= 0) continue;
    const meta = statsItemMeta(filter, item.id);
    const color = meta.special ? meta.color : themedColor(meta.color);
    const gap = Math.min(2.6, frac * C * 0.1);
    const len = Math.max(0.6, frac * C - gap);
    const startOffset = offset;
    const dashOffset = -(startOffset + gap / 2);
    slices += `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${color}" stroke-width="30" stroke-dasharray="${len} ${C - len}" stroke-dashoffset="${dashOffset}" transform="rotate(-90 ${cx} ${cy})"><title>${esc(meta.name)}: ${esc(formatDuration(item.duration_ms))} (${Math.round(frac * 100)}%)</title></circle>`;
    offset += frac * C;
    if (meta.icon && frac >= 0.055) {
      const mid = -Math.PI / 2 + ((startOffset + (frac * C) / 2) / C) * 2 * Math.PI;
      const x = (cx + r * Math.cos(mid)).toFixed(2);
      const y = (cy + r * Math.sin(mid)).toFixed(2);
      if (isMaterialIcon(meta.icon)) {
        icons += `<text class="donut-icon" x="${x}" y="${y}" text-anchor="middle" dominant-baseline="central" fill="#ffffff">${esc(meta.icon)}</text>`;
      } else {
        icons += `<text class="donut-emoji" x="${x}" y="${y}" text-anchor="middle" dominant-baseline="central" fill="#ffffff">${esc(meta.icon)}</text>`;
      }
    }
  }
  return `<svg class="donut-chart" viewBox="0 0 200 200" role="img" aria-label="Time distribution">
    <circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="var(--surface-2)" stroke-width="30" opacity="0.35"></circle>
    ${slices}${icons}
  </svg>`;
}

export async function renderStatistics(root) {
  const prefs = loadStatsPrefs();
  if (!['activity', 'category', 'tag'].includes(prefs.filter)) prefs.filter = 'activity';
  if (prefs.filter === 'activity' && store.settings.chart_filter_type && !localStorage.getItem('stt.statistics.v1')) {
    prefs.filter = store.settings.chart_filter_type;
  }
  if (prefs.range === 'custom' && (!prefs.customFrom || !prefs.customTo)) {
    prefs.customFrom = addDaysStr(todayStr(), -6);
    prefs.customTo = todayStr();
  }
  let data = null;
  let goals = [];
  let loadToken = 0;

  const persist = () => saveStatsPrefs(prefs);

  const load = async () => {
    const token = ++loadToken;
    try {
      const query = {
        ...rangeQueryParams(prefs),
        tz: env.tz,
        filter: prefs.filter,
        exclude: excludeString(prefs.exclude, prefs.filter),
      };
      const goalsPromise = !store.settings.show_goals_tab
        ? api('/api/goals', { query: { tz: env.tz } }).catch(() => ({ goals: [] }))
        : Promise.resolve({ goals: [] });
      const [stats, goalData] = await Promise.all([api('/api/statistics', { query }), goalsPromise]);
      if (token !== loadToken) return;
      data = stats;
      goals = goalData.goals || [];
      render();
    } catch (err) {
      if (token === loadToken) showError(err);
    }
  };

  const openDetail = (filter, id) => {
    window.location.hash = `#/statistics/detail?filter=${filter}&id=${id}`;
  };

  const render = () => {
    if (!data) {
      root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
      return;
    }
    const hiddenCount = (prefs.exclude[prefs.filter] || []).length;
    const navLocked = prefs.range === 'all' || prefs.range === 'custom';
    const title = rangeTitle(prefs.range, data.from, data.to, prefs.position, prefs.lastDays);
    const items = data.items || [];

    let content = '';
    if (data.all_filtered_out) {
      content = `
        <div class="empty-block">
          <div class="empty-title">All records are filtered out</div>
          <div class="empty-sub">Every item is hidden by the statistics filter. Open the filter and show at least one item.</div>
          <div class="row" style="justify-content:center;margin-top:14px">
            <button type="button" class="btn" data-open-filter>${iconHtml('filter_alt')} Open filter</button>
          </div>
        </div>`;
    } else if (!items.length) {
      content = `
        <div class="empty-block">
          <div class="empty-title">Statistics will be shown here</div>
          <div class="empty-sub">No records in this range. Track an activity or pick a different range.</div>
        </div>`;
    } else {
      const bars = items
        .map((item) => {
          const meta = statsItemMeta(prefs.filter, item.id);
          return `
            <button type="button" class="stat-bar" data-stat-id="${item.id}" style="background:${barBackground(meta, meta.special)}">
              <span class="sb-name">
                ${meta.icon ? iconHtml(meta.icon) : ''}
                <span class="sb-label">${esc(meta.name)}</span>
              </span>
              <span class="sb-val">${esc(formatDuration(item.duration_ms))}</span>
              <span class="sb-pct">${Math.round(item.share * 100)}%</span>
            </button>`;
        })
        .join('');
      const hasTracked = items.some((i) => i.id !== -1);
      content = `
        <div class="chart-wrap">${donutSvg(items, prefs.filter)}</div>
        <div class="stat-list">${bars}</div>
        <div class="total-card">
          <span>Total tracked</span>
          <strong>${esc(formatDuration(data.total_duration_ms))}</strong>
        </div>
        ${hasTracked ? '<div class="hint-line">Click on card to view detailed statistics</div>' : ''}`;
    }

    const showGoals = !store.settings.show_goals_tab && goals.length && prefs.position <= 0 && !data.all_filtered_out;
    const goalsHtml = showGoals
      ? `<div class="section-title">Goals</div><div class="goal-list">${goals.map(goalCardHtml).join('')}</div>`
      : '';

    root.innerHTML = `
      <div class="statistics-view">
        <div class="range-bar">
          <button type="button" class="icon-btn" data-nav="-1" aria-label="Previous period" title="Previous period" ${navLocked ? 'disabled' : ''}>${iconHtml('chevron_left')}</button>
          <button type="button" class="range-label" data-range-open title="Change range">${esc(title)} ${iconHtml('expand_more')}</button>
          <button type="button" class="icon-btn" data-nav="1" aria-label="Next period" title="Next period" ${navLocked || prefs.position >= 0 ? 'disabled' : ''}>${iconHtml('chevron_right')}</button>
          <button type="button" class="filter-btn ${hiddenCount ? 'active' : ''}" data-open-filter title="Filter statistics">${iconHtml('filter_alt')} ${esc(FILTER_LABELS[prefs.filter])}${hiddenCount ? ` -${hiddenCount}` : ''}</button>
        </div>
        ${content}
        ${goalsHtml}
      </div>`;

    root.querySelectorAll('[data-nav]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (btn.disabled) return;
        const delta = Number(btn.dataset.nav);
        const next = (prefs.position || 0) + delta;
        if (next > 0) return;
        if (delta > 0 && prefs.position >= 0) return;
        prefs.position = next;
        persist();
        load();
      });
    });
    root.querySelector('[data-range-open]').addEventListener('click', () => {
      openRangeChooser({
        range: prefs.range,
        lastDays: prefs.lastDays,
        customFrom: prefs.customFrom,
        customTo: prefs.customTo,
        onSelect: (selection) => {
          Object.assign(prefs, selection);
          if (selection.range !== 'last' && selection.range !== 'custom') {
            prefs.position = 0;
          } else if (selection.range === 'last') {
            prefs.position = 0;
          } else {
            prefs.position = 0;
          }
          persist();
          load();
        },
      });
    });
    root.querySelectorAll('[data-open-filter]').forEach((btn) => {
      btn.addEventListener('click', () => {
        openChartFilterDialog({
          filter: prefs.filter,
          exclude: prefs.exclude,
          untrackedVisible: !!store.settings.show_untracked_in_statistics,
          onApply: ({ filter, exclude }) => {
            const filterChanged = filter !== prefs.filter;
            prefs.filter = filter;
            prefs.exclude = exclude;
            persist();
            if (filterChanged) {
              patchSettings({ chart_filter_type: filter }).catch(() => {});
            }
            load();
          },
        });
      });
    });
    root.querySelectorAll('[data-stat-id]').forEach((bar) => {
      bar.addEventListener('click', () => openDetail(prefs.filter, Number(bar.dataset.statId)));
    });
    if (showGoals) bindGoalClicks(root);
  };

  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  await load();

  return {
    reload: load,
  };
}
