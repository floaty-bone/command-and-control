// Persistent, cache-first storage for map tiles so revisiting an area (or reloading) is instant.
// Only z/x/y tile URLs from known tile hosts are cached; everything else passes through.
const CACHE = 'map-tiles-v1'
const MAX_ENTRIES = 12000
const HOSTS = ['services.arcgisonline.com', 's3.amazonaws.com', 'tiles.openfreemap.org', 'gibs.earthdata.nasa.gov']
const TILE_PATH = /\/\d+\/\d+\/\d+(\.[a-z0-9]+)?$/i

let writes = 0

self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()))

self.addEventListener('fetch', (event) => {
  const req = event.request
  if (req.method !== 'GET') return
  const url = new URL(req.url)
  if (!HOSTS.includes(url.hostname) || !TILE_PATH.test(url.pathname)) return

  event.respondWith(
    (async () => {
      const cache = await caches.open(CACHE)
      const hit = await cache.match(req)
      if (hit) return hit
      const res = await fetch(req)
      if (res.ok) {
        event.waitUntil(
          cache.put(req, res.clone()).then(async () => {
            if (++writes % 300 !== 0) return
            const keys = await cache.keys()
            // Drop the oldest entries (keys are in insertion order) once over budget.
            for (const k of keys.slice(0, Math.max(0, keys.length - MAX_ENTRIES))) await cache.delete(k)
          }),
        )
      }
      return res
    })(),
  )
})
