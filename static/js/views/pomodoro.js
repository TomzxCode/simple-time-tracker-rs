import { api, env } from '../api.js';
import { store } from '../store.js';
import { esc, iconHtml, formatCountdown, pad2 } from '../format.js';
import { openSheet, toast, showError } from '../ui.js';

const CYCLE_LABELS = { focus: 'Focus', break: 'Break', long_break: 'Long break' };
const CYCLE_COLORS = { focus: '#ff4081', break: '#26a69a', long_break: '#42a5f5' };

/** Port of the Rust (and Android) pomodoro cycle mapper, used for live ticking. */
export function mapCycle(settings, timeSinceStartMs) {
  const focus = Math.max(0, settings.focus_secs || 0) * 1000;
  const brk = Math.max(0, settings.break_secs || 0) * 1000;
  const long = Math.max(0, settings.long_break_secs || 0) * 1000;
  const n = Math.max(0, settings.periods_until_long_break || 0);
  const period = n > 0 ? focus * n + brk * (n - 1) + long : focus + brk;
  if (period <= 0 || focus + brk <= 0) {
    return { cycleType: 'focus', elapsed: 0, duration: focus, periodIndex: 1 };
  }
  const t = ((timeSinceStartMs % period) + period) % period;
  const short = t % (focus + brk);
  const periodIndex = n > 0 ? Math.min(n, Math.floor(t / (focus + brk)) + 1) : 1;
  if (n > 0) {
    const longStart = period - long;
    if (long > 0 && t >= longStart) {
      return { cycleType: 'long_break', elapsed: t - longStart, duration: long, periodIndex };
    }
    if (short < focus) {
      return { cycleType: 'focus', elapsed: short, duration: focus, periodIndex };
    }
    return { cycleType: 'break', elapsed: short - focus, duration: brk, periodIndex };
  }
  if (t < focus) return { cycleType: 'focus', elapsed: t, duration: focus, periodIndex: 1 };
  return { cycleType: 'break', elapsed: t - focus, duration: brk, periodIndex: 1 };
}

