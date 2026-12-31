import { api, apiText, env, downloadText } from '../api.js';
import { store, loadStatsPrefs, saveStatsPrefs } from '../store.js';
import {
  esc, iconHtml, formatDurationSeconds, formatSecondsOfDay, WEEKDAYS_MONDAY_FIRST, activeDaysText,
  plural, compactDuration, todayStr, dateStr, addDaysStr,
} from '../format.js';
import {
  openSheet, choiceDialog, promptDialog, confirmDialog, toast, showError, switchControl,
} from '../ui.js';
import { openTypesManager, openTaxonomyManager, openArchiveDialog } from './editors.js';
import { openPomodoroSettings } from './pomodoro.js';
import { openChartFilterDialog, excludeString } from './stats_ui.js';

const RANGE_WORD = { day: 'Today', week: 'This week', month: 'This month', year: 'This year' };

function readFileText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      try {
        const buffer = reader.result;
        const bytes = new Uint8Array(buffer);
        let text;
        if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xfe) {
          // UTF-16 little endian (for example a file re-saved by a text editor).
          text = new TextDecoder('utf-16le').decode(buffer);
        } else if (bytes.length >= 2 && bytes[0] === 0xfe && bytes[1] === 0xff) {
          text = new TextDecoder('utf-16be').decode(buffer);
        } else {
          // UTF-8; a leading byte order mark is stripped by TextDecoder.
          text = new TextDecoder('utf-8').decode(buffer);
        }
        resolve(text);
      } catch (err) {
        reject(err);
      }
    };
    reader.onerror = () => reject(reader.error || new Error('Could not read the file'));
    reader.readAsArrayBuffer(file);
  });
}

function parseHhMm(value) {
  const [h, m] = String(value || '0:0').split(':').map(Number);
  return (h || 0) * 3600 + (m || 0) * 60;
}

function toHhMm(seconds) {
  const s = Math.max(0, seconds || 0);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
}

/** Resolves after saving settings and re-rendering the current view. */
async function patch(patchBody) {
  try {
    await api('/api/settings', { method: 'PUT', body: patchBody });
    await store.reload();
  } catch (err) {
    showError(err);
  }
}

