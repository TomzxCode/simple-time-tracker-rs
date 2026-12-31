import { api, env } from '../api.js';
import { store, loadStatsPrefs, saveStatsPrefs } from '../store.js';
import {
  esc, iconHtml, formatDuration, formatTime, rangeTitle, statsItemMeta, themedColor, shade,
  bucketLabel, bucketTooltipDate, dateStr, formatDateMedium, plural, rangeDates, todayStr, addDaysStr,
} from '../format.js';
import { showError } from '../ui.js';
import { rangeQueryParams, openRangeChooser } from './stats_ui.js';

const PERIOD_WORDS = { day: 'daily', week: 'weekly', month: 'monthly', year: 'yearly' };

function chartSvg(detail, meta) {
  const W = 380;
  const H = 230;
  const padL = 6;
  const padR = 46;
  const padT = 42;
  const padB = 28;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;
  const buckets = detail.buckets || [];
  const n = Math.max(1, buckets.length);
  const max = Math.max(1, ...buckets.map((b) => b.duration_ms));
  const baseColor = meta.special ? meta.color : meta.color;
  const dimColor = meta.special ? shade(meta.color, 0.75) : themedColor(meta.color);
  const brightColor = meta.special ? meta.color : baseColor;
  const slot = plotW / n;
  const barW = Math.max(3, Math.min(26, slot * 0.62));

  let bars = '';
  buckets.forEach((b, i) => {
    const h = b.duration_ms > 0 ? Math.max(2, (b.duration_ms / max) * plotH) : 0;
    const x = padL + i * slot + (slot - barW) / 2;
    const y = padT + plotH - h;
    bars += `<rect class="chart-bar" data-bar="${i}" x="${x.toFixed(2)}" y="${y.toFixed(2)}" width="${barW.toFixed(2)}" height="${h.toFixed(2)}" rx="${Math.min(4, barW / 2).toFixed(2)}" fill="url(#barGrad)"></rect>`;
  });

  // Horizontal grid and value labels on the right.
  let grid = '';
  for (const f of [1, 0.5, 0]) {
    const y = padT + plotH - f * plotH;
    grid += `<line x1="${padL}" x2="${padL + plotW}" y1="${y}" y2="${y}" stroke="var(--chart-grid)" stroke-width="1"></line>`;
    const val = Math.round(max * f);
    grid += `<text x="${W - padR + 6}" y="${y + 4}" font-size="11" fill="var(--text-secondary)">${esc(formatDuration(val))}</text>`;
  }

  // A handful of x-axis labels, always including the last bucket.
  const labelIndices = new Set();
  const labelCount = Math.min(7, buckets.length);
  for (let k = 0; k < labelCount; k += 1) {
    labelIndices.add(Math.round((k * (buckets.length - 1)) / Math.max(1, labelCount - 1)));
  }
  let xLabels = '';
  for (const i of labelIndices) {
    if (!buckets[i]) continue;
    const x = padL + i * slot + slot / 2;
    xLabels += `<text x="${x.toFixed(2)}" y="${H - 8}" text-anchor="middle" font-size="11" fill="var(--text-secondary)">${esc(bucketLabel(buckets[i].from, buckets[i].to, detail.period))}</text>`;
  }

  const hitWidth = Math.max(slot, 2);
  let hits = '';
  buckets.forEach((b, i) => {
    const x = padL + i * slot;
    hits += `<rect class="chart-hit" data-hit="${i}" x="${(x - (hitWidth - slot) / 2).toFixed(2)}" y="${padT - 6}" width="${hitWidth.toFixed(2)}" height="${plotH + 6}" fill="transparent"></rect>`;
  });

  return `
    <svg class="bar-chart" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="Duration per ${esc(detail.period)}">
      <defs>
        <linearGradient id="barGrad" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${dimColor}"></stop>
          <stop offset="100%" stop-color="${shade(dimColor, 0.62)}"></stop>
        </linearGradient>
        <linearGradient id="barGradBright" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${shade(brightColor, 1.08)}"></stop>
          <stop offset="100%" stop-color="${shade(brightColor, 0.62)}"></stop>
        </linearGradient>
      </defs>
      ${grid}
      <rect data-highlight x="${padL}" y="${padT}" width="0" height="${plotH + 4}" fill="var(--text)" opacity="0.06" rx="4"></rect>
      ${bars}
      <g data-tip style="display:none">
        <rect data-tip-bg x="0" y="4" height="24" rx="6" fill="#455A64"></rect>
        <text data-tip-text x="0" y="20" text-anchor="middle" font-size="12" font-weight="600" fill="#ffffff"></text>
        <path data-tip-arrow d="M 0 0 l -6 -0 l 6 6 l 6 -6 z" fill="#455A64"></path>
      </g>
      ${xLabels}
      ${hits}
    </svg>`;
}

