import { api, env } from '../api.js';
import { store } from '../store.js';
import {
  esc, iconHtml, formatDuration, formatTime, wallBackground, backgroundFor, weekdayIndexMon,
  todayStr, activeDaysText, goalTargetText,
} from '../format.js';
import { openTypeEditor, openRunningEditor, openStartDialog } from './editors.js';
import { toast, showError, choiceDialog, tagPillsHtml } from '../ui.js';

/** Daily goals of an activity that apply to the current weekday. */
function activeDailyGoals(typeId) {
  const weekday = weekdayIndexMon(todayStr());
  return store
    .goalsFor(0, typeId)
    .filter((g) => g.range === 1 && g.days_of_week[weekday] === '1');
}

function goalProgress(goal) {
  const progress = store.todayProgress(goal.owner_id);
  const current = goal.goal_type === 0 ? progress.duration_secs : progress.count;
  return { current, reached: current >= goal.value };
}

function cardBadges(typeId) {
  const goals = activeDailyGoals(typeId);
  if (!goals.length) return '';
  const goalEntries = goals.filter((g) => g.subtype === 0);
  const limitEntries = goals.filter((g) => g.subtype === 1);
  let html = '';
  if (goalEntries.length && goalEntries.every((g) => goalProgress(g).reached)) {
    html += `<span class="badge-check" title="Goal reached">${iconHtml('check')}</span>`;
  }
  if (limitEntries.some((g) => goalProgress(g).reached)) {
    html += `<span class="badge-limit" title="Limit reached"></span>`;
  }
  return html;
}

function runningGoalHtml(typeId) {
  const goals = activeDailyGoals(typeId);
  if (!goals.length) return '';
  const goalEntries = goals.filter((g) => g.subtype === 0);
  const limitEntries = goals.filter((g) => g.subtype === 1);
  const limitHit = limitEntries.some((g) => goalProgress(g).reached);
  const goalReached = goalEntries.length > 0 && goalEntries.every((g) => goalProgress(g).reached);
  const title = goals
    .map((g) => `${goalTargetText(g)} ${g.subtype === 1 ? 'limit' : 'goal'}`)
    .join(', ');
  if (limitHit) return `<span class="entry-goal limit hit" title="${esc(title)}">day ${iconHtml('error')}</span>`;
  if (goalReached) return `<span class="entry-goal" title="${esc(title)}">day ${iconHtml('check_circle')}</span>`;
  return `<span class="entry-goal" title="${esc(title)}">day</span>`;
}

