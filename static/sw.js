// Service worker: caches the app shell so the interface still opens offline.
// API calls are never cached; tracking data always comes from the server.

const VERSION = 'stt-shell-v1';
const SHELL = [
  '/',
  '/static/app.css',
  '/static/js/main.js',
  '/static/js/api.js',
  '/static/js/store.js',
  '/static/js/format.js',
  '/static/js/icons.js',
  '/static/js/ui.js',
  '/static/js/views/timers.js',
  '/static/js/views/records.js',
  '/static/js/views/statistics.js',
  '/static/js/views/stats_ui.js',
  '/static/js/views/detail.js',
  '/static/js/views/goals.js',
  '/static/js/views/settings.js',
  '/static/js/views/editors.js',
  '/static/js/views/pomodoro.js',
  '/static/fonts/material-symbols-rounded.woff2',
  '/static/fonts/roboto-latin.woff2',
  '/static/icons/icon.svg',
  '/static/icons/icon-192.png',
  '/static/icons/icon-512.png',
  '/manifest.webmanifest',
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(VERSION)
      .then((cache) => cache.addAll(SHELL))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((key) => key !== VERSION).map((key) => caches.delete(key))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith('/api/')) return;

  // App shell navigation: network first so updates show up, cache as fallback.
  if (request.mode === 'navigate') {
    event.respondWith(
      fetch(request)
        .then((response) => {
          const copy = response.clone();
          caches.open(VERSION).then((cache) => cache.put('/', copy)).catch(() => {});
          return response;
        })
        .catch(() => caches.match('/')),
    );
    return;
  }

  // Static assets: cache first, refresh in the background.
  event.respondWith(
    caches.match(request).then((cached) => {
      const network = fetch(request)
        .then((response) => {
          if (response && response.ok) {
            const copy = response.clone();
            caches.open(VERSION).then((cache) => cache.put(request, copy)).catch(() => {});
          }
          return response;
        })
        .catch(() => cached);
      return cached || network;
    }),
  );
});
