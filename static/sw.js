// Service worker: caches the app shell so the interface still opens offline.
//
// Caching strategy:
// - /api/* is never cached; tracking data always comes from the server.
// - App code (HTML, JavaScript, CSS, manifest) is network-first: every load
//   revalidates with the server and falls back to the cache only when offline.
//   This is what makes a new version show up on the first reload instead of
//   serving stale files from the cache.
// - Fonts and icons are cache-first with a background refresh; they change
//   rarely.

// Bump this whenever the shell file list or the caching strategy changes.
// The old cache is deleted on activate.
const VERSION = 'stt-shell-v2';

const SHELL = [
  '/',
  '/static/app.css',
  '/manifest.webmanifest',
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
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches
      .open(VERSION)
      .then((cache) =>
        // cache: 'reload' bypasses the HTTP cache so a new shell never waits on
        // stale browser-cached copies.
        Promise.all(
          SHELL.map((url) =>
            fetch(new Request(url, { cache: 'reload' }))
              .then((response) => (response && response.ok ? cache.put(url, response) : undefined))
              .catch(() => undefined),
          ),
        ),
      )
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

function isCodeAsset(pathname) {
  return (
    pathname === '/' ||
    pathname === '/index.html' ||
    pathname === '/static/app.css' ||
    pathname.startsWith('/static/js/') ||
    pathname === '/manifest.webmanifest'
  );
}

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith('/api/')) return;

  // Navigations and app code: network first, cached shell as offline fallback.
  if (request.mode === 'navigate' || isCodeAsset(url.pathname)) {
    event.respondWith(
      fetch(new Request(request.url, { cache: 'no-cache' }))
        .then((response) => {
          if (response && response.ok) {
            const copy = response.clone();
            const cacheKey = request.mode === 'navigate' ? '/' : url.pathname + url.search;
            caches.open(VERSION).then((cache) => cache.put(cacheKey, copy)).catch(() => {});
          }
          return response;
        })
        .catch(async () => {
          const cacheKey = request.mode === 'navigate' ? '/' : url.pathname + url.search;
          const cached = await caches.match(cacheKey);
          if (cached) return cached;
          return (await caches.match('/')) || Response.error();
        }),
    );
    return;
  }

  // Fonts and icons: cache first, refresh in the background.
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