export async function renderTimers(root) {
  let editMode = false;
  let busy = false;

  const startType = async (type) => {
    if (busy) return;
    if (editMode) {
      openTypeEditor(type, { onSaved: () => store.reload() });
      return;
    }
    // Activities that accept tags open a small dialog to pick them and a comment.
    if (store.selectableTags(type.id).length > 0) {
      openStartDialog(type, async () => {
        await store.reload();
      });
      return;
    }
    busy = true;
    try {
      const outcome = await api(`/api/record-types/${type.id}/start`, { method: 'POST', query: { tz: env.tz }, body: {} });
      if (!outcome.started) toast(outcome.reason || 'Could not start the timer', { type: 'error' });
      await store.reload();
    } catch (err) {
      showError(err);
    } finally {
      busy = false;
    }
  };

  const stopType = async (typeId) => {
    if (busy) return;
    busy = true;
    try {
      const outcome = await api(`/api/record-types/${typeId}/stop`, { method: 'POST', query: { tz: env.tz }, body: {} });
      await store.reload();
      if (outcome.discarded) toast('The timer was shorter than the ignore threshold and was not saved');
    } catch (err) {
      showError(err);
    } finally {
      busy = false;
    }
  };

  const chooseRepeatMode = async () => {
    const mode = store.settings.repeat_button_mode || 'last';
    const picked = await choiceDialog({
      title: 'Repeat button mode',
      value: mode,
      options: [
        { value: 'last', label: 'Repeat last record', subtitle: 'Starts the activity of the most recent record' },
        { value: 'before_last', label: 'Repeat record before last', subtitle: 'Starts the activity of the second most recent record' },
      ],
    });
    if (picked && picked !== mode) {
      try {
        await api('/api/settings', { method: 'PUT', body: { repeat_button_mode: picked } });
        await store.reload();
      } catch (err) {
        showError(err);
      }
    }
  };

  const repeatLast = async () => {
    if (busy) return;
    const mode = store.settings.repeat_button_mode || 'last';
    if (editMode) {
      await chooseRepeatMode();
      return;
    }
    busy = true;
    try {
      const outcome = await api('/api/repeat', { method: 'POST', query: { tz: env.tz }, body: { mode } });
      if (!outcome.started) toast(outcome.reason || 'Nothing to repeat', { type: 'error' });
      await store.reload();
    } catch (err) {
      showError(err);
    } finally {
      busy = false;
    }
  };

  const addDefaults = async () => {
    try {
      const result = await api('/api/presets/default', { method: 'POST' });
      await store.reload();
      toast(result.created.length ? `Added ${result.created.length} default activities` : 'Default activities already exist');
    } catch (err) {
      showError(err);
    }
  };

  const loadDemo = async () => {
    try {
      const result = await api('/api/demo', { method: 'POST', query: { tz: env.tz } });
      await store.reload();
      toast(`Loaded sample data: ${result.records_created} records`);
    } catch (err) {
      showError(err);
    }
  };

  const render = () => {
    const types = store.sortedTypes({ includeHidden: false });
    const allTypes = store.types({ includeArchived: false, includeHidden: true });
    const running = store.running().slice().sort((a, b) => b.time_started - a.time_started);
    const settings = store.settings;
    const runningCards = running
      .map((r) => {
        const type = store.type(r.type_id);
        if (!type) return '';
        const title = r.comment ? `${type.name} - ${r.comment}` : type.name;
        return `
          <div class="entry-card running-card" data-running="${type.id}" style="background:${wallBackground(type)}" role="button" tabindex="0" title="Click to stop tracking">
            <div class="entry-icon">${iconHtml(type.icon)}</div>
            <div class="entry-main">
              <div class="entry-title">${esc(title)}</div>
              <div class="entry-meta">${esc(formatTime(r.time_started))}</div>
              ${r.tags.length ? `<div class="entry-tags">${tagPillsHtml(r.tags)}</div>` : ''}
            </div>
            <div class="entry-right">
              <div class="entry-duration" data-live-since="${r.time_started}">${esc(formatDuration(store.now - r.time_started))}</div>
              ${runningGoalHtml(type.id)}
            </div>
            <button type="button" class="entry-edit" data-edit-running="${type.id}" title="Edit running activity" aria-label="Edit running activity">${iconHtml('edit')}</button>
          </div>`;
      })
      .join('');

    let runningHtml = '';
    if (runningCards) {
      runningHtml = `<div class="running-list">${runningCards}</div>
        <div class="hint-line">Click on card to stop tracking</div>`;
    } else if (allTypes.length && types.length) {
      runningHtml = '<div class="hint-line">Click on activity to start tracking</div>';
    }

    let bodyHtml = '';
    if (!allTypes.length) {
      bodyHtml = `
        <div class="empty-block" style="padding-top:34px">
          <div class="empty-title">To start tracking, add activities or load the default presets.</div>
          <div class="empty-sub">Activities are the things you want to track: work, reading, exercise, and so on.</div>
          <div class="row row-wrap" style="justify-content:center;margin-top:18px">
            <button type="button" class="btn btn-primary" data-empty-add>${iconHtml('add')} Add activity</button>
            <button type="button" class="btn" data-empty-defaults>${iconHtml('auto_awesome')} Add default presets</button>
            <button type="button" class="btn btn-ghost" data-empty-demo>Load sample data</button>
          </div>
        </div>`;
    } else {
      const cards = types
        .map((type) => {
          const isRunning = store.isRunning(type.id);
          return `
            <button type="button" class="type-card ${isRunning ? 'is-running' : ''}" data-action="type" data-id="${type.id}" style="${isRunning ? '' : `background:${wallBackground(type)}`}" aria-label="${esc(type.name)}" title="${esc(type.name)}">
              ${iconHtml(type.icon)}
              <span class="type-card-name">${esc(type.name)}</span>
              ${cardBadges(type.id)}
            </button>`;
        })
        .join('');
      const special = [];
      if (settings.show_repeat_button) {
        special.push(`<button type="button" class="type-card is-special" data-action="repeat" title="Repeat a previous record (right-click or long press to change mode)">${iconHtml('repeat')}<span class="type-card-name">Repeat</span></button>`);
      }
      if (settings.enable_pomodoro) {
        const pomo = store.pomodoro();
        special.push(`<button type="button" class="type-card is-special" data-action="pomodoro" title="Pomodoro timer">${iconHtml('timer')}<span class="type-card-name">Pomodoro</span>${pomo?.running ? '<span class="badge-limit" title="Pomodoro is running"></span>' : ''}</button>`);
      }
      special.push(`<button type="button" class="type-card is-special" data-action="add" title="Add activity">${iconHtml('add')}<span class="type-card-name">Add</span></button>`);
      const hiddenNote = allTypes.length > types.length
        ? `<div class="hint-line" style="padding-top:2px">${allTypes.length - types.length} hidden ${allTypes.length - types.length === 1 ? 'activity is' : 'activities are'} not shown on the main screen</div>`
        : '';
      bodyHtml = `
        <div class="type-grid ${settings.cards_per_row <= 3 ? 'cards-row' : ''}" data-grid>
          ${cards}
          ${special.join('')}
        </div>
        ${hiddenNote}
        <div class="hint-line" style="display:flex;justify-content:center;align-items:center;gap:8px">
          <button type="button" class="mode-toggle ${editMode ? 'active' : ''}" data-edit-mode title="When enabled, clicking a card edits it instead of starting it">${iconHtml(editMode ? 'check' : 'edit')} ${editMode ? 'Editing: click a card to edit' : 'Right-click or long press to edit'}</button>
        </div>`;
    }

    root.innerHTML = `
      <div class="timers-view">
        ${runningHtml}
        ${bodyHtml}
      </div>`;

    const bindCard = (card) => {
      const action = card.dataset.action;
      if (action === 'type') {
        const type = store.type(Number(card.dataset.id));
        if (!type) return;
        if (store.isRunning(type.id)) stopType(type.id);
        else startType(type);
      } else if (action === 'repeat') {
        repeatLast();
      } else if (action === 'pomodoro') {
        window.location.hash = '#/pomodoro';
      } else if (action === 'add') {
        openTypeEditor(null, { onSaved: () => store.reload() });
      }
    };
    const editCard = (card) => {
      const action = card.dataset.action;
      if (action === 'type') {
        const type = store.type(Number(card.dataset.id));
        if (type) openTypeEditor(type, { onSaved: () => store.reload() });
      } else if (action === 'repeat') {
        chooseRepeatMode();
      }
    };

    root.querySelectorAll('[data-running]').forEach((card) => {
      card.addEventListener('click', (event) => {
        if (event.target.closest('[data-edit-running]')) return;
        stopType(Number(card.dataset.running));
      });
      card.addEventListener('keydown', (event) => {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          stopType(Number(card.dataset.running));
        }
      });
      card.addEventListener('contextmenu', (event) => {
        event.preventDefault();
        openRunningEditor(Number(card.dataset.running), { onSaved: () => store.reload() });
      });
    });
    root.querySelectorAll('[data-edit-running]').forEach((btn) => {
      btn.addEventListener('click', (event) => {
        event.stopPropagation();
        openRunningEditor(Number(btn.dataset.editRunning), { onSaved: () => store.reload() });
      });
    });

    const emptyAdd = root.querySelector('[data-empty-add]');
    if (emptyAdd) emptyAdd.addEventListener('click', () => openTypeEditor(null, { onSaved: () => store.reload() }));
    const emptyDefaults = root.querySelector('[data-empty-defaults]');
    if (emptyDefaults) emptyDefaults.addEventListener('click', addDefaults);
    const emptyDemo = root.querySelector('[data-empty-demo]');
    if (emptyDemo) emptyDemo.addEventListener('click', loadDemo);

    const modeBtn = root.querySelector('[data-edit-mode]');
    if (modeBtn) {
      modeBtn.addEventListener('click', () => {
        editMode = !editMode;
        render();
      });
    }

    const grid = root.querySelector('[data-grid]');
    if (grid) {
      let pressTimer = null;
      let longPressed = false;
      let pressedCard = null;
      const cancelPress = () => {
        if (pressTimer) clearTimeout(pressTimer);
        pressTimer = null;
      };
      grid.addEventListener('pointerdown', (event) => {
        const card = event.target.closest('.type-card');
        if (!card || event.button === 2) return;
        pressedCard = card;
        longPressed = false;
        cancelPress();
        pressTimer = setTimeout(() => {
          longPressed = true;
          editCard(card);
          if (navigator.vibrate) {
            try { navigator.vibrate(15); } catch { /* ignore */ }
          }
        }, 550);
      });
      grid.addEventListener('pointerup', cancelPress);
      grid.addEventListener('pointercancel', cancelPress);
      grid.addEventListener('pointerleave', cancelPress);
      grid.addEventListener('pointermove', (event) => {
        if (pressedCard && !pressedCard.contains(event.target)) cancelPress();
      });
      grid.addEventListener('contextmenu', (event) => {
        const card = event.target.closest('.type-card');
        if (!card) return;
        event.preventDefault();
        longPressed = true;
        editCard(card);
      });
      grid.addEventListener('click', (event) => {
        const card = event.target.closest('.type-card');
        if (!card) return;
        if (longPressed) {
          longPressed = false;
          return;
        }
        bindCard(card);
      });
    }
  };

  const tick = () => {
    root.querySelectorAll('[data-live-since]').forEach((el) => {
      const since = Number(el.dataset.liveSince);
      el.textContent = formatDuration(Date.now() - since);
    });
  };

  render();
  store.setTick(tick);
  return {
    reload: render,
    unmount() {
      store.setTick(null);
    },
  };
}
