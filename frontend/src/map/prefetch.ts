import type { TileLayer } from './basemap'

/** A lon/lat box to pull in, and the zoom levels to pull it in at. */
export interface Region {
  west: number
  south: number
  east: number
  north: number
  minLevel: number
  maxLevel: number
}

export interface WarmOptions {
  /** Raster layers of the active style. Vector/worker-rendered layers are skipped. */
  layers: TileLayer[]
  terrain?: { tileUrl: string; maxZoom: number }
  regions: Region[]
  /** Hard ceiling on requests, so a wide region can never spiral into a huge crawl. */
  budget?: number
  concurrency?: number
}

const lonToTileX = (lon: number, z: number) => ((lon + 180) / 360) * 2 ** z
const latToTileY = (lat: number, z: number) => {
  const r = (lat * Math.PI) / 180
  return ((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * 2 ** z
}

function fill(template: string, x: number, y: number, z: number, subdomains?: string) {
  const url = template
    .replace('{z}', String(z))
    .replace('{x}', String(x))
    .replace('{y}', String(y))
  if (!subdomains || !url.includes('{s}')) return url
  return url.replace('{s}', subdomains[(x + y) % subdomains.length])
}

/**
 * Every tile URL covering `regions`, shallowest level first so coarse detail is in
 * place before the deep levels arrive.
 */
export function enumerateTiles({ layers, terrain, regions, budget = 2500 }: WarmOptions): string[] {
  const urls: string[] = []
  const seen = new Set<string>()
  const deepest = Math.max(...regions.map((r) => r.maxLevel))

  for (let z = 0; z <= deepest; z++) {
    for (const region of regions) {
      if (z < region.minLevel || z > region.maxLevel) continue
      const x0 = Math.floor(lonToTileX(region.west, z))
      const x1 = Math.floor(lonToTileX(region.east, z))
      const y0 = Math.floor(latToTileY(region.north, z))
      const y1 = Math.floor(latToTileY(region.south, z))
      for (let y = y0; y <= y1; y++) {
        for (let x = x0; x <= x1; x++) {
          const sources: (string | undefined)[] = [
            ...layers.map((l) => (z <= l.maxZoom ? fill(l.url, x, y, z, l.subdomains) : undefined)),
            terrain && z <= terrain.maxZoom ? fill(terrain.tileUrl, x, y, z) : undefined,
          ]
          for (const url of sources) {
            if (!url || seen.has(url)) continue
            seen.add(url)
            urls.push(url)
            if (urls.length >= budget) return urls
          }
        }
      }
    }
  }
  return urls
}

/**
 * Pulls the tiles around the area of interest into the service worker's cache
 * (public/tile-sw.js) so exploring it is served from disk instead of waiting on the
 * network — which is what makes new detail appear late and pop in.
 *
 * Requests go out at low priority, a few at a time, so they never compete with the
 * tiles the camera needs right now. Failures are ignored: this is only a warm-up.
 *
 * Returns a function that stops it.
 */
export function warmTileCache(options: WarmOptions): () => void {
  // Kept below the browser's per-host connection limit so the warm-up can never crowd out
  // the requests Cesium is making for what is on screen.
  const { concurrency = 3 } = options
  const controller = new AbortController()

  // Tens of megabytes is not something to spend on a metered connection uninvited.
  const connection = (navigator as { connection?: { saveData?: boolean } }).connection
  if (connection?.saveData) return () => {}

  const urls = enumerateTiles(options)

  const run = async () => {
    let next = 0
    const fetcher = async () => {
      while (next < urls.length && !controller.signal.aborted) {
        const url = urls[next++]
        try {
          const res = await fetch(url, {
            signal: controller.signal,
            // Chrome honours this: the warm-up yields to the live view's own tile requests.
            priority: 'low',
          } as RequestInit)
          // Read it so the response completes; the worker caches its own clone.
          if (res.ok) await res.blob()
        } catch {
          /* offline, 404 outside coverage, or aborted: nothing to do */
        }
      }
    }
    await Promise.all(Array.from({ length: concurrency }, fetcher))
  }

  // Let the map get on screen and settle first.
  const start = setTimeout(run, 2_000)
  return () => {
    clearTimeout(start)
    controller.abort()
  }
}
