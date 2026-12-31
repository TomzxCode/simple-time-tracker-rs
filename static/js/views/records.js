import { api, env } from '../api.js';
import { store } from '../store.js';
import {
  esc, iconHtml, formatDuration, formatTime, formatDayTitle, todayStr, addDaysStr, weekdayShort,
  dayOfMonth, monthShortOf, parseDateStr, wallBackground, untrackedColor, dateStr, pad2,
} from '../format.js';
import { openRecordEditor, openRunningEditor } from './editors.js';
import { openStartDialog } from './editors.js';
import { showError, tagPillsHtml, toast } from '../ui.js';

export async function renderRecords(root, params) {
  let date = params.get('date') || todayStr();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) date = todayStr();
  let data = null;
  let loadToken = 0;

  const updateHash = () => {
    const hash = date === todayStr() ? '#/records' : `#/records?date=${date}`;
    history.replaceState(null, '', hash);
  };

  const setDate = (newDate) => {
    date = newDate;
    updateHash();
    load();
  };

  const load = async () => {
    const token = ++loadToken;
    try {
      const result = await api('/api/records', { query: { date, tz: env.tz } });
      if (token !== loadToken) return;
      data = result;
      render();
    } catch (err) {
      if (token === loadToken) showError(err);
    }
  };

  const addRecord = (defaults = {}) => {
    openRecordEditor({ defaults: { date, ...defaults }, onSaved: load });
  };

  const recordCard = (record) => {
    const type = store.type(record.type_id);
    if (!type) return '';
    const startStr = dateStr(record.time_started);
    const endStr = dateStr(record.time_ended);
    const endLabel = startStr !== endStr ? `${formatTime(record.time_ended)} (${monthShortOf(endStr)} ${dayOfMonth(endStr)})` : formatTime(record.time_ended);
    return `
      <button type="button" class="entry-card" data-record="${record.id}" style="background:${wallBackground(type)}">
        <div class="entry-icon">${iconHtml(type.icon)}</div>
        <div class="entry-main">
          <div class="entry-title">${esc(type.name)}${type.archived ? ' <span class="entry-meta">(archived)</span>' : ''}</div>
          <div class="entry-meta">${esc(formatTime(record.time_started))} - ${esc(endLabel)}</div>
          ${record.comment ? `<div class="entry-comment">${esc(record.comment)}</div>` : ''}
          ${record.tags.length ? `<div class="entry-tags">${tagPillsHtml(record.tags)}</div>` : ''}
        </div>
        <div class="entry-right">
          <div class="entry-duration">${esc(formatDuration(record.time_ended - record.time_started))}</div>
        </div>
      </button>`;
  };

  const runningCard = (running) => {
    const type = store.type(running.type_id);
    if (!type) return '';
    const endStr = dateStr(Date.now());
    const startStr = dateStr(running.time_started);
    const endLabel = startStr !== endStr ? `now (${monthShortOf(endStr)} ${dayOfMonth(endStr)})` : 'now';
    return `
      <button type="button" class="entry-card running-record" data-running="${type.id}" style="background:${wallBackground(type)}">
        <div class="entry-icon">${iconHtml(type.icon)}</div>
        <div class="entry-main">
          <div class="entry-title">${esc(type.name)}</div>
          <div class="entry-meta">${esc(formatTime(running.time_started))} - ${esc(endLabel)}</div>
          ${running.comment ? `<div class="entry-comment">${esc(running.comment)}</div>` : ''}
          ${running.tags.length ? `<div class="entry-tags">${tagPillsHtml(running.tags)}</div>` : ''}
        </div>
        <div class="entry-right">
          <div class="entry-duration" data-live-since="${running.time_started}">${esc(formatDuration(Date.now() - running.time_started))}</div>
        </div>
      </button>`;
  };

  const untrackedCard = (from, to) => `
    <button type="button" class="entry-card untracked" data-untracked="${from}-${to}" style="background:${untrackedColor()}">
      <div class="entry-icon">${iconHtml('help')}</div>
      <div class="entry-main">
        <div class="entry-title">Untracked</div>
        <div class="entry-meta">${esc(formatTime(from))} - ${esc(formatTime(to))}</div>
      </div>
      <div class="entry-right">
        <div class="entry-duration">${esc(formatDuration(to - from))}</div>
      </div>
    </button>`;

  const render = () => {
    const today = todayStr();
    if (!data) {
      root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
      return;
    }
    const isToday = data.date === today;
    const viewDate = data.date;

    // Seven day strip with the selected day as the third cell.
    const stripStart = addDaysStr(viewDate, -2);
    const cells = [];
    let prevMonth = null;
    for (let i = 0; i < 7; i += 1) {
      const ds = addDaysStr(stripStart, i);
      const month = monthShortOf(ds);
      const showMonth = prevMonth === null || month !== prevMonth || ds === viewDate;
      prevMonth = month;
      cells.push(`
        <button type="button" class="day-cell ${ds === viewDate ? 'selected' : ''}" data-day="${ds}" aria-label="${esc(ds)}">
          ${showMonth ? `<span class="dc-month">${esc(month)}</span>` : ''}
          <span class="dc-weekday">${esc(weekdayShort(ds))}</span>
          <span class="dc-day">${dayOfMonth(ds)}</span>
          ${ds === today ? '<span class="dc-dot"></span>' : ''}
        </button>`);
    }

    const items = [];
    for (const record of data.records || []) {
      items.push({ start: record.time_started, end: record.time_ended, html: recordCard(record), kind: 'record' });
    }
    for (const running of data.running || []) {
      items.push({ start: running.time_started, end: Date.now(), html: runningCard(running), kind: 'running' });
    }
    for (const gap of data.untracked || []) {
      items.push({ start: gap[0], end: gap[1], html: untrackedCard(gap[0], gap[1]), kind: 'untracked' });
    }
    items.sort((a, b) => b.start - a.start || b.end - a.end);

    const trackedMs = (data.records || []).reduce((sum, r) => sum + Math.max(0, r.time_ended - r.time_started), 0)
      + (data.running || []).reduce((sum, r) => sum + Math.max(0, Date.now() - r.time_started), 0);

    const listHtml = items.length
      ? `<div class="records-list">${items.map((i) => i.html).join('')}</div>
         <div class="hint-line">Click on record to edit</div>`
      : `<div class="empty-block">
           <div class="empty-title">Records will be shown here</div>
           <div class="empty-sub">Nothing was tracked on this day. Use the + button to add a record manually.</div>
         </div>`;

    root.innerHTML = `
      <div class="records-view">
        <div class="date-header">
          <button type="button" class="icon-btn" data-nav="-1" aria-label="Previous day" title="Previous day">${iconHtml('chevron_left')}</button>
          <div class="date-title">
            <button type="button" class="date-title-btn" title="Pick a date">
              ${iconHtml('calendar_month')}
              <span>${esc(formatDayTitle(viewDate))}</span>
              <input type="date" data-date-input value="${viewDate}" aria-label="Select date">
            </button>
            ${viewDate !== today ? '<button type="button" class="today-btn" data-today>Today</button>' : ''}
          </div>
          <button type="button" class="icon-btn" data-nav="1" aria-label="Next day" title="Next day">${iconHtml('chevron_right')}</button>
        </div>
        <div class="day-strip" role="tablist" aria-label="Days">${cells.join('')}</div>
        <div class="records-header-row">
          <span class="records-total">${trackedMs > 0 ? `Tracked: ${esc(formatDuration(trackedMs))}` : ''}</span>
          <span class="records-total">${data.untracked?.length ? `Untracked: ${esc(formatDuration(data.untracked.reduce((s, g) => s + (g[1] - g[0]), 0)))}` : ''}</span>
        </div>
        ${listHtml}
        <button type="button" class="fab" data-add aria-label="Add record" title="Add record">${iconHtml('add')}</button>
      </div>`;

    root.querySelectorAll('[data-nav]').forEach((btn) => {
      btn.addEventListener('click', () => setDate(addDaysStr(viewDate, Number(btn.dataset.nav))));
    });
    root.querySelectorAll('[data-day]').forEach((btn) => {
      btn.addEventListener('click', () => setDate(btn.dataset.day));
    });
    const dateInput = root.querySelector('[data-date-input]');
    if (dateInput) {
      dateInput.addEventListener('change', () => {
        if (dateInput.value) setDate(dateInput.value);
      });
    }
    const todayBtn = root.querySelector('[data-today]');
    if (todayBtn) todayBtn.addEventListener('click', () => setDate(todayStr()));
    root.querySelector('[data-add]').addEventListener('click', () => addRecord());

    root.querySelectorAll('[data-record]').forEach((card) => {
      card.addEventListener('click', () => {
        const record = data.records.find((r) => r.id === Number(card.dataset.record));
        if (record) openRecordEditor({ record, onSaved: load });
      });
    });
    root.querySelectorAll('[data-running]').forEach((card) => {
      card.addEventListener('click', () => {
        openRunningEditor(Number(card.dataset.running), { onSaved: load });
      });
    });
    root.querySelectorAll('[data-untracked]').forEach((card) => {
      card.addEventListener('click', () => {
        const [from, to] = card.dataset.untracked.split('-').map(Number);
        addRecord({ start: from, end: to });
      });
    });
  };

  const tick = () => {
    root.querySelectorAll('[data-live-since]').forEach((el) => {
      el.textContent = formatDuration(Date.now() - Number(el.dataset.liveSince));
    });
  };

  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  store.setTick(tick);
  // Wait for fresh state so renamed activities show up immediately.
  await store.refresh();
  await load();

  return {
    reload: load,
    unmount() {
      store.setTick(null);
    },
  };
}
