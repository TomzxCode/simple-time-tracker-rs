import { store } from './store.js';
import { api } from './api.js';
import { esc, iconHtml, backgroundFor, themedColor, formatTagValue, tagDisplayName, resolveTagStyle, formatSecondsOfDay } from './format.js';
import { PALETTE, ICON_GROUPS } from './icons.js';

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

// Toasts live in the top layer (as a manual popover), so they stay readable
// above the backdrop of an open dialog such as the restore sheet.
function popoverSupported(host) {
  return host.hasAttribute('popover') && typeof host.showPopover === 'function';
}

function showToastLayer(host) {
  if (!popoverSupported(host)) return;
  try {
    // Re-show to move the host to the top of the top layer, above a dialog that
    // may have opened while a previous toast was still visible.
    if (host.matches(':popover-open')) host.hidePopover();
    host.showPopover();
  } catch {
    // Ignore: not connected or unsupported state.
  }
}

function hideToastLayerIfEmpty(host) {
  if (!popoverSupported(host) || host.children.length > 0) return;
  try {
    if (host.matches(':popover-open')) host.hidePopover();
  } catch {
    // Ignore.
  }
}

export function toast(message, { type = 'info', actionLabel, onAction, duration } = {}) {
  const host = document.getElementById('toasts');
  if (!host) return;
  const el = document.createElement('div');
  el.className = `toast ${type === 'error' ? 'error' : ''}`;
  el.setAttribute('role', type === 'error' ? 'alert' : 'status');
  el.innerHTML = `<span class="toast-text">${esc(message)}</span>${actionLabel ? `<button type="button">${esc(actionLabel)}</button>` : ''}`;
  let timer = null;
  const remove = () => {
    if (timer) clearTimeout(timer);
    el.remove();
    hideToastLayerIfEmpty(host);
  };
  if (actionLabel) {
    el.querySelector('button').addEventListener('click', () => {
      remove();
      onAction?.();
    });
  }
  host.appendChild(el);
  showToastLayer(host);
  timer = setTimeout(remove, duration ?? (actionLabel ? 7000 : type === 'error' ? 5000 : 3200));
  while (host.children.length > 3) host.firstElementChild.remove();
}

export function showError(error) {
  console.error(error);
  toast(error?.message || String(error), { type: 'error' });
}

// ---------------------------------------------------------------------------
// Sheets and dialogs
// ---------------------------------------------------------------------------

export function openSheet({ title, subtitle = '', body = '', footer = '', size = '', onMount, onClose, className = '' }) {
  const dialog = document.createElement('dialog');
  dialog.className = `sheet ${size ? `sheet-${size}` : ''} ${className}`.trim();
  dialog.innerHTML = `
    <div class="sheet-card" role="document">
      <header class="sheet-header">
        <div class="grow">
          <h2 class="sheet-title">${esc(title)}</h2>
          ${subtitle ? `<p class="sheet-subtitle">${esc(subtitle)}</p>` : ''}
        </div>
        <button type="button" class="icon-btn" data-close aria-label="Close">${iconHtml('close')}</button>
      </header>
      <div class="sheet-body">${body}</div>
      ${footer ? `<footer class="sheet-footer">${footer}</footer>` : ''}
    </div>`;
  document.body.appendChild(dialog);
  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    if (dialog.open) dialog.close();
  };
  dialog.addEventListener('click', (event) => {
    if (event.target === dialog) close();
  });
  dialog.addEventListener('cancel', (event) => {
    event.preventDefault();
    close();
  });
  dialog.addEventListener('close', () => {
    dialog.remove();
    onClose?.();
  });
  dialog.querySelector('[data-close]').addEventListener('click', close);
  dialog.showModal();
  const refs = {
    dialog,
    body: dialog.querySelector('.sheet-body'),
    footer: dialog.querySelector('.sheet-footer'),
    close,
  };
  onMount?.(refs);
  if (!dialog.contains(document.activeElement)) {
    const focusable = dialog.querySelector('[autofocus], .sheet-body input:not([type=hidden]), .sheet-body textarea, .sheet-body select');
    if (focusable) focusable.focus({ preventScroll: true });
  }
  return refs;
}

