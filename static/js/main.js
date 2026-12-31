import { store, applyTheme } from './store.js';
import { esc, iconHtml } from './format.js';
import { showError } from './ui.js';
import { renderTimers } from './views/timers.js';
import { renderRecords } from './views/records.js';
import { renderStatistics } from './views/statistics.js';
import { renderDetail } from './views/detail.js';
import { renderGoals } from './views/goals.js';
import { renderSettings } from './views/settings.js';
import { renderPomodoro } from './views/pomodoro.js';

let currentView = null;
let currentNav = 'timers';
let routeSeq = 0;

const NAV_ITEMS = [
  { id: 'timers', label: 'Timers', icon: 'timer', hash: '#/timers' },
  { id: 'records', label: 'Records', icon: 'list_alt', hash: '#/records' },
  { id: 'statistics', label: 'Statistics', icon: 'bar_chart', hash: '#/statistics' },
  { id: 'goals', label: 'Goals', icon: 'flag', hash: '#/goals', when: () => !!store.settings.show_goals_tab },
  { id: 'settings', label: 'Settings', icon: 'settings', hash: '#/settings' },
];

function renderNav() {
  if (!store.state) return;
  const items = NAV_ITEMS.filter((item) => !item.when || item.when());
  const pomoRunning = store.pomodoro()?.running;
  const link = (item) => `
    <a class="nav-item ${currentNav === item.id ? 'active' : ''}" href="${item.hash}" ${currentNav === item.id ? 'aria-current="page"' : ''}>
      ${iconHtml(item.icon)}
      <span>${item.label}</span>
      ${item.id === 'timers' && pomoRunning ? '<span class="nav-dot" title="Pomodoro is running"></span>' : ''}
    </a>`;
  document.getElementById('sidebar').innerHTML = `
    <div class="brand">
      <div class="brand-mark">${iconHtml('timer')}</div>
      <div>
        <div class="brand-name">Simple Time Tracker</div>
        <div class="brand-sub">Rust port</div>
      </div>
    </div>
    ${items.map(link).join('')}
    <div class="sidebar-footer">Version ${esc(store.state.version || '')}<br>Your data stays in a local SQLite file.</div>`;
  document.getElementById('bottomnav').innerHTML = items.map(link).join('');
}

const routes = [
  { test: (hash) => /^#\/timers\/?$/.test(hash) || hash === '' || hash === '#/' || hash === '#', nav: 'timers', render: (root) => renderTimers(root) },
  { test: (hash) => /^#\/records(\?.*)?$/.test(hash), nav: 'records', render: (root, params) => renderRecords(root, params) },
  { test: (hash) => /^#\/statistics\/detail(\?.*)?$/.test(hash), nav: 'statistics', render: (root, params) => renderDetail(root, params) },
  { test: (hash) => /^#\/statistics\/?$/.test(hash), nav: 'statistics', render: (root) => renderStatistics(root) },
  { test: (hash) => /^#\/goals\/?$/.test(hash), nav: 'goals', render: (root) => renderGoals(root) },
  { test: (hash) => /^#\/settings\/?$/.test(hash), nav: 'settings', render: (root) => renderSettings(root) },
  { test: (hash) => /^#\/pomodoro\/?$/.test(hash), nav: 'timers', render: (root) => renderPomodoro(root) },
];

async function renderRoute() {
  const hash = window.location.hash || '#/timers';
  const queryIndex = hash.indexOf('?');
  const params = new URLSearchParams(queryIndex >= 0 ? hash.slice(queryIndex + 1) : '');
  const matched = routes.find((route) => route.test(hash));
  if (!matched) {
    window.location.hash = '#/timers';
    return;
  }
  const seq = ++routeSeq;
  if (currentView?.unmount) {
    try { currentView.unmount(); } catch (err) { console.error(err); }
  }
  currentView = null;
  currentNav = matched.nav;
  renderNav();
  const root = document.getElementById('view');
  root.innerHTML = '<div class="loading"><div class="spinner"></div></div>';
  if (window.scrollY > 0) window.scrollTo(0, 0);
  try {
    const view = await matched.render(root, params);
    if (seq !== routeSeq) {
      if (view?.unmount) view.unmount();
      return;
    }
    currentView = view || null;
  } catch (err) {
    console.error(err);
    if (seq !== routeSeq) return;
    root.innerHTML = `
      <div class="empty-block">
        <div class="empty-title">Something went wrong</div>
        <div class="empty-sub">${esc(err?.message || String(err))}</div>
        <div class="row" style="justify-content:center;margin-top:14px">
          <button type="button" class="btn" onclick="window.location.reload()">Reload</button>
        </div>
      </div>`;
  }
}

store.reload = async () => {
  await store.refresh();
  renderNav();
  if (currentView?.reload) {
    try {
      await currentView.reload();
    } catch (err) {
      showError(err);
    }
  } else {
    await renderRoute();
  }
};

store.onThemeChange = () => {
  renderNav();
  if (currentView?.reload) currentView.reload().catch((err) => console.error(err));
};

async function boot() {
  try {
    await store.refresh();
  } catch (err) {
    document.getElementById('view').innerHTML = `
      <div class="empty-block" style="padding-top:60px">
        <div class="empty-title">Cannot reach the Simple Time Tracker server</div>
        <div class="empty-sub">${esc(err?.message || String(err))}</div>
      </div>`;
    return;
  }
  renderNav();
  window.addEventListener('hashchange', () => {
    renderRoute();
  });
  await renderRoute();
  setInterval(() => store.tick(), 250);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) store.tick();
  });
  if ('serviceWorker' in navigator && (location.protocol === 'https:' || location.hostname === 'localhost' || location.hostname === '127.0.0.1')) {
    // When a new service worker takes over (after a deployment), reload once so
    // the page runs the new code instead of the shell the old worker served.
    const hadController = !!navigator.serviceWorker.controller;
    let reloadedForNewWorker = false;
    navigator.serviceWorker.addEventListener('controllerchange', () => {
      if (!hadController || reloadedForNewWorker) return;
      reloadedForNewWorker = true;
      window.location.reload();
    });
    navigator.serviceWorker
      .register('/sw.js', { updateViaCache: 'none' })
      .then((registration) => {
        // Check for an updated worker when the tab comes back to the foreground.
        document.addEventListener('visibilitychange', () => {
          if (!document.hidden) registration.update().catch(() => {});
        });
      })
      .catch((err) => console.warn('Service worker registration failed', err));
  }
}

boot();
