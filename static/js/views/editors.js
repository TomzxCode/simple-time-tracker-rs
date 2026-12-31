import { api, env } from '../api.js';
import { store } from '../store.js';
import {
  esc, iconHtml, formatDuration, formatTime, toDateTimeLocal, fromDateTimeLocal, backgroundFor,
  themedColor, resolveTagStyle, goalSummary, formatDurationSeconds, compactDuration,
  GOAL_RANGE_NAMES, WEEKDAYS_MONDAY_FIRST, activeDaysText, plural, tagDisplayName,
} from '../format.js';
import {
  openSheet, openIconPicker, swatchesHtml, bindSwatches, renderTagEditor,
  toast, showError, confirmDialog,
} from '../ui.js';

async function refreshAll(onSaved) {
  await store.reload();
  onSaved?.();
}

function previewStyle(color, endColor, angle) {
  return `background:${backgroundFor(color, endColor, angle)}`;
}

// ---------------------------------------------------------------------------
// Goal editor
// ---------------------------------------------------------------------------

export function openGoalEditor({ ownerType, ownerId, ownerName, goal = null, onSaved } = {}) {
  let value = goal ? goal.value : 1800;
  let range = goal ? goal.range : 1;
  let goalType = goal ? goal.goal_type : 0;
  let subtype = goal ? goal.subtype : 0;
  let days = goal ? goal.days_of_week : '1111111';
  const ranges = [1, 2, 3, 4, 5];
  const body = `
    <p class="dialog-text" style="padding-bottom:4px">${esc(ownerName || '')}</p>
    <div class="field">
      <span class="field-label">Period</span>
      <div class="seg" data-range>
        ${ranges.map((r) => `<button type="button" data-value="${r}" class="${r === range ? 'active' : ''}">${GOAL_RANGE_NAMES[r]}</button>`).join('')}
      </div>
    </div>
    <div class="field">
      <span class="field-label">Track</span>
      <div class="seg" data-goal-type>
        <button type="button" data-value="0" class="${goalType === 0 ? 'active' : ''}">Duration</button>
        <button type="button" data-value="1" class="${goalType === 1 ? 'active' : ''}">Count</button>
      </div>
    </div>
    <div class="field">
      <span class="field-label">Type</span>
      <div class="seg" data-subtype>
        <button type="button" data-value="0" class="${subtype === 0 ? 'active' : ''}">Goal</button>
        <button type="button" data-value="1" class="${subtype === 1 ? 'active' : ''}">Limit</button>
      </div>
      <div class="field-hint" data-subtype-hint></div>
    </div>
    <div class="field">
      <label class="field-label" for="goal-value"></label>
      <input class="input" id="goal-value" type="number" min="0" step="any" inputmode="decimal">
      <div class="field-hint">A goal notifies you of progress; a limit warns you when you reach it.</div>
    </div>
    <div class="field">
      <span class="field-label">Active days</span>
      <div class="checkbox-grid">
        ${WEEKDAYS_MONDAY_FIRST.map((d, i) => `<label class="day-pill"><input type="checkbox" data-day="${i}" ${days[i] === '1' ? 'checked' : ''}><span>${d}</span></label>`).join('')}
      </div>
    </div>`;
  openSheet({
    title: goal ? 'Edit goal' : 'Add goal',
    body,
    footer: `
      ${goal ? `<button type="button" class="btn btn-danger" data-delete>${iconHtml('delete')} Delete</button><span class="spacer"></span>` : ''}
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      const valueInput = dialog.querySelector('#goal-value');
      const valueLabel = dialog.querySelector('label[for="goal-value"]');
      const syncValue = () => {
        if (goalType === 0) {
          valueLabel.textContent = 'Goal duration (minutes)';
          valueInput.step = 'any';
          valueInput.min = '1';
          valueInput.value = Math.round((value / 60) * 100) / 100;
        } else {
          valueLabel.textContent = 'Goal count (records)';
          valueInput.step = '1';
          valueInput.min = '1';
          valueInput.value = Math.max(1, Math.round(value));
        }
        dialog.querySelector('[data-subtype-hint]').textContent = subtype === 0
          ? 'Shown as reached once the target is met.'
          : 'Shown as reached once the limit is hit.';
      };
      const wireSeg = (selector, setter) => {
        dialog.querySelectorAll(`${selector} button`).forEach((btn) => {
          btn.addEventListener('click', () => {
            const raw = Number(btn.dataset.value);
            dialog.querySelectorAll(`${selector} button`).forEach((b) => b.classList.toggle('active', b === btn));
            setter(raw);
            syncValue();
          });
        });
      };
      // Normalize the initial value so switching types does not carry a duration into a count.
      wireSeg('[data-range]', (v) => {
        range = v;
      });
      wireSeg('[data-goal-type]', (v) => {
        goalType = v;
        value = goalType === 0 ? 1800 : 1;
      });
      wireSeg('[data-subtype]', (v) => {
        subtype = v;
      });
      syncValue();

      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const raw = Number(valueInput.value);
        if (!Number.isFinite(raw) || raw <= 0) {
          toast('Enter a target greater than zero.', { type: 'error' });
          return;
        }
        const payloadValue = goalType === 0 ? Math.round(raw * 60) : Math.round(raw);
        let daysStr = '';
        dialog.querySelectorAll('[data-day]').forEach((box) => {
          daysStr += box.checked ? '1' : '0';
        });
        if (!daysStr.includes('1')) {
          toast('Select at least one active day.', { type: 'error' });
          return;
        }
        const payload = {
          owner_type: ownerType,
          owner_id: ownerId,
          range,
          goal_type: goalType,
          subtype,
          value: payloadValue,
          days_of_week: daysStr,
        };
        try {
          if (goal) await api(`/api/goals/${goal.id}`, { method: 'PUT', body: payload });
          else await api('/api/goals', { method: 'POST', body: payload });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
      const del = dialog.querySelector('[data-delete]');
      if (del) {
        del.addEventListener('click', async () => {
          const ok = await confirmDialog({
            title: 'Delete goal?',
            message: 'The goal will be removed.',
            confirmLabel: 'Delete',
            danger: true,
          });
          if (!ok) return;
          try {
            await api(`/api/goals/${goal.id}`, { method: 'DELETE' });
            close();
            await refreshAll(onSaved);
          } catch (err) {
            showError(err);
          }
        });
      }
    },
  });
}

/** Goals section used in record type, category and tag editors. */
function goalsSectionHtml(ownerType, ownerId) {
  const goals = store.goalsFor(ownerType, ownerId);
  return `
    <div class="field">
      <span class="field-label">Goals</span>
      <div class="manage-list" data-goals>
        ${goals
          .map(
            (g) => `
          <div class="manage-row" data-goal-row="${g.id}">
            <div class="grow">
              <div class="mr-text">${esc(goalSummary(g))}</div>
              <div class="mr-sub">${esc(activeDaysText(g.days_of_week))}</div>
            </div>
            <button type="button" class="icon-btn" data-edit-goal="${g.id}" title="Edit goal">${iconHtml('edit')}</button>
            <button type="button" class="icon-btn" data-delete-goal="${g.id}" title="Delete goal">${iconHtml('delete')}</button>
          </div>`,
          )
          .join('')}
      </div>
      <button type="button" class="manage-add" data-add-goal>${iconHtml('add')} Add goal</button>
    </div>`;
}

function bindGoalsSection(dialog, ownerType, ownerId, ownerName, rerender) {
  dialog.querySelectorAll('[data-edit-goal]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const goal = store.goalsFor(ownerType, ownerId).find((g) => g.id === Number(btn.dataset.editGoal));
      openGoalEditor({ ownerType, ownerId, ownerName, goal, onSaved: rerender });
    });
  });
  dialog.querySelectorAll('[data-delete-goal]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await api(`/api/goals/${Number(btn.dataset.deleteGoal)}`, { method: 'DELETE' });
        await refreshAll(rerender);
      } catch (err) {
        showError(err);
      }
    });
  });
  const add = dialog.querySelector('[data-add-goal]');
  if (add) {
    add.addEventListener('click', () => openGoalEditor({ ownerType, ownerId, ownerName, onSaved: rerender }));
  }
}

// ---------------------------------------------------------------------------
// Record type (activity) editor
// ---------------------------------------------------------------------------

export function openTypeEditor(typeOrNull, { onSaved } = {}) {
  const original = typeOrNull ? store.type(typeOrNull.id) || typeOrNull : null;
  const state = {
    icon: original?.icon || '',
    color: original?.color || '#673AB7',
    endColor: original?.end_color || null,
    gradient: !!original?.end_color,
    gradientAngle: original?.gradient_angle ?? 135,
    categoryIds: [...(original?.category_ids || [])],
    defaultTagIds: [...(original?.default_tag_ids || [])],
  };

  const buildBody = () => {
    const categories = store.state.categories || [];
    const selectable = original ? store.selectableTags(original.id) : (store.state.tags || []).filter((t) => !t.archived);
    const defaultCandidates = selectable.filter((t) => !t.archived);
    return `
      <div class="picker-preview">
        <button type="button" class="icon-preview" data-icon-btn title="Choose icon" style="${previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle)}">${iconHtml(state.icon) || iconHtml('add')}</button>
        <div class="grow">
          <div class="field" style="margin-bottom:8px">
            <label class="field-label" for="type-name">Name</label>
            <input class="input" id="type-name" maxlength="100" value="${esc(original?.name || '')}" placeholder="Activity name" autofocus>
          </div>
          <button type="button" class="btn btn-sm" data-icon-btn>${iconHtml('emoji_objects')} Choose icon</button>
        </div>
      </div>

      <div class="field">
        <span class="field-label">Color</span>
        <div data-swatches>${swatchesHtml(state.color, { customId: 'type-color' })}</div>
      </div>
      <div class="field">
        <label class="check-row" style="padding:2px 0"><input type="checkbox" data-gradient ${state.gradient ? 'checked' : ''}><span>Gradient</span></label>
        <div data-gradient-row style="display:${state.gradient ? 'grid' : 'none'};grid-template-columns:1fr 110px;gap:10px;margin-top:6px">
          <div>
            <span class="field-label">End color</span>
            <div data-end-swatches>${swatchesHtml(state.endColor || '#455A64', { customId: 'type-end-color' })}</div>
          </div>
          <div>
            <label class="field-label" for="type-angle">Angle</label>
            <input class="input" id="type-angle" type="number" min="0" max="360" value="${state.gradientAngle}">
          </div>
        </div>
      </div>

      <div class="field">
        <span class="field-label">Categories</span>
        <div class="chips" data-categories>
          ${categories.length
            ? categories.map((c) => `<button type="button" class="chip ${state.categoryIds.includes(c.id) ? 'selected' : ''}" data-category="${c.id}"><span class="chip-dot" style="background:${c.color}"></span>${esc(c.name)}</button>`).join('')
            : '<span class="field-hint">No categories added</span>'}
        </div>
      </div>

      <div class="field">
        <span class="field-label">Default tags</span>
        <div class="chips" data-default-tags>
          ${defaultCandidates.length
            ? defaultCandidates.map((t) => `<button type="button" class="chip ${state.defaultTagIds.includes(t.id) ? 'selected' : ''}" data-default-tag="${t.id}">${esc(t.name)}</button>`).join('')
            : '<span class="field-hint">No record tags added</span>'}
        </div>
        <div class="field-hint">Assigned automatically when a timer starts for this activity.</div>
      </div>

      <div class="field-row">
        <div class="field">
          <label class="field-label" for="type-duration">Default duration (minutes)</label>
          <input class="input" id="type-duration" type="number" min="0" max="1440" step="1" value="${original ? Math.round(original.default_duration_secs / 60) : 0}">
          <div class="field-hint">Above zero, a click tracks the activity instantly.</div>
        </div>
        <div class="field">
          <label class="field-label" for="type-note">Note</label>
          <input class="input" id="type-note" maxlength="200" value="${esc(original?.note || '')}" placeholder="Optional">
        </div>
      </div>

      <div class="field">
        <label class="check-row" style="padding:2px 0"><input type="checkbox" data-hidden ${original?.hidden ? 'checked' : ''}><span>Hide from the main screen</span></label>
      </div>

      ${original ? goalsSectionHtml(0, original.id) : '<div class="field-hint">Save the activity to add goals to it.</div>'}`;
  };

  const footer = `
    ${original ? `<button type="button" class="btn btn-danger" data-delete>${iconHtml('delete')} Delete</button>` : ''}
    <span class="spacer"></span>
    <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
    <button type="button" class="btn btn-primary" data-save>Save</button>`;

  const sheet = openSheet({
    title: original ? 'Edit activity' : 'Add activity',
    size: 'lg',
    body: buildBody(),
    footer,
    onMount({ dialog, body, close }) {
      const bindAll = () => {
        // Icon buttons
        dialog.querySelectorAll('[data-icon-btn]').forEach((btn) => {
          btn.addEventListener('click', () => {
            openIconPicker(state.icon, async (icon) => {
              state.icon = icon;
              const preview = dialog.querySelector('.icon-preview');
              if (preview) {
                preview.style.cssText = previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle);
                preview.innerHTML = iconHtml(icon) || iconHtml('add');
              }
            });
          });
        });
        // Swatches
        const mainSwatches = dialog.querySelector('[data-swatches]');
        const refreshMain = bindSwatches(mainSwatches, (hex) => {
          state.color = hex;
          const preview = dialog.querySelector('.icon-preview');
          if (preview) preview.style.cssText = previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle);
        });
        const endSwatches = dialog.querySelector('[data-end-swatches]');
        const refreshEnd = bindSwatches(endSwatches, (hex) => {
          state.endColor = hex;
          const preview = dialog.querySelector('.icon-preview');
          if (preview) preview.style.cssText = previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle);
        });
        refreshMain(state.color);
        refreshEnd(state.endColor || '#455A64');

        const gradientBox = dialog.querySelector('[data-gradient]');
        gradientBox.addEventListener('change', () => {
          state.gradient = gradientBox.checked;
          if (state.gradient && !state.endColor) state.endColor = '#455A64';
          dialog.querySelector('[data-gradient-row]').style.display = state.gradient ? 'grid' : 'none';
          const preview = dialog.querySelector('.icon-preview');
          if (preview) preview.style.cssText = previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle);
        });
        const angleInput = dialog.querySelector('#type-angle');
        angleInput.addEventListener('input', () => {
          state.gradientAngle = Number(angleInput.value) || 0;
          const preview = dialog.querySelector('.icon-preview');
          if (preview) preview.style.cssText = previewStyle(state.color, state.gradient ? state.endColor : null, state.gradientAngle);
        });

        // Categories and default tags
        dialog.querySelectorAll('[data-category]').forEach((btn) => {
          btn.addEventListener('click', () => {
            const id = Number(btn.dataset.category);
            if (state.categoryIds.includes(id)) state.categoryIds = state.categoryIds.filter((c) => c !== id);
            else state.categoryIds.push(id);
            btn.classList.toggle('selected');
          });
        });
        dialog.querySelectorAll('[data-default-tag]').forEach((btn) => {
          btn.addEventListener('click', () => {
            const id = Number(btn.dataset.defaultTag);
            if (state.defaultTagIds.includes(id)) state.defaultTagIds = state.defaultTagIds.filter((t) => t !== id);
            else state.defaultTagIds.push(id);
            btn.classList.toggle('selected');
          });
        });
      };

      bindAll();
      if (original) {
        bindGoalsSection(dialog, 0, original.id, original.name, () => store.reload());
      }

      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const name = dialog.querySelector('#type-name')?.value?.trim() || dialog.querySelector('#type-name').value.trim();
        if (!name) {
          toast('Choose a name', { type: 'error' });
          return;
        }
        const durationMinutes = Number(dialog.querySelector('#type-duration').value || 0);
        if (!Number.isFinite(durationMinutes) || durationMinutes < 0) {
          toast('Default duration must not be negative', { type: 'error' });
          return;
        }
        const payload = {
          name,
          icon: state.icon,
          color: state.color,
          end_color: state.gradient ? state.endColor : null,
          gradient_angle: state.gradient ? Math.round(state.gradientAngle) : null,
          hidden: dialog.querySelector('[data-hidden]').checked,
          default_duration_secs: Math.round(durationMinutes * 60),
          note: dialog.querySelector('#type-note').value.trim(),
          category_ids: state.categoryIds,
          tag_ids: original?.tag_ids || [],
          default_tag_ids: state.defaultTagIds,
        };
        try {
          if (original) await api(`/api/record-types/${original.id}`, { method: 'PUT', body: payload });
          else await api('/api/record-types', { method: 'POST', body: payload });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });

      const del = dialog.querySelector('[data-delete]');
      if (del) {
        del.addEventListener('click', async () => {
          const ok = await confirmDialog({
            title: 'Delete activity?',
            message: `All records of <strong>${esc(original.name)}</strong> will also be deleted. This cannot be undone.`,
            confirmLabel: 'Delete',
            danger: true,
          });
          if (!ok) return;
          try {
            await api(`/api/record-types/${original.id}`, { method: 'DELETE' });
            close();
            await refreshAll(onSaved);
          } catch (err) {
            showError(err);
          }
        });
      }
    },
  });
  return sheet;
}

// ---------------------------------------------------------------------------
// Category editor
// ---------------------------------------------------------------------------

export function openCategoryEditor(categoryOrNull, { onSaved } = {}) {
  const original = categoryOrNull ? store.category(categoryOrNull.id) || categoryOrNull : null;
  let color = original?.color || '#673AB7';
  openSheet({
    title: original ? 'Edit category' : 'Add category',
    body: `
      <div class="field">
        <label class="field-label" for="cat-name">Name</label>
        <input class="input" id="cat-name" maxlength="100" value="${esc(original?.name || '')}" placeholder="Category name" autofocus>
      </div>
      <div class="field">
        <span class="field-label">Color</span>
        <div data-swatches>${swatchesHtml(color, { customId: 'cat-color' })}</div>
      </div>
      <div class="field">
        <label class="field-label" for="cat-note">Note</label>
        <input class="input" id="cat-note" maxlength="200" value="${esc(original?.note || '')}" placeholder="Optional">
      </div>
      ${original ? goalsSectionHtml(1, original.id) : ''}`,
    footer: `
      ${original ? `<button type="button" class="btn btn-danger" data-delete>${iconHtml('delete')} Delete</button>` : ''}
      <span class="spacer"></span>
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      bindSwatches(dialog.querySelector('[data-swatches]'), (hex) => {
        color = hex;
      });
      if (original) bindGoalsSection(dialog, 1, original.id, original.name, () => store.reload());
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const name = dialog.querySelector('#cat-name').value.trim();
        if (!name) {
          toast('Choose a name', { type: 'error' });
          return;
        }
        const payload = { name, color, note: dialog.querySelector('#cat-note').value.trim() };
        try {
          if (original) await api(`/api/categories/${original.id}`, { method: 'PUT', body: payload });
          else await api('/api/categories', { method: 'POST', body: payload });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
      const del = dialog.querySelector('[data-delete]');
      if (del) {
        del.addEventListener('click', async () => {
          const ok = await confirmDialog({
            title: 'Delete category?',
            message: `Activities assigned to <strong>${esc(original.name)}</strong> will become uncategorized.`,
            confirmLabel: 'Delete',
            danger: true,
          });
          if (!ok) return;
          try {
            await api(`/api/categories/${original.id}`, { method: 'DELETE' });
            close();
            await refreshAll(onSaved);
          } catch (err) {
            showError(err);
          }
        });
      }
    },
  });
}