/** Confirmation dialog. Resolves null on cancel, or {checked} on confirm. */
export function confirmDialog({ title, message, confirmLabel = 'OK', cancelLabel = 'Cancel', danger = false, checkbox = null }) {
  return new Promise((resolve) => {
    let result = null;
    openSheet({
      title,
      size: 'sm',
      body: `
        <p class="dialog-text">${message}</p>
        ${checkbox ? `<label class="check-row"><input type="checkbox" data-check ${checkbox.checked ? 'checked' : ''}><span>${esc(checkbox.label)}</span></label>` : ''}`,
      footer: `
        <button type="button" class="btn btn-ghost" data-cancel>${esc(cancelLabel)}</button>
        <button type="button" class="btn ${danger ? 'btn-danger' : 'btn-primary'}" data-ok>${esc(confirmLabel)}</button>`,
      onMount({ dialog, close }) {
        dialog.querySelector('[data-cancel]').addEventListener('click', close);
        dialog.querySelector('[data-ok]').addEventListener('click', () => {
          const box = dialog.querySelector('[data-check]');
          result = { checked: box ? box.checked : false };
          close();
        });
      },
      onClose() {
        resolve(result);
      },
    });
  });
}

export function choiceDialog({ title, subtitle = '', options, value, searchable = false }) {
  return new Promise((resolve) => {
    let result = null;
    const items = options
      .map((opt) => {
        const isString = typeof opt.value === 'string';
        const raw = isString ? opt.value : JSON.stringify(opt.value);
        return `
        <button type="button" class="choice-item ${opt.value === value ? 'selected' : ''}" data-value="${esc(raw)}" data-kind="${isString ? 'string' : 'json'}" data-label="${esc(String(opt.label).toLowerCase())}">
          ${opt.icon ? iconHtml(opt.icon) : ''}
          <span class="ci-text">${esc(opt.label)}${opt.subtitle ? `<div class="ci-sub">${esc(opt.subtitle)}</div>` : ''}</span>
          ${opt.value === value ? iconHtml('check') : ''}
        </button>`;
      })
      .join('');
    openSheet({
      title,
      subtitle,
      size: 'sm',
      body: `
        ${searchable ? `<div class="field"><input class="input" type="search" placeholder="Search" data-search autofocus></div>` : ''}
        <div class="choice-list">${items || '<p class="dialog-text">No options</p>'}</div>`,
      onMount({ dialog, close }) {
        dialog.querySelectorAll('.choice-item').forEach((btn) => {
          btn.addEventListener('click', () => {
            result = btn.dataset.kind === 'string' ? btn.dataset.value : JSON.parse(btn.dataset.value);
            close();
          });
        });
        const search = dialog.querySelector('[data-search]');
        if (search) {
          search.addEventListener('input', () => {
            const q = search.value.trim().toLowerCase();
            dialog.querySelectorAll('.choice-item').forEach((btn) => {
              btn.style.display = !q || btn.dataset.label.includes(q) ? '' : 'none';
            });
          });
        }
      },
      onClose() {
        resolve(result);
      },
    });
  });
}

