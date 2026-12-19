// Menyimpan tampilan saja agar aplikasi tetap terbuka saat laptop mati. /api/ tidak pernah disimpan.
const CACHE = 'mw-2';
const FILES = ['/', '/app.js', '/style.css', '/fonts/jakarta.woff2', '/manifest.webmanifest', '/icon-192.png'];

self.addEventListener('install', (e) => e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)).then(() => self.skipWaiting())));
self.addEventListener('activate', (e) => e.waitUntil((async () => {
  await caches.delete('mw-1');
  await self.clients.claim();
})()));
self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== 'GET' || url.origin !== location.origin || !FILES.includes(url.pathname)) return;
  e.respondWith((async () => {
    const cache = await caches.open(CACHE);
    try {
      const fresh = await fetch(e.request);
      // Saat laptop mati, Tailscale bisa menjawab dengan halaman galatnya sendiri.
      if (!fresh.ok) throw new Error(fresh.status);
      await cache.put(url.pathname, fresh.clone());
      return fresh;
    } catch (_) {
      return (await cache.match(url.pathname)) ?? Response.error();
    }
  })());
});