// ---------------------------------------------------------------------------
// Record tag editor
// ---------------------------------------------------------------------------

export function openTagEditor(tagOrNull, { onSaved } = {}) {
  const original = tagOrNull ? store.tag(tagOrNull.id) || tagOrNull : null;
  const state = {
    icon: original?.icon || '',
    color: original?.color || '#009688',
    iconColorSource: original?.icon_color_source || 0,
    valueType: original?.value_type || 0,
    typeIds: [...(original?.record_type_ids || [])],
  };
  openSheet({
    title: original ? 'Edit record tag' : 'Add record tag',
    size: 'md',
    body: `
      <div class="picker-preview">
        <button type="button" class="icon-preview" data-icon-btn style="background:${themedColor(state.color)}">${iconHtml(state.icon) || iconHtml('label')}</button>
        <div class="grow">
          <label class="field-label" for="tag-name">Name</label>
          <input class="input" id="tag-name" maxlength="100" value="${esc(original?.name || '')}" placeholder="Tag name" autofocus>
        </div>
      </div>
      <div class="field">
        <span class="field-label">Color</span>
        <div data-swatches>${swatchesHtml(state.color, { customId: 'tag-color' })}</div>
      </div>
      <div class="field">
        <span class="field-label">Activities</span>
        <div class="chips" data-types>
          ${store.sortedTypes().map((t) => `<button type="button" class="chip ${state.typeIds.includes(t.id) ? 'selected' : ''}" data-type="${t.id}"><span class="chip-dot" style="background:${t.color}"></span>${esc(t.name)}</button>`).join('') || '<span class="field-hint">No activities</span>'}
        </div>
        <div class="field-hint" data-types-hint></div>
      </div>
      <div class="field">
        <span class="field-label">Icon color</span>
        <div class="chips" data-source>
          <button type="button" class="chip ${state.iconColorSource === 0 ? 'selected' : ''}" data-source-btn="0">Tag color</button>
          ${store.sortedTypes().map((t) => `<button type="button" class="chip ${state.iconColorSource === t.id ? 'selected' : ''}" data-source-btn="${t.id}"><span class="chip-dot" style="background:${t.color}"></span>${esc(t.name)}</button>`).join('')}
        </div>
        <div class="field-hint">Take the color and icon from an activity, or use the tag's own.</div>
      </div>
      <div class="field">
        <span class="field-label">Value</span>
        <div class="seg" data-value-type>
          <button type="button" data-value="0" class="${state.valueType === 0 ? 'active' : ''}">No value</button>
          <button type="button" data-value="1" class="${state.valueType === 1 ? 'active' : ''}">Numeric value</button>
        </div>
        <div data-suffix-row style="display:${state.valueType === 1 ? 'block' : 'none'};margin-top:10px">
          <label class="field-label" for="tag-suffix">Suffix</label>
          <input class="input" id="tag-suffix" maxlength="20" value="${esc(original?.value_suffix || '')}" placeholder="e.g. /10, pages, km">
        </div>
      </div>
      <div class="field">
        <label class="field-label" for="tag-note">Note</label>
        <input class="input" id="tag-note" maxlength="200" value="${esc(original?.note || '')}" placeholder="Optional">
      </div>
      ${original ? goalsSectionHtml(2, original.id) : ''}`,
    footer: `
      ${original ? `<button type="button" class="btn btn-danger" data-delete>${iconHtml('delete')} Delete</button>` : ''}
      <span class="spacer"></span>
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      const preview = dialog.querySelector('.icon-preview');
      const updatePreview = () => {
        const source = state.iconColorSource ? store.type(state.iconColorSource) : null;
        preview.style.background = themedColor(source ? source.color : state.color);
        preview.innerHTML = iconHtml(source?.icon || state.icon || (source ? '' : 'label')) || iconHtml('label');
      };
      dialog.querySelector('[data-icon-btn]').addEventListener('click', () => {
        openIconPicker(state.icon, (icon) => {
          state.icon = icon;
          updatePreview();
        });
      });
      bindSwatches(dialog.querySelector('[data-swatches]'), (hex) => {
        state.color = hex;
        updatePreview();
      });
      const updateHint = () => {
        dialog.querySelector('[data-types-hint]').textContent = state.typeIds.length === 0
          ? 'Common: can be assigned to records of any activity.'
          : 'Typed: can only be assigned to records of the selected activities.';
      };
      updateHint();
      dialog.querySelectorAll('[data-type]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const id = Number(btn.dataset.type);
          if (state.typeIds.includes(id)) {
            state.typeIds = state.typeIds.filter((t) => t !== id);
            if (state.iconColorSource === id) state.iconColorSource = 0;
          } else {
            state.typeIds.push(id);
          }
          btn.classList.toggle('selected');
          updateHint();
        });
      });
      dialog.querySelectorAll('[data-source-btn]').forEach((btn) => {
        btn.addEventListener('click', () => {
          state.iconColorSource = Number(btn.dataset.sourceBtn);
          dialog.querySelectorAll('[data-source-btn]').forEach((b) => b.classList.toggle('selected', b === btn));
          updatePreview();
        });
      });
      dialog.querySelectorAll('[data-value-type] button').forEach((btn) => {
        btn.addEventListener('click', () => {
          state.valueType = Number(btn.dataset.value);
          dialog.querySelectorAll('[data-value-type] button').forEach((b) => b.classList.toggle('active', b === btn));
          dialog.querySelector('[data-suffix-row]').style.display = state.valueType === 1 ? 'block' : 'none';
        });
      });
      if (original) {
        bindGoalsSection(dialog, 2, original.id, original.name, () => store.reload());
      }
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const name = dialog.querySelector('#tag-name').value.trim();
        if (!name) {
          toast('Choose a name', { type: 'error' });
          return;
        }
        const payload = {
          name,
          icon: state.icon,
          color: state.color,
          icon_color_source: state.iconColorSource,
          note: dialog.querySelector('#tag-note').value.trim(),
          value_type: state.valueType,
          value_suffix: state.valueType === 1 ? dialog.querySelector('#tag-suffix').value.trim() : '',
          record_type_ids: state.typeIds,
        };
        try {
          if (original) await api(`/api/tags/${original.id}`, { method: 'PUT', body: payload });
          else await api('/api/tags', { method: 'POST', body: payload });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
      const del = dialog.querySelector('[data-delete]');
      if (del) {
        del.addEventListener('click', async () => {
          const ok = await confirmDialog({
            title: 'Delete record tag?',
            message: `Records tagged with <strong>${esc(original.name)}</strong> will become untagged.`,
            confirmLabel: 'Delete',
            danger: true,
          });
          if (!ok) return;
          try {
            await api(`/api/tags/${original.id}`, { method: 'DELETE' });
            close();
            await refreshAll(onSaved);
          } catch (err) {
            showError(err);
          }
        });
      }
    },
  });
}

// ---------------------------------------------------------------------------
// Record editor (add, edit, running edit)
// ---------------------------------------------------------------------------

export function openRecordEditor({ record = null, running = null, defaults = {}, onSaved } = {}) {
  if (running) return openRunningEditor(running.type_id, { onSaved });
  const types = store.sortedTypes();
  if (!types.length) {
    toast('Add an activity first', { type: 'info' });
    openTypeEditor(null, { onSaved });
    return null;
  }
  const now = Date.now();
  const floorMinute = Math.floor(now / 60000) * 60000;
  let typeId = record?.type_id || defaults.type_id || types[0].id;
  if (!types.some((t) => t.id === typeId) && !(record && store.type(typeId))) {
    typeId = types[0].id;
  }
  let start = record?.time_started ?? defaults.start ?? (floorMinute - 15 * 60000);
  let end = record?.time_ended ?? defaults.end ?? now;
  let tags = (record?.tags || []).map((t) => ({ ...t }));
  let comment = record?.comment || '';

  const activityChoices = () => {
    const list = [...types];
    const current = store.type(typeId);
    if (record && current && current.archived && !list.some((t) => t.id === current.id)) list.push(current);
    return list;
  };
  const renderChoices = () => activityChoices()
    .map((t) => `<button type="button" class="chip ${t.id === typeId ? 'selected' : ''}" data-type="${t.id}"><span class="chip-dot" style="background:${t.color}"></span>${esc(t.name)}${t.archived ? ' (archived)' : ''}</button>`)
    .join('');

  openSheet({
    title: record ? 'Edit record' : 'Add record',
    size: 'md',
    body: `
      <div class="field">
        <span class="field-label">Activity</span>
        <div class="chips" data-types>${renderChoices()}</div>
      </div>
      <div class="field-row">
        <div class="field">
          <label class="field-label" for="rec-start">Start</label>
          <input class="input" id="rec-start" type="datetime-local" step="1" value="${toDateTimeLocal(start)}">
        </div>
        <div class="field">
          <label class="field-label" for="rec-end">End</label>
          <input class="input" id="rec-end" type="datetime-local" step="1" value="${toDateTimeLocal(end)}">
        </div>
      </div>
      <div class="row" style="justify-content:space-between;margin:-4px 0 12px">
        <span class="muted">Duration: <strong data-duration style="color:var(--text)"></strong></span>
        <button type="button" class="btn btn-text btn-sm" data-end-now>End: now</button>
      </div>
      <div class="field">
        <label class="field-label" for="rec-comment">Comment</label>
        <input class="input" id="rec-comment" maxlength="500" value="${esc(comment)}" placeholder="Add a comment">
      </div>
      <div class="field">
        <span class="field-label">Tags</span>
        <div data-tags></div>
      </div>`,
    footer: `
      ${record ? `<button type="button" class="btn btn-danger" data-delete title="Delete record">${iconHtml('delete')} <span class="hide-xs">Delete</span></button>
        <button type="button" class="btn btn-ghost" data-duplicate title="Create a copy">${iconHtml('content_copy')}</button>
        <button type="button" class="btn btn-ghost" data-continue title="Remove this record and start tracking now">${iconHtml('play_arrow')} Continue</button>` : ''}
      <span class="spacer"></span>
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      const startInput = dialog.querySelector('#rec-start');
      const endInput = dialog.querySelector('#rec-end');
      const durationEl = dialog.querySelector('[data-duration]');
      const tagsHost = dialog.querySelector('[data-tags]');
      const commentInput = dialog.querySelector('#rec-comment');
      const updateDuration = () => {
        const ms = end - start;
        durationEl.textContent = ms > 0 ? formatDuration(ms) : 'Invalid range';
        durationEl.style.color = ms > 0 ? '' : 'var(--negative)';
      };
      const editor = renderTagEditor(tagsHost, {
        typeId,
        tags,
        onChange: (next) => {
          tags = next;
        },
      });
      startInput.addEventListener('change', () => {
        const value = fromDateTimeLocal(startInput.value);
        if (value === null) return;
        start = value;
        if (end <= start) {
          end = start + 60000;
          endInput.value = toDateTimeLocal(end);
        }
        updateDuration();
      });
      endInput.addEventListener('change', () => {
        const value = fromDateTimeLocal(endInput.value);
        if (value === null) return;
        end = value;
        updateDuration();
      });
      dialog.querySelector('[data-end-now]').addEventListener('click', () => {
        end = Date.now();
        endInput.value = toDateTimeLocal(end);
        updateDuration();
      });
      dialog.querySelectorAll('[data-type]').forEach((btn) => {
        btn.addEventListener('click', () => {
          typeId = Number(btn.dataset.type);
          dialog.querySelectorAll('[data-type]').forEach((b) => b.classList.toggle('selected', b === btn));
          editor.setTags(tags);
        });
      });
      updateDuration();

      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      const payload = () => ({
        type_id: typeId,
        time_started: Math.floor(start / 1000) * 1000,
        time_ended: Math.floor(end / 1000) * 1000,
        comment: commentInput.value.trim(),
        tags,
      });
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        const body = payload();
        if (body.time_ended <= body.time_started) {
          toast('End time must be after start time', { type: 'error' });
          return;
        }
        try {
          if (record) await api(`/api/records/${record.id}`, { method: 'PUT', body });
          else await api('/api/records', { method: 'POST', body });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });

      if (record) {
        dialog.querySelector('[data-delete]').addEventListener('click', async () => {
          try {
            await api(`/api/records/${record.id}`, { method: 'DELETE' });
            close();
            await refreshAll(onSaved);
            toast('Record removed', {
              actionLabel: 'Undo',
              onAction: async () => {
                try {
                  await api('/api/records', {
                    method: 'POST',
                    body: {
                      type_id: record.type_id,
                      time_started: record.time_started,
                      time_ended: record.time_ended,
                      comment: record.comment,
                      tags: record.tags,
                    },
                  });
                  await refreshAll(onSaved);
                } catch (err) {
                  showError(err);
                }
              },
            });
          } catch (err) {
            showError(err);
          }
        });
        dialog.querySelector('[data-duplicate]').addEventListener('click', async () => {
          try {
            await api(`/api/records/${record.id}/duplicate`, { method: 'POST' });
            close();
            await refreshAll(onSaved);
            toast('Record duplicated');
          } catch (err) {
            showError(err);
          }
        });
        dialog.querySelector('[data-continue]').addEventListener('click', async () => {
          try {
            const outcome = await api(`/api/records/${record.id}/continue`, { method: 'POST', query: { tz: env.tz } });
            close();
            await refreshAll(onSaved);
            if (!outcome.started) toast(outcome.reason || 'Could not continue the record', { type: 'error' });
          } catch (err) {
            showError(err);
          }
        });
      }
    },
  });
  return true;
}