export function promptDialog({ title, subtitle = '', label = '', value = '', type = 'text', placeholder = '', hint = '', min, max, step, saveLabel = 'Save', multiline = false }) {
  return new Promise((resolve) => {
    let result = null;
    openSheet({
      title,
      subtitle,
      size: 'sm',
      body: `
        <div class="field">
          ${label ? `<label class="field-label" for="prompt-input">${esc(label)}</label>` : ''}
          ${multiline
            ? `<textarea class="input" id="prompt-input" placeholder="${esc(placeholder)}" autofocus>${esc(value)}</textarea>`
            : `<input class="input" id="prompt-input" type="${type}" value="${esc(value)}" placeholder="${esc(placeholder)}" ${min !== undefined ? `min="${min}"` : ''} ${max !== undefined ? `max="${max}"` : ''} ${step !== undefined ? `step="${step}"` : ''} autofocus>`}
          ${hint ? `<div class="field-hint">${esc(hint)}</div>` : ''}
        </div>`,
      footer: `
        <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
        <button type="button" class="btn btn-primary" data-save>${esc(saveLabel)}</button>`,
      onMount({ dialog, close }) {
        const input = dialog.querySelector('#prompt-input');
        const submit = () => {
          result = input.value.trim();
          close();
        };
        dialog.querySelector('[data-cancel]').addEventListener('click', close);
        dialog.querySelector('[data-save]').addEventListener('click', submit);
        input.addEventListener('keydown', (event) => {
          if (event.key === 'Enter' && !multiline) {
            event.preventDefault();
            submit();
          }
        });
      },
      onClose() {
        resolve(result);
      },
    });
  });
}

// ---------------------------------------------------------------------------
// Setting helpers
// ---------------------------------------------------------------------------

export async function patchSettings(patch) {
  await api('/api/settings', { method: 'PUT', body: patch });
}

export function switchControl(attrs, checked) {
  return `<label class="switch"><input type="checkbox" ${attrs} ${checked ? 'checked' : ''}><span></span></label>`;
}

// ---------------------------------------------------------------------------
// Pickers
// ---------------------------------------------------------------------------

export function openIconPicker(current, onPick) {
  let mode = current && !ICON_GROUPS_HAS(current) ? 'text' : 'icons';
  let selected = current || '';
  const grid = Object.entries(ICON_GROUPS)
    .map(
      ([group, icons]) => `
        <div class="icon-group-title">${esc(group)}</div>
        ${icons.map((icon) => `<button type="button" class="icon-option ${icon === selected ? 'selected' : ''}" data-icon="${icon}" title="${icon.replace(/_/g, ' ')}">${iconHtml(icon)}</button>`).join('')}`,
    )
    .join('');
  openSheet({
    title: 'Choose icon',
    size: 'md',
    body: `
      <div class="seg" role="tablist" data-tabs style="margin-bottom:12px">
        <button type="button" data-tab="icons" class="${mode === 'icons' ? 'active' : ''}">Icons</button>
        <button type="button" data-tab="text" class="${mode === 'text' ? 'active' : ''}">Emoji or text</button>
      </div>
      <div data-pane="icons" style="display:${mode === 'icons' ? 'block' : 'none'}">
        <div class="icon-grid" data-grid>${grid}</div>
        <button type="button" class="btn btn-ghost btn-sm" data-none style="margin-top:10px">${iconHtml('close')} No icon</button>
      </div>
      <div data-pane="text" style="display:${mode === 'text' ? 'block' : 'none'}">
        <label class="field-label" for="icon-text-input">Emoji or short text</label>
        <div class="row">
          <input class="input grow" id="icon-text-input" maxlength="8" placeholder="e.g. 📚 or AB" value="${mode === 'text' ? esc(current || '') : ''}">
          <button type="button" class="btn btn-primary" data-use-text>Use</button>
        </div>
        <div class="field-hint">Up to 8 characters. Shown in place of a Material icon.</div>
      </div>`,
    onMount({ dialog, close }) {
      const selectIcon = (icon) => {
        onPick(icon);
        close();
      };
      dialog.querySelectorAll('[data-tab]').forEach((btn) => {
        btn.addEventListener('click', () => {
          mode = btn.dataset.tab;
          dialog.querySelectorAll('[data-tab]').forEach((b) => b.classList.toggle('active', b === btn));
          dialog.querySelectorAll('[data-pane]').forEach((p) => {
            p.style.display = p.dataset.pane === mode ? 'block' : 'none';
          });
        });
      });
      dialog.querySelectorAll('[data-icon]').forEach((btn) => {
        btn.addEventListener('click', () => selectIcon(btn.dataset.icon));
      });
      dialog.querySelector('[data-none]').addEventListener('click', () => selectIcon(''));
      const textInput = dialog.querySelector('#icon-text-input');
      dialog.querySelector('[data-use-text]').addEventListener('click', () => selectIcon(textInput.value.trim().slice(0, 8)));
      textInput.addEventListener('keydown', (event) => {
        if (event.key === 'Enter') {
          event.preventDefault();
          selectIcon(textInput.value.trim().slice(0, 8));
        }
      });
    },
  });
}

