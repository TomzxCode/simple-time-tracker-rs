import { store } from '../store.js';
import { esc, iconHtml, resolveTagStyle, todayStr, addDaysStr } from '../format.js';
import { openSheet, promptDialog, toast, openIconPicker } from '../ui.js';

export function rangeQueryParams(prefs) {
  const query = { range: prefs.range, position: prefs.position || 0 };
  if (prefs.range === 'last') query.days = prefs.lastDays || 10;
  if (prefs.range === 'custom') {
    query.from = prefs.customFrom;
    query.to = prefs.customTo;
  }
  return query;
}

export function excludeString(exclude, filter) {
  return (exclude?.[filter] || []).join(',');
}

function openCustomRangeDialog({ customFrom, customTo, onSelect }) {
  const today = todayStr();
  const from = customFrom || addDaysStr(today, -6);
  const to = customTo || today;
  openSheet({
    title: 'Custom range',
    size: 'sm',
    body: `
      <div class="field-row">
        <div class="field">
          <label class="field-label" for="custom-from">From</label>
          <input class="input" id="custom-from" type="date" value="${esc(from)}" max="${esc(today)}">
        </div>
        <div class="field">
          <label class="field-label" for="custom-to">To</label>
          <input class="input" id="custom-to" type="date" value="${esc(to)}" max="${esc(today)}">
        </div>
      </div>
      <div class="field-hint">Both days are included.</div>`,
    footer: `
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-apply>Apply</button>`,
    onMount({ dialog, close }) {
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-apply]').addEventListener('click', () => {
        const f = dialog.querySelector('#custom-from').value;
        const t = dialog.querySelector('#custom-to').value;
        if (!f || !t) {
          toast('Choose both dates', { type: 'error' });
          return;
        }
        if (t < f) {
          toast('The end date must not be before the start date', { type: 'error' });
          return;
        }
        close();
        onSelect({ range: 'custom', customFrom: f, customTo: t });
      });
    },
  });
}

export function openRangeChooser({ range, lastDays = 10, customFrom, customTo, onSelect }) {
  const options = [
    { value: 'day', label: 'Day', subtitle: 'A single day' },
    { value: 'week', label: 'Week', subtitle: 'Seven days from the first day of the week' },
    { value: 'month', label: 'Month', subtitle: 'A calendar month' },
    { value: 'year', label: 'Year', subtitle: 'A calendar year' },
    { value: 'all', label: 'All time', subtitle: 'Everything ever tracked' },
    { value: 'last', label: `Last ${lastDays} days`, subtitle: 'Ends today' },
    { value: 'custom', label: 'Custom range', subtitle: 'Choose a start and end date' },
  ];
  openSheet({
    title: 'Statistics range',
    size: 'sm',
    body: `<div class="choice-list">
      ${options
        .map(
          (o) => `<button type="button" class="choice-item ${o.value === range ? 'selected' : ''}" data-value="${o.value}">
            <span class="ci-text">${esc(o.label)}<div class="ci-sub">${esc(o.subtitle)}</div></span>
            ${o.value === range ? iconHtml('check') : ''}
          </button>`,
        )
        .join('')}
    </div>`,
    onMount({ dialog, close }) {
      dialog.querySelectorAll('[data-value]').forEach((btn) => {
        btn.addEventListener('click', async () => {
          const value = btn.dataset.value;
          if (value === 'last') {
            close();
            const input = await promptDialog({
              title: 'Last days',
              label: 'Number of days',
              type: 'number',
              value: String(lastDays),
              min: 1,
              max: 3660,
              hint: 'Between 1 and 3660 days, ending today.',
            });
            if (input === null) return;
            const n = Math.round(Number(input));
            if (!Number.isFinite(n) || n < 1) {
              toast('Enter a number of days greater than zero', { type: 'error' });
              return;
            }
            onSelect({ range: 'last', lastDays: Math.min(3660, n) });
          } else if (value === 'custom') {
            close();
            openCustomRangeDialog({ customFrom, customTo, onSelect });
          } else {
            close();
            onSelect({ range: value });
          }
        });
      });
    },
  });
}