export function openRunningEditor(typeId, { onSaved } = {}) {
  const running = store.runningFor(typeId) || store.running().find((r) => r.type_id === typeId);
  const type = store.type(typeId);
  if (!running || !type) {
    toast('Running activity not found', { type: 'error' });
    return;
  }
  let tags = running.tags.map((t) => ({ ...t }));
  openSheet({
    title: 'Edit running activity',
    body: `
      <div class="detail-banner" style="background:${backgroundFor(type.color, type.end_color, type.gradient_angle)}">
        ${iconHtml(type.icon)}<span>${esc(type.name)}</span>
      </div>
      <div class="field">
        <label class="field-label" for="run-comment">Comment</label>
        <input class="input" id="run-comment" maxlength="500" value="${esc(running.comment)}" placeholder="Add a comment" autofocus>
      </div>
      <div class="field">
        <span class="field-label">Tags</span>
        <div data-tags></div>
      </div>`,
    footer: `
      <button type="button" class="btn btn-danger" data-remove title="Stop without saving the time">${iconHtml('delete')} Remove</button>
      <span class="spacer"></span>
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn" data-stop>${iconHtml('stop')} Stop</button>
      <button type="button" class="btn btn-primary" data-save>Save</button>`,
    onMount({ dialog, close }) {
      const commentInput = dialog.querySelector('#run-comment');
      renderTagEditor(dialog.querySelector('[data-tags]'), {
        typeId,
        tags,
        onChange: (next) => {
          tags = next;
        },
      });
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      dialog.querySelector('[data-save]').addEventListener('click', async () => {
        try {
          await api(`/api/running/${typeId}`, { method: 'PUT', body: { comment: commentInput.value.trim(), tags } });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
      dialog.querySelector('[data-stop]').addEventListener('click', async () => {
        try {
          await api(`/api/running/${typeId}`, { method: 'PUT', body: { comment: commentInput.value.trim(), tags } });
          await api(`/api/record-types/${typeId}/stop`, { method: 'POST', query: { tz: env.tz }, body: {} });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
      dialog.querySelector('[data-remove]').addEventListener('click', async () => {
        const ok = await confirmDialog({
          title: 'Remove running activity?',
          message: 'The timer will stop and its time will not be saved.',
          confirmLabel: 'Remove',
          danger: true,
        });
        if (!ok) return;
        try {
          await api(`/api/running/${typeId}`, { method: 'DELETE' });
          close();
          await refreshAll(onSaved);
        } catch (err) {
          showError(err);
        }
      });
    },
  });
}

// ---------------------------------------------------------------------------
// Start dialog when the activity has selectable tags
// ---------------------------------------------------------------------------

export function openStartDialog(type, onStarted) {
  let tags = store.defaultTags(type.id).map((t) => ({ tag_id: t.id, value: null }));
  openSheet({
    title: `Start ${type.name}`,
    size: 'sm',
    body: `
      <div class="field">
        <label class="field-label" for="start-comment">Comment</label>
        <input class="input" id="start-comment" maxlength="500" placeholder="Optional" autofocus>
      </div>
      <div class="field">
        <span class="field-label">Tags</span>
        <div data-tags></div>
      </div>`,
    footer: `
      <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
      <button type="button" class="btn btn-primary" data-start>${iconHtml('play_arrow')} Start</button>`,
    onMount({ dialog, close }) {
      renderTagEditor(dialog.querySelector('[data-tags]'), {
        typeId: type.id,
        tags,
        onChange: (next) => {
          tags = next;
        },
      });
      dialog.querySelector('[data-cancel]').addEventListener('click', close);
      const submit = async () => {
        try {
          await api(`/api/record-types/${type.id}/start`, {
            method: 'POST',
            query: { tz: env.tz },
            body: { comment: dialog.querySelector('#start-comment').value.trim(), tags },
          });
          close();
          await onStarted?.();
        } catch (err) {
          showError(err);
        }
      };
      dialog.querySelector('[data-start]').addEventListener('click', submit);
      dialog.querySelector('#start-comment').addEventListener('keydown', (event) => {
        if (event.key === 'Enter') {
          event.preventDefault();
          submit();
        }
      });
    },
  });
}

// ---------------------------------------------------------------------------
// Managers: activities, categories and tags
// ---------------------------------------------------------------------------

export function openTypesManager({ onSaved } = {}) {
  const sheet = openSheet({
    title: 'Activities',
    size: 'md',
    body: '<div data-manager></div>',
    onMount({ dialog }) {
      const host = dialog.querySelector('[data-manager]');
      const render = () => {
        const types = store.types({ includeArchived: false, includeHidden: true })
          .slice()
          .sort((a, b) => a.sort_order - b.sort_order || a.id - b.id);
        host.innerHTML = `
          <div class="manage-list">
            ${types
              .map(
                (t, index) => `
              <div class="manage-row">
                <button type="button" class="mr-swatch" data-edit="${t.id}" style="background:${backgroundFor(t.color, t.end_color, t.gradient_angle)};border:none;cursor:pointer" title="Edit">${iconHtml(t.icon) || iconHtml('edit')}</button>
                <div class="grow">
                  <div class="mr-text">${esc(t.name)}${t.hidden ? ' <span class="mr-sub">(hidden)</span>' : ''}</div>
                  <div class="mr-sub">${t.category_ids.length ? esc(t.category_ids.map((id) => store.category(id)?.name).filter(Boolean).join(', ')) : 'No category'}${t.default_duration_secs ? ` &middot; instant ${Math.round(t.default_duration_secs / 60)}m` : ''}</div>
                </div>
                <button type="button" class="icon-btn" data-up="${index}" title="Move up" ${index === 0 ? 'disabled' : ''}>${iconHtml('arrow_upward')}</button>
                <button type="button" class="icon-btn" data-down="${index}" title="Move down" ${index === types.length - 1 ? 'disabled' : ''}>${iconHtml('arrow_downward')}</button>
                <button type="button" class="icon-btn" data-edit="${t.id}" title="Edit">${iconHtml('edit')}</button>
                <button type="button" class="icon-btn" data-archive="${t.id}" title="Archive">${iconHtml('archive')}</button>
              </div>`,
              )
              .join('') || '<p class="dialog-text">No activities yet.</p>'}
          </div>
          <button type="button" class="manage-add" data-add>${iconHtml('add')} Add activity</button>`;
        host.querySelectorAll('[data-edit]').forEach((btn) => {
          btn.addEventListener('click', () => openTypeEditor(store.type(Number(btn.dataset.edit)), { onSaved: render }));
        });
        host.querySelectorAll('[data-archive]').forEach((btn) => {
          btn.addEventListener('click', async () => {
            try {
              await api(`/api/record-types/${Number(btn.dataset.archive)}/archive`, { method: 'POST', query: { tz: env.tz } });
              await refreshAll(render);
              toast('Activity archived');
            } catch (err) {
              showError(err);
            }
          });
        });
        const move = async (from, to) => {
          if (to < 0 || to >= types.length) return;
          const ids = types.map((t) => t.id);
          [ids[from], ids[to]] = [ids[to], ids[from]];
          try {
            await api('/api/record-types/reorder', { method: 'POST', body: { ids } });
            await refreshAll(render);
          } catch (err) {
            showError(err);
          }
        };
        host.querySelectorAll('[data-up]').forEach((btn) => btn.addEventListener('click', () => move(Number(btn.dataset.up), Number(btn.dataset.up) - 1)));
        host.querySelectorAll('[data-down]').forEach((btn) => btn.addEventListener('click', () => move(Number(btn.dataset.down), Number(btn.dataset.down) + 1)));
        host.querySelector('[data-add]').addEventListener('click', () => openTypeEditor(null, { onSaved: render }));
      };
      render();
    },
  });
  return sheet;
}

export function openTaxonomyManager({ onSaved, initialTab = 'categories' } = {}) {
  let tab = initialTab;
  const sheet = openSheet({
    title: 'Categories and tags',
    size: 'md',
    body: `
      <div class="tab-row">
        <button type="button" data-tab="categories">Categories</button>
        <button type="button" data-tab="tags">Record tags</button>
      </div>
      <div data-manager></div>`,
    onMount({ dialog }) {
      const host = dialog.querySelector('[data-manager]');
      const render = () => {
        dialog.querySelectorAll('[data-tab]').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
        if (tab === 'categories') {
          const categories = store.state.categories || [];
          host.innerHTML = `
            <p class="dialog-text">Assign the same category to different activities to view their grouped statistics.</p>
            <div class="manage-list">
              ${categories.map((c) => `
                <div class="manage-row">
                  <button type="button" class="mr-swatch" data-edit-cat="${c.id}" style="background:${themedColor(c.color)};border:none;cursor:pointer">${iconHtml('category')}</button>
                  <div class="grow"><div class="mr-text">${esc(c.name)}</div>${c.note ? `<div class="mr-sub">${esc(c.note)}</div>` : ''}</div>
                  <button type="button" class="icon-btn" data-edit-cat="${c.id}" title="Edit">${iconHtml('edit')}</button>
                  <button type="button" class="icon-btn" data-del-cat="${c.id}" title="Delete">${iconHtml('delete')}</button>
                </div>`).join('') || '<p class="dialog-text">No categories yet.</p>'}
            </div>
            <button type="button" class="manage-add" data-add-cat>${iconHtml('add')} Add category</button>`;
          host.querySelectorAll('[data-edit-cat]').forEach((btn) => btn.addEventListener('click', () => openCategoryEditor(store.category(Number(btn.dataset.editCat)), { onSaved: render })));
          host.querySelectorAll('[data-del-cat]').forEach((btn) => btn.addEventListener('click', async () => {
            const category = store.category(Number(btn.dataset.delCat));
            const ok = await confirmDialog({ title: 'Delete category?', message: `Activities assigned to <strong>${esc(category.name)}</strong> will become uncategorized.`, confirmLabel: 'Delete', danger: true });
            if (!ok) return;
            try {
              await api(`/api/categories/${category.id}`, { method: 'DELETE' });
              await refreshAll(render);
            } catch (err) {
              showError(err);
            }
          }));
          host.querySelector('[data-add-cat]').addEventListener('click', () => openCategoryEditor(null, { onSaved: render }));
        } else {
          const tags = (store.state.tags || []).filter((t) => !t.archived);
          host.innerHTML = `
            <p class="dialog-text">Assign different tags to records to differentiate between them. Tags can carry a numeric value such as mood or pages read.</p>
            <div class="manage-list">
              ${tags.map((t) => {
                const style = resolveTagStyle(t);
                const restriction = t.record_type_ids.length
                  ? `Only: ${t.record_type_ids.map((id) => store.type(id)?.name).filter(Boolean).join(', ')}`
                  : 'Common';
                return `
                <div class="manage-row">
                  <button type="button" class="mr-swatch" data-edit-tag="${t.id}" style="background:${themedColor(style.color)};border:none;cursor:pointer">${iconHtml(style.icon) || iconHtml('label')}</button>
                  <div class="grow">
                    <div class="mr-text">${esc(t.name)}${t.value_type === 1 ? ` <span class="mr-sub">(value${t.value_suffix ? ` ${esc(t.value_suffix)}` : ''})</span>` : ''}</div>
                    <div class="mr-sub">${esc(restriction)}</div>
                  </div>
                  <button type="button" class="icon-btn" data-edit-tag="${t.id}" title="Edit">${iconHtml('edit')}</button>
                  <button type="button" class="icon-btn" data-archive-tag="${t.id}" title="Archive">${iconHtml('archive')}</button>
                </div>`;
              }).join('') || '<p class="dialog-text">No record tags yet.</p>'}
            </div>
            <button type="button" class="manage-add" data-add-tag>${iconHtml('add')} Add record tag</button>`;
          host.querySelectorAll('[data-edit-tag]').forEach((btn) => btn.addEventListener('click', () => openTagEditor(store.tag(Number(btn.dataset.editTag)), { onSaved: render })));
          host.querySelectorAll('[data-archive-tag]').forEach((btn) => btn.addEventListener('click', async () => {
            try {
              await api(`/api/tags/${Number(btn.dataset.archiveTag)}/archive`, { method: 'POST' });
              await refreshAll(render);
              toast('Tag archived');
            } catch (err) {
              showError(err);
            }
          }));
          host.querySelector('[data-add-tag]').addEventListener('click', () => openTagEditor(null, { onSaved: render }));
        }
      };
      dialog.querySelectorAll('[data-tab]').forEach((btn) => {
        btn.addEventListener('click', () => {
          tab = btn.dataset.tab;
          render();
        });
      });
      render();
    },
    onClose() {
      onSaved?.();
    },
  });
  return sheet;
}

export function openArchiveDialog({ onSaved } = {}) {
  openSheet({
    title: 'Archive',
    size: 'md',
    body: '<div data-archive><div class="loading"><div class="spinner"></div></div></div>',
    onMount({ dialog }) {
      const host = dialog.querySelector('[data-archive]');
      const render = async () => {
        try {
          const data = await api('/api/archive', { query: { tz: env.tz } });
          const types = data.record_types || [];
          const tags = data.tags || [];
          host.innerHTML = `
            <p class="dialog-text">Archived activities and tags keep their history. Restore them, or delete them permanently.</p>
            <div class="section-title" style="margin-top:6px">Activities</div>
            <div class="manage-list">
              ${types.map((t) => `
                <div class="manage-row">
                  <div class="mr-swatch" style="background:${backgroundFor(t.color, t.end_color, t.gradient_angle)}">${iconHtml(t.icon)}</div>
                  <div class="grow">
                    <div class="mr-text">${esc(t.name)}</div>
                    <div class="mr-sub">${plural(data.record_counts?.[t.id] || 0, 'record')} &middot; deleting removes its records</div>
                  </div>
                  <button type="button" class="btn btn-sm" data-restore-type="${t.id}">Restore</button>
                  <button type="button" class="icon-btn" data-delete-type="${t.id}" title="Delete permanently">${iconHtml('delete')}</button>
                </div>`).join('') || '<p class="dialog-text">No archived activities.</p>'}
            </div>
            <div class="section-title">Record tags</div>
            <div class="manage-list">
              ${tags.map((t) => `
                <div class="manage-row">
                  <div class="mr-swatch" style="background:${themedColor(resolveTagStyle(t).color)}">${iconHtml(resolveTagStyle(t).icon) || iconHtml('label')}</div>
                  <div class="grow">
                    <div class="mr-text">${esc(t.name)}</div>
                    <div class="mr-sub">${plural(data.tagged_counts?.[t.id] || 0, 'tagged record')} &middot; deleting untags them</div>
                  </div>
                  <button type="button" class="btn btn-sm" data-restore-tag="${t.id}">Restore</button>
                  <button type="button" class="icon-btn" data-delete-tag="${t.id}" title="Delete permanently">${iconHtml('delete')}</button>
                </div>`).join('') || '<p class="dialog-text">No archived tags.</p>'}
            </div>`;
          host.querySelectorAll('[data-restore-type]').forEach((btn) => btn.addEventListener('click', async () => {
            try {
              await api(`/api/record-types/${Number(btn.dataset.restoreType)}/restore`, { method: 'POST' });
              await refreshAll(render);
              toast('Activity restored');
            } catch (err) {
              showError(err);
            }
          }));
          host.querySelectorAll('[data-restore-tag]').forEach((btn) => btn.addEventListener('click', async () => {
            try {
              await api(`/api/tags/${Number(btn.dataset.restoreTag)}/restore`, { method: 'POST' });
              await refreshAll(render);
              toast('Tag restored');
            } catch (err) {
              showError(err);
            }
          }));
          host.querySelectorAll('[data-delete-type]').forEach((btn) => btn.addEventListener('click', async () => {
            const ok = await confirmDialog({ title: 'Delete activity permanently?', message: 'All records of this activity will also be deleted. This action cannot be undone.', confirmLabel: 'Delete', danger: true });
            if (!ok) return;
            try {
              await api(`/api/record-types/${Number(btn.dataset.deleteType)}`, { method: 'DELETE' });
              await refreshAll(render);
              toast('Activity deleted');
            } catch (err) {
              showError(err);
            }
          }));
          host.querySelectorAll('[data-delete-tag]').forEach((btn) => btn.addEventListener('click', async () => {
            const ok = await confirmDialog({ title: 'Delete tag permanently?', message: 'All records tagged with this tag will become untagged. This action cannot be undone.', confirmLabel: 'Delete', danger: true });
            if (!ok) return;
            try {
              await api(`/api/tags/${Number(btn.dataset.deleteTag)}`, { method: 'DELETE' });
              await refreshAll(render);
              toast('Tag deleted');
            } catch (err) {
              showError(err);
            }
          }));
        } catch (err) {
          showError(err);
          host.innerHTML = `<p class="dialog-text">Could not load the archive.</p>`;
        }
      };
      render();
    },
    onClose() {
      onSaved?.();
    },
  });
}