function ICON_GROUPS_HAS(icon) {
  return Object.values(ICON_GROUPS).some((list) => list.includes(icon));
}

export function swatchesHtml(selected, { allowCustom = true, customId = 'custom-color' } = {}) {
  const custom = allowCustom
    ? `<label class="swatch" title="Custom color" style="background: conic-gradient(#f44336, #ffeb3b, #4caf50, #00bcd4, #3f51b5, #e91e63, #f44336)">
         <input type="color" data-custom-color id="${customId}" value="${esc(selected || '#607D8B')}" aria-label="Custom color" style="opacity:0;width:100%;height:100%;cursor:pointer;display:block">
       </label>`
    : '';
  return (
    PALETTE.map(
      (c) => `<button type="button" class="swatch ${c.hex.toLowerCase() === String(selected).toLowerCase() ? 'selected' : ''}" data-color="${c.hex}" title="${esc(c.name)}" aria-label="${esc(c.name)}" style="background:${c.hex}"></button>`,
    ).join('') + custom
  );
}

/** Wires swatch clicks inside `root` to `onChange(hex)`. */
export function bindSwatches(root, onChange) {
  const refresh = (value) => {
    root.querySelectorAll('.swatch[data-color]').forEach((sw) => {
      sw.classList.toggle('selected', sw.dataset.color.toLowerCase() === String(value).toLowerCase());
    });
    const custom = root.querySelector('[data-custom-color]');
    if (custom) custom.value = /^#[0-9a-fA-F]{6}$/.test(value) ? value : '#607D8B';
  };
  root.querySelectorAll('.swatch[data-color]').forEach((sw) => {
    sw.addEventListener('click', () => {
      refresh(sw.dataset.color);
      onChange(sw.dataset.color);
    });
  });
  const custom = root.querySelector('[data-custom-color]');
  if (custom) {
    custom.addEventListener('input', () => {
      refresh(custom.value);
      onChange(custom.value);
    });
  }
  return refresh;
}

// ---------------------------------------------------------------------------
// Record tag editor (shared by record and running editors)
// ---------------------------------------------------------------------------

/**
 * Renders a tag selector for records of `typeId`.
 * `tags` is an array of {tag_id, value}. Calls `onChange(tags)` with a new array.
 */