export function openChartFilterDialog({ filter, exclude, untrackedVisible, onApply }) {
  let currentFilter = ['activity', 'category', 'tag'].includes(filter) ? filter : 'activity';
  const hidden = {
    activity: [...(exclude?.activity || [])],
    category: [...(exclude?.category || [])],
    tag: [...(exclude?.tag || [])],
  };

  const choicesFor = (f) => {
    const list = [];
    if (f === 'activity') {
      for (const t of store.sortedTypes({ includeHidden: true })) {
        list.push({ id: t.id, name: t.name, icon: t.icon, color: t.color });
      }
      if (untrackedVisible) list.push({ id: -1, name: 'Untracked', icon: 'help', color: '#90A4AE' });
    } else if (f === 'category') {
      for (const c of store.state.categories || []) {
        list.push({ id: c.id, name: c.name, icon: 'category', color: c.color });
      }
      list.push({ id: -2, name: 'Uncategorized', icon: 'help', color: '#90A4AE' });
      if (untrackedVisible) list.push({ id: -1, name: 'Untracked', icon: 'help', color: '#90A4AE' });
    } else {
      for (const t of (store.state.tags || []).filter((tag) => !tag.archived)) {
        const style = resolveTagStyle(t);
        list.push({ id: t.id, name: t.name, icon: style.icon, color: style.color });
      }
      list.push({ id: -2, name: 'Untagged', icon: 'help', color: '#90A4AE' });
      if (untrackedVisible) list.push({ id: -1, name: 'Untracked', icon: 'help', color: '#90A4AE' });
    }
    return list;
  };

  openSheet({
    title: 'Statistics filter',
    subtitle: 'Choose what to group by, and which items to show.',
    size: 'md',
    body: '<div data-filter-body></div>',
    footer: `
      <button type="button" class="btn btn-text btn-sm" data-show-all>Show all</button>
      <button type="button" class="btn btn-text btn-sm" data-hide-all>Hide all</button>
      <span class="spacer"></span>
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-apply>Apply</button>`,
    onMount({ dialog, close }) {
      const body = dialog.querySelector('[data-filter-body]');
      const renderBody = () => {
        const choices = choicesFor(currentFilter);
        const hiddenIds = hidden[currentFilter];
        body.innerHTML = `
          <div class="field">
            <span class="field-label">Group by</span>
            <div class="seg" data-filter-type>
              <button type="button" data-value="activity" class="${currentFilter === 'activity' ? 'active' : ''}">Activity</button>
              <button type="button" data-value="category" class="${currentFilter === 'category' ? 'active' : ''}">Category</button>
              <button type="button" data-value="tag" class="${currentFilter === 'tag' ? 'active' : ''}">Tags</button>
            </div>
          </div>
          <div class="field">
            <span class="field-label">Show in chart and list</span>
            <div data-choices>
              ${choices
                .map(
                  (c) => `<label class="check-row">
                    <input type="checkbox" data-choice="${c.id}" ${hiddenIds.includes(c.id) ? '' : 'checked'}>
                    ${iconHtml(c.icon)}
                    <span>${esc(c.name)}</span>
                  </label>`,
                )
                .join('')}
            </div>
            ${untrackedVisible ? '' : '<div class="field-hint">Untracked time is disabled in settings, so it is not listed.</div>'}
          </div>`;
        body.querySelectorAll('[data-filter-type] button').forEach((btn) => {
          btn.addEventListener('click', () => {
            currentFilter = btn.dataset.value;
            renderBody();
          });
        });
        body.querySelectorAll('[data-choice]').forEach((box) => {
          box.addEventListener('change', () => {
            const id = Number(box.dataset.choice);
            const list = hidden[currentFilter];
            if (box.checked) {
              hidden[currentFilter] = list.filter((x) => x !== id);
            } else if (!list.includes(id)) {
              list.push(id);
            }
          });
        });
      };
      renderBody();
      dialog.querySelector('[data-show-all]').addEventListener('click', () => {
        hidden[currentFilter] = [];
        renderBody();
      });
      dialog.querySelector('[data-hide-all]').addEventListener('click', () => {
        hidden[currentFilter] = choicesFor(currentFilter).map((c) => c.id);
        renderBody();
      });
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-apply]').addEventListener('click', () => {
        close();
        onApply({ filter: currentFilter, exclude: { activity: hidden.activity, category: hidden.category, tag: hidden.tag } });
      });
    },
  });
}