function bindChart(container, detail) {
  const svg = container.querySelector('.bar-chart');
  if (!svg) return;
  const buckets = detail.buckets || [];
  if (!buckets.length) return;
  const W = 380;
  const padL = 6;
  const padR = 46;
  const padT = 42;
  const padB = 28;
  const plotH = 230 - padT - padB;
  const plotW = W - padL - padR;
  const slot = plotW / Math.max(1, buckets.length);
  const highlight = svg.querySelector('[data-highlight]');
  const tip = svg.querySelector('[data-tip]');
  const tipBg = svg.querySelector('[data-tip-bg]');
  const tipText = svg.querySelector('[data-tip-text]');
  const tipArrow = svg.querySelector('[data-tip-arrow]');
  const bars = [...svg.querySelectorAll('.chart-bar')];
  let current = -1;

  const apply = (index) => {
    if (index === current || !buckets[index]) return;
    current = index;
    const b = buckets[index];
    const left = padL + index * slot;
    const right = left + slot;
    highlight.setAttribute('x', (left + 0.5).toFixed(2));
    highlight.setAttribute('width', Math.max(0, slot - 1).toFixed(2));
    highlight.setAttribute('y', (padT - 4).toFixed(2));
    highlight.setAttribute('height', (plotH + 8).toFixed(2));
    bars.forEach((bar, i) => bar.setAttribute('fill', i === index ? 'url(#barGradBright)' : 'url(#barGrad)'));
    const text = `${bucketTooltipDate(b.from, detail.period)}  ${formatDuration(b.duration_ms)}`;
    tipText.textContent = text;
    const tipW = Math.max(76, text.length * 6.4 + 22);
    const center = Math.min(Math.max((left + right) / 2, tipW / 2 + 2), W - tipW / 2 - 2);
    const tipX = center - tipW / 2;
    tipBg.setAttribute('x', tipX.toFixed(2));
    tipBg.setAttribute('width', tipW.toFixed(2));
    tipText.setAttribute('x', center.toFixed(2));
    const arrowX = Math.min(Math.max((left + right) / 2, tipX + 8), tipX + tipW - 8);
    tipArrow.setAttribute('transform', `translate(${arrowX.toFixed(2)}, 28)`);
    tip.style.display = '';
  };

  // Initial highlight: the tallest bucket.
  let best = 0;
  buckets.forEach((b, i) => {
    if (b.duration_ms > buckets[best].duration_ms) best = i;
  });
  apply(best);

  svg.querySelectorAll('[data-hit]').forEach((hit) => {
    const index = Number(hit.dataset.hit);
    hit.addEventListener('mouseenter', () => apply(index));
    hit.addEventListener('click', () => apply(index));
    hit.addEventListener('touchstart', () => apply(index), { passive: true });
  });
}

function fmtDateTime(ms) {
  if (ms === null || ms === undefined) return '-';
  return `${formatDateMedium(dateStr(ms))} ${formatTime(ms)}`;
}