export function openPomodoroSettings({ onSaved } = {}) {
  const p = store.settings.pomodoro || {};
  const state = {
    focus: (p.focus_secs ?? 1500) / 60,
    brk: (p.break_secs ?? 300) / 60,
    long: (p.long_break_secs ?? 900) / 60,
    periods: p.periods_until_long_break ?? 4,
    auto: [...(p.auto_start_type_ids || [])],
  };
  const types = store.sortedTypes();
  openSheet({
    title: 'Pomodoro settings',
    size: 'md',
    body: `
      <div class="field-row">
        <div class="field">
          <label class="field-label" for="pomo-focus">Focus (minutes)</label>
          <input class="input" id="pomo-focus" type="number" min="1" step="0.5" value="${state.focus}">
        </div>
        <div class="field">
          <label class="field-label" for="pomo-break">Break (minutes)</label>
          <input class="input" id="pomo-break" type="number" min="0" step="0.5" value="${state.brk}">
        </div>
      </div>
      <div class="field-row">
        <div class="field">
          <label class="field-label" for="pomo-long">Long break (minutes)</label>
          <input class="input" id="pomo-long" type="number" min="0" step="0.5" value="${state.long}">
        </div>
        <div class="field">
          <label class="field-label" for="pomo-periods">Periods until long break</label>
          <input class="input" id="pomo-periods" type="number" min="0" max="100" step="1" value="${state.periods}">
          <div class="field-hint">0 disables long breaks.</div>
        </div>
      </div>
      <div class="field">
        <span class="field-label">Start pomodoro automatically with</span>
        <div class="chips" data-auto>
          ${types.map((t) => `<button type="button" class="chip ${state.auto.includes(t.id) ? 'selected' : ''}" data-auto-type="${t.id}"><span class="chip-dot" style="background:${t.color}"></span>${esc(t.name)}</button>`).join('') || '<span class="field-hint">No activities</span>'}
        </div>
        <div class="field-hint">Pomodoro starts when one of these activities starts, and stops when none of them is running.</div>
      </div>`,
    footer: `
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      dialog.querySelectorAll('[data-auto-type]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const id = Number(btn.dataset.autoType);
          if (state.auto.includes(id)) state.auto = state.auto.filter((x) => x !== id);
          else state.auto.push(id);
          btn.classList.toggle('selected');
        });
      });
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const focus = Number(dialog.querySelector('#pomo-focus').value);
        const brk = Number(dialog.querySelector('#pomo-break').value);
        const long = Number(dialog.querySelector('#pomo-long').value);
        const periods = Number(dialog.querySelector('#pomo-periods').value);
        if (![focus, brk, long, periods].every((v) => Number.isFinite(v))) {
          toast('Enter valid numbers for all durations', { type: 'error' });
          return;
        }
        if (focus <= 0) {
          toast('Focus time must be greater than zero', { type: 'error' });
          return;
        }
        if (brk < 0 || long < 0 || periods < 0) {
          toast('Durations cannot be negative', { type: 'error' });
          return;
        }
        const pomodoro = {
          focus_secs: Math.round(focus * 60),
          break_secs: Math.round(brk * 60),
          long_break_secs: Math.round(long * 60),
          periods_until_long_break: Math.round(periods),
          auto_start_type_ids: state.auto.filter((id) => store.type(id)),
        };
        try {
          await api('/api/settings', { method: 'PUT', body: { pomodoro } });
          close();
          await store.reload();
          onSaved?.();
        } catch (err) {
          showError(err);
        }
      });
    },
  });
}

export async function renderPomodoro(root) {
  let pomo = store.pomodoro();
  let timer = null;

  const fetchState = async () => {
    try {
      pomo = await api('/api/pomodoro', { query: { tz: env.tz } });
      render();
    } catch (err) {
      showError(err);
    }
  };

  const localCycle = () => {
    const settings = pomo?.settings || store.settings.pomodoro || {};
    if (!pomo?.running) {
      return { cycleType: 'focus', elapsed: 0, duration: Math.max(0, settings.focus_secs || 0) * 1000, periodIndex: 1 };
    }
    const effective = pomo.paused && pomo.paused_at_ms ? pomo.paused_at_ms : Date.now();
    return mapCycle(settings, Math.max(0, effective - pomo.started_at_ms));
  };

  const tick = () => {
    const ring = root.querySelector('[data-ring]');
    if (!ring || !pomo) return;
    const c = localCycle();
    const duration = Math.max(0, c.duration);
    const elapsed = Math.min(Math.max(0, c.elapsed), duration);
    const remaining = Math.max(0, duration - elapsed);
    const R = 88;
    const C = 2 * Math.PI * R;
    const fraction = duration > 0 ? remaining / duration : 1;
    ring.setAttribute('stroke-dasharray', C.toFixed(2));
    ring.setAttribute('stroke-dashoffset', (C * (1 - fraction)).toFixed(2));
    ring.style.stroke = CYCLE_COLORS[c.cycleType];
    const timeEl = root.querySelector('[data-time]');
    if (timeEl) timeEl.textContent = formatCountdown(remaining);
    const unitsEl = root.querySelector('[data-units]');
    if (unitsEl) {
      const totalHours = remaining >= 3600000;
      unitsEl.innerHTML = totalHours ? '<span>h</span><span>m</span><span>s</span>' : '<span>m</span><span>s</span>';
      unitsEl.style.gap = totalHours ? '30px' : '48px';
    }
    const cycleEl = root.querySelector('[data-cycle]');
    if (cycleEl) {
      const label = CYCLE_LABELS[c.cycleType] || 'Focus';
      cycleEl.textContent = pomo.running && pomo.paused ? `${label} (paused)` : label;
    }
    const periodEl = root.querySelector('[data-period]');
    if (periodEl) {
      const n = Math.max(0, pomo.settings?.periods_until_long_break || 0);
      periodEl.textContent = pomo.running && n > 0 ? `${c.periodIndex} / ${n}` : '';
    }
  };

  const action = async (name) => {
    try {
      pomo = await api(`/api/pomodoro/${name}`, { method: 'POST', query: { tz: env.tz } });
      render();
    } catch (err) {
      showError(err);
    }
  };

  const render = () => {
    if (!pomo) {
      root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
      return;
    }
    const running = pomo.running;
    const paused = pomo.paused;
    const primary = !running
      ? { action: 'start', icon: 'play_arrow', label: 'Start', cls: 'accent' }
      : paused
        ? { action: 'resume', icon: 'play_arrow', label: 'Resume', cls: 'accent' }
        : { action: 'pause', icon: 'pause', label: 'Pause', cls: '' };
    root.innerHTML = `
      <div class="pomodoro-view">
        <div class="pomodoro-top" style="width:100%">
          <button type="button" class="back-btn" data-back aria-label="Back to timers" title="Back to timers">${iconHtml('arrow_back')}</button>
          <span class="pomodoro-title">Pomodoro</span>
          <button type="button" class="icon-btn" data-settings aria-label="Pomodoro settings" title="Pomodoro settings">${iconHtml('settings')}</button>
        </div>
        <div class="pomodoro-ring-wrap" data-ring-wrap title="${running ? 'Tap to pause or resume' : 'Tap to start'}">
          <svg class="pomodoro-ring" viewBox="0 0 200 200" aria-hidden="true">
            <circle class="ring-track" cx="100" cy="100" r="88"></circle>
            <circle class="ring-fill" data-ring cx="100" cy="100" r="88"></circle>
          </svg>
          <div class="pomodoro-center">
            <div class="pomodoro-units" data-units><span>m</span><span>s</span></div>
            <div class="pomodoro-time" data-time>00:00</div>
            <div class="pomodoro-cycle" data-cycle>Focus</div>
            <div class="pomodoro-period" data-period></div>
          </div>
        </div>
        <div class="pomodoro-controls">
          <button type="button" class="round-btn" data-action="prev" title="Previous cycle" aria-label="Previous cycle" ${running ? '' : 'disabled'}>${iconHtml('skip_previous')}</button>
          <button type="button" class="round-btn" data-action="restart" title="Restart current cycle" aria-label="Restart current cycle" ${running ? '' : 'disabled'}>${iconHtml('restart_alt')}</button>
          <button type="button" class="round-btn primary ${primary.cls}" data-primary="${primary.action}" title="${primary.label}" aria-label="${primary.label}">${iconHtml(primary.icon)}</button>
          <button type="button" class="round-btn" data-action="next" title="Next cycle" aria-label="Next cycle" ${running ? '' : 'disabled'}>${iconHtml('skip_next')}</button>
          <button type="button" class="round-btn" data-action="stop" title="Stop" aria-label="Stop" ${running ? '' : 'disabled'}>${iconHtml('stop')}</button>
        </div>
        <div class="pomodoro-hint">${running ? (paused ? 'Paused. Resume when ready.' : 'Tap the timer or the pause button to pause.') : 'Start a focus session. Breaks follow automatically.'}</div>
      </div>`;

    root.querySelector('[data-back]').addEventListener('click', () => {
      window.location.hash = '#/timers';
    });
    root.querySelector('[data-settings]').addEventListener('click', () => {
      openPomodoroSettings({ onSaved: fetchState });
    });
    root.querySelectorAll('[data-action]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (!btn.disabled) action(btn.dataset.action);
      });
    });
    root.querySelector('[data-primary]').addEventListener('click', () => action(root.querySelector('[data-primary]').dataset.primary));
    root.querySelector('[data-ring-wrap]').addEventListener('click', () => {
      if (!pomo.running) action('start');
      else if (pomo.paused) action('resume');
      else action('pause');
    });
    tick();
  };

  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  store.setTick(tick);
  // Refresh state so the pomodoro settings and enabled flag are current.
  await store.refresh();
  pomo = store.pomodoro();
  render();
  // Keep in sync with the server every 15 seconds (settings changed elsewhere).
  timer = setInterval(fetchState, 15000);

  return {
    reload: fetchState,
    unmount() {
      if (timer) clearInterval(timer);
      store.setTick(null);
    },
  };
}