export function renderTagEditor(container, { typeId, tags, onChange }) {
  let current = tags.map((t) => ({ ...t }));
  const render = () => {
    const selectable = store.selectableTags(typeId);
    const selectableIds = new Set(selectable.map((t) => t.id));
    const extra = current
      .map((t) => ({ ...t, tag: store.tag(t.tag_id) }))
      .filter((t) => t.tag && !selectableIds.has(t.tag_id));
    const chips = selectable
      .map((tag) => {
        const selected = current.some((t) => t.tag_id === tag.id);
        const style = resolveTagStyle(tag);
        return `<button type="button" class="chip ${selected ? 'selected' : ''}" data-tag-toggle="${tag.id}">
          <span class="chip-dot" style="background:${style.color}"></span>${esc(tag.name)}
        </button>`;
      })
      .join('');
    const numeric = current
      .map((t) => ({ ...t, tag: store.tag(t.tag_id) }))
      .filter((t) => t.tag && t.tag.value_type === 1);
    const numericRows = numeric
      .map(
        ({ tag, value }) => `
        <div class="tag-editor-row">
          <span class="grow">${esc(tag.name)}</span>
          <input class="input" type="number" step="any" inputmode="decimal" data-tag-value="${tag.id}" value="${value ?? ''}" placeholder="Value">
          <span class="muted">${esc(tag.value_suffix || '')}</span>
        </div>`,
      )
      .join('');
    const extraHtml = extra.length
      ? `<div class="field-hint" style="margin-top:10px">Assigned to other activities</div>
         <div class="chips" style="margin-top:6px">
           ${extra
             .map(({ tag }) => `<button type="button" class="chip" data-tag-remove="${tag.id}" title="Remove tag">${esc(tag.name)} ${iconHtml('close')}</button>`)
             .join('')}
         </div>`
      : '';
    container.innerHTML = `
      ${selectable.length ? `<div class="chips">${chips}</div>` : '<div class="field-hint">No record tags added</div>'}
      ${numericRows ? `<div style="margin-top:8px">${numericRows}</div>` : ''}
      ${extraHtml}`;

    container.querySelectorAll('[data-tag-toggle]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const id = Number(btn.dataset.tagToggle);
        const existing = current.find((t) => t.tag_id === id);
        if (existing) {
          current = current.filter((t) => t.tag_id !== id);
        } else {
          current.push({ tag_id: id, value: null });
        }
        render();
        onChange(current.map((t) => ({ ...t })));
      });
    });
    container.querySelectorAll('[data-tag-remove]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const id = Number(btn.dataset.tagRemove);
        current = current.filter((t) => t.tag_id !== id);
        render();
        onChange(current.map((t) => ({ ...t })));
      });
    });
    container.querySelectorAll('[data-tag-value]').forEach((input) => {
      input.addEventListener('change', () => {
        const id = Number(input.dataset.tagValue);
        const entry = current.find((t) => t.tag_id === id);
        if (!entry) return;
        const raw = input.value.trim();
        const parsed = raw === '' ? null : Number(raw);
        entry.value = parsed !== null && Number.isFinite(parsed) ? parsed : null;
        onChange(current.map((t) => ({ ...t })));
      });
    });
  };
  render();
  return {
    getTags: () => current.map((t) => ({ ...t })),
    setTags: (next) => {
      current = next.map((t) => ({ ...t }));
      render();
    },
  };
}

/** Read-only tag pills for a record card. */
export function tagPillsHtml(tags, { muted = false } = {}) {
  if (!tags || !tags.length) return '';
  return tags
    .map((tv) => {
      const tag = store.tag(tv.tag_id);
      if (!tag) return '';
      if (tag.value_type !== 1 && tag.archived) return '';
      const style = resolveTagStyle(tag);
      const name = tv.value !== null && tv.value !== undefined ? tagDisplayName(tag, tv.value) : tag.name;
      return `<span class="tag-pill ${muted || tag.archived ? 'muted' : ''}">${style.icon ? iconHtml(style.icon) : ''}${esc(name)}</span>`;
    })
    .join('');
}

export function tagSummaryText(tags) {
  if (!tags || !tags.length) return '';
  return tags
    .map((tv) => {
      const tag = store.tag(tv.tag_id);
      return tag ? tagDisplayName(tag, tag.value_type === 1 ? tv.value : null) : '';
    })
    .filter(Boolean)
    .join(', ');
}

/** Minutes <-> seconds helpers for dialogs. */
export function secondsToMinutes(seconds) {
  return Math.round((seconds / 60) * 100) / 100;
}

export function untrackedWindowLabel(settings) {
  if (!settings.untracked_range_enabled) return 'Off';
  const s = settings.untracked_range_start_secs;
  let e = settings.untracked_range_end_secs;
  if (e === 0 && s !== 0) e = 86400;
  return `${formatSecondsOfDay(s)} - ${formatSecondsOfDay(e)}`;
}
