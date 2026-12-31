import { api, env } from '../api.js';
import { store } from '../store.js';
import {
  esc, iconHtml, formatDurationSeconds, goalSummary, goalTargetText, backgroundFor, themedColor,
} from '../format.js';
import { showError, toast } from '../ui.js';
import { openTaxonomyManager, openTypesManager } from './editors.js';

const OWNER_FILTER = { 0: 'activity', 1: 'category', 2: 'tag' };
const RANGE_PERIOD_TEXT = { 1: 'Today', 2: 'This week', 3: 'This month', 4: 'This year', 5: 'All time' };

export function goalCardHtml(progress) {
  const g = progress.goal;
  const color = progress.owner_color || '#607D8B';
  const ratio = Number.isFinite(progress.ratio) ? progress.ratio : 0;
  const pct = Math.min(100, Math.max(0, Math.round(ratio * 100)));
  const over = ratio >= 1;
  const stateLabel = g.subtype === 1 ? (progress.reached ? 'At limit' : 'Within limit') : (progress.reached ? 'Reached' : 'In progress');
  const stateClass = progress.reached ? (g.subtype === 1 ? 'limit-hit' : 'reached') : '';
  const current = g.goal_type === 0 ? formatDurationSeconds(progress.current) : String(progress.current);
  const target = goalTargetText(g);
  return `
    <button type="button" class="goal-card" data-goal-filter="${OWNER_FILTER[g.owner_type] || 'activity'}" data-goal-id="${g.owner_id}" title="View statistics">
      <div class="goal-head">
        <div class="goal-icon" style="background:${backgroundFor(color)}">${iconHtml(progress.owner_icon || (g.owner_type === 1 ? 'category' : 'label'))}</div>
        <div class="goal-name">
          ${esc(progress.owner_name)}
          <div class="goal-desc">${esc(goalSummary(g))}</div>
        </div>
        <span class="goal-state ${stateClass}">${stateLabel}</span>
      </div>
      <div class="goal-progress ${over ? 'over' : ''}" style="--goal-color:${themedColor(color)}"><span style="width:${pct}%"></span></div>
      <div class="goal-meta">
        <span>${esc(current)} / ${esc(target)}</span>
        <span>${esc(RANGE_PERIOD_TEXT[g.range] || '')}</span>
      </div>
    </button>`;
}

export function bindGoalClicks(root, { detailBase = '#/statistics/detail' } = {}) {
  root.querySelectorAll('.goal-card').forEach((card) => {
    card.addEventListener('click', () => {
      const filter = card.dataset.goalFilter;
      const id = card.dataset.goalId;
      window.location.hash = `${detailBase}?filter=${filter}&id=${id}`;
    });
  });
}

export async function renderGoals(root) {
  let loadToken = 0;

  const load = async () => {
    const token = ++loadToken;
    try {
      const data = await api('/api/goals', { query: { tz: env.tz } });
      if (token !== loadToken) return;
      render(data.goals || []);
    } catch (err) {
      if (token === loadToken) showError(err);
    }
  };

  const addGoal = async () => {
    const activities = store.sortedTypes();
    const categories = store.state.categories || [];
    const tags = (store.state.tags || []).filter((t) => !t.archived);
    if (!activities.length && !categories.length && !tags.length) {
      toast('Add an activity or category first');
      openTypesManager({ onSaved: load });
      return;
    }
    // Pick an owner kind and item, then open the goal editor.
    const { openGoalEditor } = await import('./editors.js');
    const owners = [
      ...activities.map((t) => ({ ownerType: 0, id: t.id, label: t.name, subtitle: 'Activity' })),
      ...categories.map((c) => ({ ownerType: 1, id: c.id, label: c.name, subtitle: 'Category' })),
      ...tags.map((t) => ({ ownerType: 2, id: t.id, label: t.name, subtitle: 'Tag' })),
    ];
    const { choiceDialog } = await import('../ui.js');
    const picked = await choiceDialog({
      title: 'Add goal to',
      searchable: true,
      options: owners.map((o) => ({ value: `${o.ownerType}:${o.id}`, label: o.label, subtitle: o.subtitle })),
    });
    if (!picked) return;
    const [ownerType, ownerId] = picked.split(':').map(Number);
    const owner = owners.find((o) => o.ownerType === ownerType && o.id === ownerId);
    openGoalEditor({ ownerType, ownerId, ownerName: owner?.label || '', onSaved: load });
  };

  const render = (goals) => {
    const active = goals.filter((g) => true);
    root.innerHTML = `
      <div class="goals-view">
        <div class="row" style="justify-content:space-between;margin-bottom:12px">
          <h1 class="page-title" style="margin:0">Goals</h1>
          <button type="button" class="btn btn-primary btn-sm" data-add-goal>${iconHtml('add')} Add goal</button>
        </div>
        ${active.length
          ? `<div class="goal-list">${active.map(goalCardHtml).join('')}</div>
             <div class="hint-line">Goals are tracked for the current day, week, month, year or all time. Click a goal to view its statistics.</div>`
          : `<div class="empty-block">
               <div class="empty-title">No goals yet</div>
               <div class="empty-sub">Set goals or limits on activities, categories and tags. Goals show progress on the main screen and in statistics.</div>
               <div class="row row-wrap" style="justify-content:center;margin-top:16px">
                 <button type="button" class="btn btn-primary" data-add-goal-empty>${iconHtml('add')} Add goal</button>
                 <button type="button" class="btn" data-manage>${iconHtml('category')} Manage activities and tags</button>
               </div>
             </div>`}
      </div>`;
    bindGoalClicks(root);
    root.querySelectorAll('[data-add-goal], [data-add-goal-empty]').forEach((btn) => btn.addEventListener('click', addGoal));
    const manage = root.querySelector('[data-manage]');
    if (manage) manage.addEventListener('click', () => openTypesManager({ onSaved: load }));
  };

  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  await store.refresh();
  await load();

  return {
    reload: load,
  };
}