export async function renderDetail(root, params) {
  const filter = ['activity', 'category', 'tag'].includes(params.get('filter')) ? params.get('filter') : 'activity';
  const id = Number(params.get('id'));
  const statsPrefs = loadStatsPrefs();
  const keep = !!store.settings.keep_statistics_range;

  const state = {
    range: params.get('range') || (keep ? statsPrefs.range : 'all'),
    position: params.has('position') ? Number(params.get('position')) || 0 : (keep ? statsPrefs.position || 0 : 0),
    lastDays: statsPrefs.lastDays || 10,
    customFrom: params.get('from') || statsPrefs.customFrom || addDaysStr(todayStr(), -6),
    customTo: params.get('to') || statsPrefs.customTo || todayStr(),
    period: params.get('period') || '',
    length: params.has('length') ? Number(params.get('length')) || 10 : 10,
  };
  if (!['day', 'week', 'month', 'year'].includes(state.period)) state.period = state.range === 'year' ? 'month' : 'day';
  if (state.range === 'custom' && (!state.customFrom || !state.customTo)) {
    state.customFrom = addDaysStr(todayStr(), -6);
    state.customTo = todayStr();
  }
  if (![10, 50, 100].includes(state.length)) state.length = 10;
  const meta = statsItemMeta(filter, id);
  let detail = null;
  let loadToken = 0;

  const syncHash = () => {
    const q = new URLSearchParams();
    q.set('filter', filter);
    q.set('id', String(id));
    q.set('range', state.range);
    q.set('position', String(state.position));
    if (state.range === 'last') q.set('days', String(state.lastDays));
    if (state.range === 'custom') {
      q.set('from', state.customFrom);
      q.set('to', state.customTo);
    }
    q.set('period', state.period);
    q.set('length', String(state.length));
    history.replaceState(null, '', `#/statistics/detail?${q.toString()}`);
  };

  const query = () => {
    const q = {
      range: state.range,
      position: state.position,
      tz: env.tz,
      filter,
      id,
      period: state.period,
      length: state.length,
    };
    if (state.range === 'last') q.days = state.lastDays;
    if (state.range === 'custom') {
      q.from = state.customFrom;
      q.to = state.customTo;
    }
    return q;
  };

  const load = async () => {
    const token = ++loadToken;
    syncHash();
    try {
      const result = await api('/api/statistics/detail', { query: query() });
      if (token !== loadToken) return;
      detail = result;
      render();
    } catch (err) {
      if (token === loadToken) showError(err);
    }
  };

  const render = () => {
    if (!detail) {
      root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
      return;
    }
    const isAll = detail.is_all;
    const title = rangeTitle(state.range, detail.from, detail.to, state.position, state.lastDays);
    const navLocked = state.range === 'all' || state.range === 'custom';
    const periodButtons = [
      ['day', 'Daily'],
      ['week', 'Weekly'],
      ['month', 'Monthly'],
      ['year', 'Yearly'],
    ];
    const chartColor = meta.special ? meta.color : themedColor(meta.color);
    const avgTitle = `Average for period: ${PERIOD_WORDS[detail.period] || detail.period}`;

    root.innerHTML = `
      <div class="detail-view">
        <div class="detail-header">
          <button type="button" class="back-btn" data-back aria-label="Back to statistics" title="Back to statistics">${iconHtml('arrow_back')}</button>
          <div class="detail-headline">${iconHtml(meta.icon)}<span>${esc(meta.name)}</span></div>
        </div>
        <div class="range-bar">
          <button type="button" class="icon-btn" data-nav="-1" aria-label="Previous period" title="Previous period" ${navLocked ? 'disabled' : ''}>${iconHtml('chevron_left')}</button>
          <button type="button" class="range-label" data-range-open title="Change range">${esc(title)} ${iconHtml('expand_more')}</button>
          <button type="button" class="icon-btn" data-nav="1" aria-label="Next period" title="Next period" ${navLocked || state.position >= 0 ? 'disabled' : ''}>${iconHtml('chevron_right')}</button>
          <span style="width:38px"></span>
        </div>
        <div class="detail-banner" style="background:${meta.special ? meta.color : `linear-gradient(135deg, ${themedColor(meta.color)}, ${shade(themedColor(meta.color), 0.82)})`}">
          ${iconHtml(meta.icon)}<span>${esc(meta.name)}</span>
        </div>
        ${detail.total_count === 0 ? '<div class="hint-line" style="padding-top:0">No records in this range</div>' : ''}
        <div class="detail-chart-card" data-chart>${chartSvg(detail, meta)}</div>
        <div class="chart-toolbar">
          <div class="seg" data-period>
            ${periodButtons.map(([value, label]) => `<button type="button" data-value="${value}" class="${detail.period === value ? 'active' : ''}">${label}</button>`).join('')}
          </div>
          ${isAll ? `<div class="seg" data-length>
            ${[10, 50, 100].map((n) => `<button type="button" data-value="${n}" class="${detail.length === n ? 'active' : ''}">${n}</button>`).join('')}
          </div>` : ''}
        </div>
        <div class="averages-card">
          <div class="averages-title">${esc(avgTitle)}</div>
          <div class="averages-grid">
            <div><div class="avg-value">${esc(formatDuration(detail.average_per_bucket_ms))}</div><div class="avg-label">For the whole range</div></div>
            <div><div class="avg-value">${esc(formatDuration(detail.average_non_empty_ms))}</div><div class="avg-label">Without empty periods</div></div>
          </div>
        </div>
        <div class="summary-grid">
          <div class="summary-card"><div class="sc-value">${esc(formatDuration(detail.total_duration_ms))}</div><div class="sc-label">Total</div></div>
          <div class="summary-card"><div class="sc-value">${detail.total_count}</div><div class="sc-label">${detail.total_count === 1 ? 'Record' : 'Records'}</div></div>
        </div>
        <div class="section-title" style="margin-top:4px">Record length</div>
        <div class="kv-card">
          <div class="kv-row"><span class="kv-label">Shortest</span><span class="kv-value">${detail.shortest_ms === null ? '-' : esc(formatDuration(detail.shortest_ms))}</span></div>
          <div class="kv-row"><span class="kv-label">Average</span><span class="kv-value">${detail.average_record_ms === null ? '-' : esc(formatDuration(detail.average_record_ms))}</span></div>
          <div class="kv-row"><span class="kv-label">Longest</span><span class="kv-value">${detail.longest_ms === null ? '-' : esc(formatDuration(detail.longest_ms))}</span></div>
          <div class="kv-row"><span class="kv-label">First record</span><span class="kv-value">${esc(fmtDateTime(detail.first_record_ms))}</span></div>
          <div class="kv-row"><span class="kv-label">Last record</span><span class="kv-value">${esc(fmtDateTime(detail.last_record_ms))}</span></div>
        </div>
        <div class="section-title">Consistency</div>
        <div class="kv-card">
          <div class="kv-row"><span class="kv-label">Longest streak</span><span class="kv-value">${esc(plural(detail.streak_longest_days, 'day'))}</span></div>
          <div class="kv-row"><span class="kv-label">Current streak</span><span class="kv-value">${esc(plural(detail.streak_current_days, 'day'))}</span></div>
          <div class="kv-row"><span class="kv-label">Days tracked</span><span class="kv-value">${esc(plural(detail.days_tracked, 'day'))}</span></div>
        </div>
      </div>`;

    root.querySelector('[data-back]').addEventListener('click', () => {
      window.location.hash = '#/statistics';
    });
    root.querySelectorAll('[data-nav]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (btn.disabled) return;
        const delta = Number(btn.dataset.nav);
        const next = state.position + delta;
        if (next > 0) return;
        state.position = next;
        load();
      });
    });
    root.querySelector('[data-range-open]').addEventListener('click', () => {
      openRangeChooser({
        range: state.range,
        lastDays: state.lastDays,
        customFrom: state.customFrom,
        customTo: state.customTo,
        onSelect: (selection) => {
          Object.assign(state, selection);
          state.position = 0;
          if (selection.range !== state.range || true) {
            state.period = state.range === 'year' ? 'month' : 'day';
          }
          load();
        },
      });
    });
    root.querySelectorAll('[data-period] button').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.period = btn.dataset.value;
        load();
      });
    });
    root.querySelectorAll('[data-length] button').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.length = Number(btn.dataset.value);
        load();
      });
    });
    bindChart(root.querySelector('[data-chart]'), detail);
  };

  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  await store.refresh();
  await load();

  return {
    reload: load,
  };
}
