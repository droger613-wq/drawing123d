// Drawing123D service worker：讓 WASM 版可安裝、離線可用。
//
// 預快取 app shell（install 時一次抓齊）；快取名稱含版號，版號一變就換新快取。
// 版號與 index.html 的 ?v= 參數同步：改版時兩個地方一起改。
// 這個檔案本身不要加 ?v= 參數：瀏覽器每次開啟 App 都會自行檢查 sw.js 是否更新。

const VERSION = '0.39.70';
const CACHE_NAME = `drawing123d-${VERSION}`;

const APP_SHELL = [
  './',
  './index.html',
  './favicon.png?v=0.39.70',
  './drawing123d.js?v=0.39.70',
  './drawing123d_bg.wasm?v=0.39.70',
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME)
      .then((cache) => cache.addAll(APP_SHELL))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(
        keys.filter((key) => key !== CACHE_NAME).map((key) => caches.delete(key)),
      ))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;

  const isNavigation = request.mode === 'navigate'
    || (request.headers.get('accept') || '').includes('text/html');
  const isAppShellAsset = /\.(js|wasm|png)$/.test(url.pathname);

  if (isNavigation) {
    // 導覽 / index.html：network-first，有網路就拿新版；離線或失敗時回快取。
    event.respondWith(
      fetch(request)
        .then((response) => {
          const copy = response.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
          return response;
        })
        .catch(() => caches.match(request, { ignoreSearch: true })
          .then((cached) => cached || caches.match('./index.html'))),
    );
    return;
  }

  if (isAppShellAsset) {
    // JS / WASM / favicon：cache-first。
    // 快取鍵含 ?v= 版號，版號一變就是新 URL，不會吃到舊檔；舊版快取在 activate 時整包刪除。
    event.respondWith(
      caches.match(request).then((cached) => {
        if (cached) return cached;
        return fetch(request).then((response) => {
          const copy = response.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put(request, copy));
          return response;
        });
      }),
    );
  }
});