export async function renderSettings(root) {
  let busy = false;

  const row = ({ icon, title, sub = '', action, attrs = '' }) => `
    <button type="button" class="settings-row" data-action="${action}" ${attrs}>
      ${iconHtml(icon)}
      <span class="settings-row-text">
        <span class="settings-row-title">${esc(title)}</span>
        ${sub ? `<span class="settings-row-sub" style="display:block">${esc(sub)}</span>` : ''}
      </span>
      ${iconHtml('chevron_right', 'chevron')}
    </button>`;

  const toggle = (key, icon, title, sub = '') => `
    <label class="switch-row">
      ${iconHtml(icon)}
      <span class="settings-row-text">
        <span class="settings-row-title">${esc(title)}</span>
        ${sub ? `<span class="settings-row-sub" style="display:block">${esc(sub)}</span>` : ''}
      </span>
      ${switchControl(`data-toggle="${key}"`, !!store.settings[key])}
    </label>`;

  const thresholdText = (seconds) => (seconds > 0 ? compactDuration(seconds) : 'Disabled');

  const render = () => {
    if (!store.state) return;
    const s = store.settings;
    const typesCount = store.types({ includeArchived: false, includeHidden: true }).length;
    const categoriesCount = (store.state.categories || []).length;
    const tagsCount = (store.state.tags || []).filter((t) => !t.archived).length;
    const themeLabel = { system: 'System', light: 'Light', dark: 'Dark' }[s.dark_mode] || 'System';
    const durationLabel = {
      hours: 'Hours and minutes (1h 30m)',
      proportional: 'Proportional hours (1.50h)',
      minutes: 'Minutes (90m)',
      days: 'Days (1d 2h 30m)',
    }[s.duration_format] || 'Hours and minutes';
    const weekdays = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
    const repeatLabel = s.repeat_button_mode === 'before_last' ? 'Record before last' : 'Last record';
    const shift = s.start_of_day_shift_mins || 0;
    const shiftLabel = shift === 0 ? 'Midnight (no shift)' : `${shift > 0 ? '+' : ''}${shift} min (today starts at ${toHhMm(((shift % 1440) + 1440) % 1440 * 60)})`;
    const untrackedWindow = s.untracked_range_enabled
      ? `${formatSecondsOfDay(s.untracked_range_start_secs)} - ${formatSecondsOfDay(s.untracked_range_end_secs === 0 && s.untracked_range_start_secs !== 0 ? 86400 : s.untracked_range_end_secs)}`
      : 'Off';
    const untrackedDays = s.untracked_days_of_week === '1111111' ? 'Every day' : activeDaysText(s.untracked_days_of_week);

    root.innerHTML = `
      <div class="settings-view">
        <h1 class="page-title">Settings</h1>

        <div class="settings-group">
          <div class="settings-group-title">Display</div>
          <div class="settings-card">
            ${row({ icon: 'dark_mode', title: 'Theme', sub: themeLabel, action: 'theme' })}
            ${toggle('use_24h', 'schedule', 'Use 24-hour format')}
            ${toggle('show_seconds', 'timer', 'Show seconds', 'Display durations and times with seconds')}
            ${row({ icon: 'hourglass_empty', title: 'Duration format', sub: durationLabel, action: 'duration_format' })}
            ${row({ icon: 'calendar_month', title: 'First day of week', sub: weekdays[(s.first_day_of_week || 1) - 1], action: 'first_day_of_week' })}
            ${row({ icon: 'grid_view', title: 'Cards per row', sub: `${s.cards_per_row} ${s.cards_per_row === 1 ? 'card' : 'cards'}`, action: 'cards_per_row' })}
            ${row({ icon: 'sort', title: 'Sort activities', sub: { manual: 'Manually', name: 'By name', color: 'By color' }[s.type_order] || 'Manually', action: 'type_order' })}
            ${row({ icon: 'today', title: 'Shift start of the day', sub: shiftLabel, action: 'start_of_day_shift' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">Timers</div>
          <div class="settings-card">
            ${toggle('allow_multitasking', 'playlist_add', 'Allow multitasking', 'When off, starting a timer stops the other running activities')}
            ${toggle('show_repeat_button', 'repeat', 'Show repeat button on main screen')}
            ${row({ icon: 'repeat_one', title: 'Repeat button mode', sub: repeatLabel, action: 'repeat_button_mode' })}
            ${toggle('enable_pomodoro', 'timer', 'Show Pomodoro button on main screen')}
            ${row({ icon: 'tune', title: 'Pomodoro settings', sub: `${Math.round((s.pomodoro?.focus_secs || 0) / 60)}m focus, ${Math.round((s.pomodoro?.break_secs || 0) / 60)}m break`, action: 'pomodoro_settings' })}
            ${row({ icon: 'watch_later', title: 'Ignore short records', sub: thresholdText(s.ignore_short_records_secs), action: 'ignore_short_records' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">Records</div>
          <div class="settings-card">
            ${toggle('show_untracked_in_records', 'help', 'Show untracked time in records')}
            ${row({ icon: 'hourglass_empty', title: 'Ignore short untracked time', sub: thresholdText(s.ignore_short_untracked_secs), action: 'ignore_short_untracked' })}
            ${row({ icon: 'calendar_month', title: 'Untracked days', sub: untrackedDays, action: 'untracked_days' })}
            ${row({ icon: 'schedule', title: 'Untracked time range', sub: untrackedWindow, action: 'untracked_range' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">Statistics</div>
          <div class="settings-card">
            ${toggle('show_untracked_in_statistics', 'help', 'Show untracked time in statistics')}
            ${toggle('show_goals_tab', 'flag', 'Show goals on a separate tab', 'When off, goals are listed in statistics')}
            ${toggle('keep_statistics_range', 'query_stats', 'Keep statistics range', 'Detailed statistics opens with the range selected in statistics')}
            ${row({ icon: 'filter_alt', title: 'Statistics filter', sub: 'Choose what to group by and which items to show', action: 'stats_filter' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">Activities and tags</div>
          <div class="settings-card">
            ${row({ icon: 'timer', title: 'Activities', sub: plural(typesCount, 'activity', 'activities'), action: 'manage_types' })}
            ${row({ icon: 'category', title: 'Categories and tags', sub: `${plural(categoriesCount, 'category', 'categories')}, ${plural(tagsCount, 'tag')}`, action: 'manage_taxonomy' })}
            ${row({ icon: 'archive', title: 'Archive', sub: 'Restore or permanently delete archived activities and tags', action: 'archive' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">Data</div>
          <div class="settings-card">
            ${row({ icon: 'save', title: 'Save backup', sub: 'Android-compatible .backup file: settings, activities, tags, goals and records', action: 'backup_save' })}
            ${row({ icon: 'upload_file', title: 'Save backup without records', sub: 'Share your setup only', action: 'backup_save_light' })}
            ${row({ icon: 'restore', title: 'Restore backup', sub: 'Accepts .backup files from the Android app and this port. Current data will be lost', action: 'backup_restore' })}
            ${row({ icon: 'download', title: 'Spreadsheet export', sub: 'Export records as a CSV file', action: 'csv_export' })}
            ${row({ icon: 'upload', title: 'Spreadsheet import', sub: 'Import records from a CSV file; current data is kept', action: 'csv_import' })}
            ${row({ icon: 'event', title: 'Calendar export (ICS)', sub: 'Export records as calendar events', action: 'ics_export' })}
            ${row({ icon: 'delete', title: 'Delete all records', sub: 'Keeps activities, tags and settings', action: 'delete_records' })}
            ${row({ icon: 'delete_forever', title: 'Delete all data', sub: 'Removes activities, categories, tags, goals and records', action: 'clear_data' })}
            ${row({ icon: 'auto_awesome', title: 'Load sample data', sub: 'Adds default activities with two weeks of example records', action: 'load_demo' })}
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-title">About</div>
          <div class="settings-card">
            <div class="settings-row" style="cursor:default">
              ${iconHtml('info')}
              <span class="settings-row-text">
                <span class="settings-row-title">Simple Time Tracker</span>
                <span class="settings-row-sub" style="display:block">Version ${esc(store.state.version)} &middot; A Rust port of the Android app by Razeeman</span>
              </span>
            </div>
            <div class="settings-row" style="cursor:default">
              ${iconHtml('favorite')}
              <span class="settings-row-text">
                <span class="settings-row-title">Upstream project</span>
                <span class="settings-row-sub" style="display:block"><a href="https://github.com/Razeeman/Android-SimpleTimeTracker" target="_blank" rel="noopener">github.com/Razeeman/Android-SimpleTimeTracker</a></span>
              </span>
            </div>
          </div>
        </div>
      </div>`;

    // Switches
    root.querySelectorAll('[data-toggle]').forEach((box) => {
      box.addEventListener('change', async () => {
        if (busy) {
          box.checked = !box.checked;
          return;
        }
        busy = true;
        await patch({ [box.dataset.toggle]: box.checked });
        busy = false;
      });
    });

    // Rows
    const handlers = {
      async theme() {
        const value = await choiceDialog({
          title: 'Theme',
          value: s.dark_mode,
          options: [
            { value: 'system', label: 'System', subtitle: 'Follow the device setting', icon: 'brightness_auto' },
            { value: 'light', label: 'Light', icon: 'light_mode' },
            { value: 'dark', label: 'Dark', icon: 'dark_mode' },
          ],
        });
        if (value) await patch({ dark_mode: value });
      },
      async duration_format() {
        const value = await choiceDialog({
          title: 'Duration format',
          value: s.duration_format,
          options: [
            { value: 'hours', label: 'Hours and minutes', subtitle: '1h 30m, 30m 9s with seconds' },
            { value: 'proportional', label: 'Proportional hours', subtitle: '1.50h' },
            { value: 'minutes', label: 'Minutes', subtitle: '90m' },
            { value: 'days', label: 'Days', subtitle: '1d 2h 30m' },
          ],
        });
        if (value) await patch({ duration_format: value });
      },
      async first_day_of_week() {
        const value = await choiceDialog({
          title: 'First day of week',
          value: s.first_day_of_week,
          options: weekdays.map((name, i) => ({ value: i + 1, label: name })),
        });
        if (value) await patch({ first_day_of_week: value });
      },
      async cards_per_row() {
        const value = await choiceDialog({
          title: 'Cards per row',
          value: s.cards_per_row,
          options: [1, 2, 3, 4, 5, 6].map((n) => ({
            value: n,
            label: n === 1 ? '1 card' : `${n} cards`,
            subtitle: n === 5 ? 'Default' : n <= 3 ? 'Wide cards' : '',
          })),
        });
        if (value) await patch({ cards_per_row: value });
      },
      async type_order() {
        const value = await choiceDialog({
          title: 'Sort activities',
          value: s.type_order,
          options: [
            { value: 'manual', label: 'Manually', subtitle: 'Use the order set in Activities' },
            { value: 'name', label: 'By name' },
            { value: 'color', label: 'By color' },
          ],
        });
        if (value) await patch({ type_order: value });
      },
      async start_of_day_shift() {
        const value = await promptDialog({
          title: 'Shift start of the day',
          label: 'Shift in minutes',
          type: 'number',
          value: String(s.start_of_day_shift_mins || 0),
          min: -720,
          max: 720,
          hint: 'Positive values make the day start later (for example 120 means a day starts at 02:00). Negative values make it start earlier. Use 0 for midnight.',
        });
        if (value === null) return;
        const n = Math.round(Number(value));
        if (!Number.isFinite(n) || n < -720 || n > 720) {
          toast('Enter a shift between -720 and 720 minutes', { type: 'error' });
          return;
        }
        await patch({ start_of_day_shift_mins: n });
      },
      async repeat_button_mode() {
        const value = await choiceDialog({
          title: 'Repeat button mode',
          value: s.repeat_button_mode,
          options: [
            { value: 'last', label: 'Repeat last record', subtitle: 'Starts the activity of the most recent record' },
            { value: 'before_last', label: 'Repeat record before last', subtitle: 'Starts the second most recent record' },
          ],
        });
        if (value) await patch({ repeat_button_mode: value });
      },
      async pomodoro_settings() {
        openPomodoroSettings({ onSaved: () => store.reload() });
      },
      async ignore_short_records() {
        const value = await promptDialog({
          title: 'Ignore short records',
          label: 'Ignore timers shorter than (seconds)',
          type: 'number',
          value: String(s.ignore_short_records_secs || 0),
          min: 0,
          hint: '0 disables this. Timers shorter than or equal to this many seconds are discarded when stopped.',
        });
        if (value === null) return;
        const n = Math.round(Number(value));
        if (!Number.isFinite(n) || n < 0) {
          toast('Enter a duration of zero or more seconds', { type: 'error' });
          return;
        }
        await patch({ ignore_short_records_secs: n });
      },
      async ignore_short_untracked() {
        const value = await promptDialog({
          title: 'Ignore short untracked time',
          label: 'Ignore untracked time shorter than (seconds)',
          type: 'number',
          value: String(s.ignore_short_untracked_secs || 0),
          min: 0,
          hint: '0 disables this. Untracked gaps that are not longer than this are hidden from records and statistics.',
        });
        if (value === null) return;
        const n = Math.round(Number(value));
        if (!Number.isFinite(n) || n < 0) {
          toast('Enter a duration of zero or more seconds', { type: 'error' });
          return;
        }
        await patch({ ignore_short_untracked_secs: n });
      },
      async untracked_days() {
        let days = s.untracked_days_of_week || '1111111';
        openSheet({
          title: 'Untracked days',
          subtitle: 'Only count untracked time on the selected days.',
          size: 'sm',
          body: `
            <div class="checkbox-grid">
              ${WEEKDAYS_MONDAY_FIRST.map((d, i) => `<label class="day-pill"><input type="checkbox" data-day="${i}" ${days[i] === '1' ? 'checked' : ''}><span>${d}</span></label>`).join('')}
            </div>`,
          footer: `
            <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
            <button type="button" class="btn btn-primary" data-save>Save</button>`,
          onMount({ dialog, close }) {
            dialog.querySelector('[data-cancel]').addEventListener('click', close);
            dialog.querySelector('[data-save]').addEventListener('click', async () => {
              let out = '';
              dialog.querySelectorAll('[data-day]').forEach((box) => {
                out += box.checked ? '1' : '0';
              });
              days = out;
              close();
              await patch({ untracked_days_of_week: days });
            });
          },
        });
      },
      async untracked_range() {
        openSheet({
          title: 'Untracked time range',
          subtitle: 'Show untracked time only within the selected time window.',
          size: 'sm',
          body: `
            <label class="switch-row" style="padding:4px 0 12px">
              <span class="settings-row-text"><span class="settings-row-title">Limit untracked time range</span></span>
              ${switchControl('data-enabled', !!s.untracked_range_enabled)}
            </label>
            <div class="field-row">
              <div class="field">
                <label class="field-label" for="ut-start">Start</label>
                <input class="input" id="ut-start" type="time" value="${toHhMm(s.untracked_range_start_secs || 0)}">
              </div>
              <div class="field">
                <label class="field-label" for="ut-end">End</label>
                <input class="input" id="ut-end" type="time" value="${toHhMm(s.untracked_range_end_secs || 0)}">
              </div>
            </div>
            <div class="field-hint">Leave start and end equal to allow the whole day. A window that ends after it starts (for example 17:00 to 08:00) covers the night.</div>`,
          footer: `
            <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
            <button type="button" class="btn btn-primary" data-save>Save</button>`,
          onMount({ dialog, close }) {
            dialog.querySelector('[data-cancel]').addEventListener('click', close);
            dialog.querySelector('[data-save]').addEventListener('click', async () => {
              const enabled = dialog.querySelector('[data-enabled]').checked;
              const start = parseHhMm(dialog.querySelector('#ut-start').value);
              const end = parseHhMm(dialog.querySelector('#ut-end').value);
              close();
              await patch({
                untracked_range_enabled: enabled,
                untracked_range_start_secs: start,
                untracked_range_end_secs: end,
              });
            });
          },
        });
      },
      async stats_filter() {
        const prefs = loadStatsPrefs();
        if (!['activity', 'category', 'tag'].includes(prefs.filter)) prefs.filter = s.chart_filter_type || 'activity';
        openChartFilterDialog({
          filter: prefs.filter,
          exclude: prefs.exclude,
          untrackedVisible: !!s.show_untracked_in_statistics,
          onApply: async ({ filter, exclude }) => {
            prefs.filter = filter;
            prefs.exclude = exclude;
            saveStatsPrefs(prefs);
            await patch({ chart_filter_type: filter });
            toast('Statistics filter saved');
          },
        });
      },
      async manage_types() {
        openTypesManager({ onSaved: () => store.reload() });
      },
      async manage_taxonomy() {
        openTaxonomyManager({ onSaved: () => store.reload() });
      },
      async archive() {
        openArchiveDialog({ onSaved: () => store.reload() });
      },
      async backup_save() {
        await downloadBackup(true);
      },
      async backup_save_light() {
        await downloadBackup(false);
      },
      async backup_restore() {
        openRestoreDialog();
      },
      async csv_export() {
        openCsvExportDialog();
      },
      async csv_import() {
        openCsvImportDialog();
      },
      async ics_export() {
        try {
          const text = await apiText('/api/export/ics', { query: { range: 'all', tz: env.tz } });
          downloadText('simple-time-tracker.ics', text, 'text/calendar');
          toast('Calendar export saved');
        } catch (err) {
          showError(err);
        }
      },
      async delete_records() {
        const res = await confirmDialog({
          title: 'Delete all records?',
          message: 'Every tracked record and running timer will be removed. Activities, categories, tags, goals and settings are kept. This cannot be undone.',
          confirmLabel: 'Delete records',
          danger: true,
        });
        if (!res) return;
        try {
          const result = await api('/api/data/delete-records', { method: 'POST' });
          await store.reload();
          toast(`Deleted ${plural(result.deleted, 'record')}`);
        } catch (err) {
          showError(err);
        }
      },
      async clear_data() {
        const res = await confirmDialog({
          title: 'Delete all data?',
          message: 'Activities, categories, tags, goals, running timers and records will be removed. Settings are kept. This cannot be undone.',
          confirmLabel: 'Delete everything',
          danger: true,
        });
        if (!res) return;
        try {
          await api('/api/data/clear', { method: 'POST' });
          await store.reload();
          toast('All data deleted');
        } catch (err) {
          showError(err);
        }
      },
      async load_demo() {
        const res = await confirmDialog({
          title: 'Load sample data?',
          message: 'Adds the default activities, categories, tags, goals and two weeks of example records to your existing data.',
          confirmLabel: 'Load sample data',
        });
        if (!res) return;
        try {
          const result = await api('/api/demo', { method: 'POST', query: { tz: env.tz } });
          await store.reload();
          toast(`Sample data loaded: ${result.records_created} records created`);
        } catch (err) {
          showError(err);
        }
      },
    };

    root.querySelectorAll('[data-action]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const handler = handlers[btn.dataset.action];
        if (handler) handler();
      });
    });

    const downloadBackup = async (includeRecords) => {
      try {
        // Default format is the Android app's text backup format. The file name
        // and binary content type match what the Android app writes, so Android
        // file pickers offer the file when restoring in either app.
        const text = await apiText('/api/backup', { query: { records: includeRecords ? 'true' : 'false' } });
        const now = new Date();
        const pad = (n) => String(n).padStart(2, '0');
        const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}_${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
        downloadText(`stt_${stamp}.backup`, text, 'application/octet-stream');
        toast('Backup saved');
      } catch (err) {
        showError(err);
      }
    };

    const openRestoreDialog = () => {
      openSheet({
        title: 'Restore backup',
        size: 'sm',
        body: `
          <p class="dialog-text">Restoring a backup replaces all current activities, tags, goals and records. <strong>Current data will be lost.</strong></p>
          <div class="field">
            <label class="field-label" for="backup-file">Backup file</label>
            <input class="input" id="backup-file" type="file">
          </div>
          <div class="field-hint">Accepts .backup files saved by the Android app or by this app (.backup, .txt or .json). Any file can be picked; the contents are checked after selection. Older JSON backups also restore.</div>
          <label class="check-row"><input type="checkbox" data-settings><span>Also restore settings from the backup</span></label>
          <div class="form-error" data-error role="alert" hidden></div>`,
        footer: `
          <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
          <button type="button" class="btn btn-primary" data-restore>Restore</button>`,
        onMount({ dialog, close }) {
          const errorBox = dialog.querySelector('[data-error]');
          const fail = (message) => {
            errorBox.textContent = message;
            errorBox.hidden = false;
            errorBox.scrollIntoView({ block: 'nearest' });
          };
          dialog.querySelector('[data-cancel]').addEventListener('click', close);
          dialog.querySelector('[data-restore]').addEventListener('click', async () => {
            errorBox.hidden = true;
            errorBox.textContent = '';
            const file = dialog.querySelector('#backup-file').files?.[0];
            if (!file) {
              fail('Choose a backup file.');
              return;
            }
            let text;
            try {
              text = await readFileText(file);
            } catch {
              fail('Could not read the backup file. Check that the file is accessible and try again.');
              return;
            }
            const withSettings = dialog.querySelector('[data-settings]').checked;
            try {
              const response = await apiText('/api/backup/restore', {
                method: 'POST',
                query: { settings: withSettings ? 'true' : 'false' },
                body: text,
                contentType: 'text/plain',
              });
              const report = JSON.parse(response);
              close();
              await store.reload();
              const details = [plural(report.record_types, 'activity', 'activities'), plural(report.records, 'record')];
              if (report.skipped_records) details.push(`${report.skipped_records} skipped`);
              toast(`Backup restored: ${details.join(', ')}`);
            } catch (err) {
              fail(err?.message || 'Could not restore the backup.');
            }
          });
        },
      });
    };

    const openCsvExportDialog = () => {
      openSheet({
        title: 'Spreadsheet export',
        subtitle: 'Export activity records as a CSV file to view in a spreadsheet application.',
        size: 'sm',
        body: `
          <div class="field">
            <span class="field-label">Range</span>
            <div class="seg" data-csv-range>
              <button type="button" data-value="all" class="active">All</button>
              <button type="button" data-value="year">Year</button>
              <button type="button" data-value="month">Month</button>
              <button type="button" data-value="week">Week</button>
            </div>
          </div>
          <label class="check-row"><input type="checkbox" data-utc><span>Use UTC timestamps instead of local time</span></label>`,
        footer: `
          <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
          <button type="button" class="btn btn-primary" data-export>${iconHtml('download')} Export</button>`,
        onMount({ dialog, close }) {
          let range = 'all';
          dialog.querySelectorAll('[data-csv-range] button').forEach((btn) => {
            btn.addEventListener('click', () => {
              range = btn.dataset.value;
              dialog.querySelectorAll('[data-csv-range] button').forEach((b) => b.classList.toggle('active', b === btn));
            });
          });
          dialog.querySelector('[data-cancel]').addEventListener('click', close);
          dialog.querySelector('[data-export]').addEventListener('click', async () => {
            const utc = dialog.querySelector('[data-utc]').checked;
            try {
              const text = await apiText('/api/export/csv', { query: { range, tz: env.tz, format: utc ? 'utc' : 'local' } });
              downloadText('simple-time-tracker.csv', text, 'text/csv');
              close();
              toast('Export completed');
            } catch (err) {
              showError(err);
            }
          });
        },
      });
    };

    const openCsvImportDialog = () => {
      openSheet({
        title: 'Spreadsheet import',
        subtitle: 'Import activity records from a CSV file. Current data will not be lost.',
        size: 'sm',
        body: `
          <div class="field">
            <label class="field-label" for="csv-file">CSV file</label>
            <input class="input" id="csv-file" type="file">
          </div>
          <div class="field-hint">Any file can be picked; rows that are not valid CSV records are skipped. Columns: activity name, time started, time ended, comment. Unknown activities are created automatically. Local and UTC export formats are both accepted.</div>`,
        footer: `
          <button type="button" class="btn btn-ghost" data-cancel>Cancel</button>
          <button type="button" class="btn btn-primary" data-import>Import</button>`,
        onMount({ dialog, close }) {
          dialog.querySelector('[data-cancel]').addEventListener('click', close);
          dialog.querySelector('[data-import]').addEventListener('click', async () => {
            const file = dialog.querySelector('#csv-file').files?.[0];
            if (!file) {
              toast('Choose a CSV file', { type: 'error' });
              return;
            }
            try {
              const text = await readFileText(file);
              const result = await apiText('/api/import/csv', { method: 'POST', query: { tz: env.tz }, body: text, contentType: 'text/csv' }).then((r) => JSON.parse(r));
              close();
              await store.reload();
              toast(`Import completed. Records added: ${result.added}${result.created_types ? `, activities created: ${result.created_types}` : ''}`);
            } catch (err) {
              showError(err);
            }
          });
        },
      });
    };
  };

  await store.refresh();
  render();
  return {
    reload: async () => {
      render();
    },
  };
}
