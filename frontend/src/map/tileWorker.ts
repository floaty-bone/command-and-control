// Heavy tile work (fetch, image decode, vector tile parsing) runs here, off the main thread.
import { VectorTile } from '@mapbox/vector-tile'
import { PbfReader } from 'pbf'
import type { Place, PlaceKind } from './places'

export interface TerrainRequest {
  kind: 'terrain'
  id: number
  url: string
  samples: number
}

/** The named places (settlements and peaks) in a set of vector tiles. */
export interface PlacesRequest {
  kind: 'places'
  id: number
  tiles: { url: string; x: number; y: number; z: number }[]
}

export type WorkerRequest = TerrainRequest | PlacesRequest

export type WorkerResponse =
  | { id: number; heights: Float32Array }
  | { id: number; places: Place[] }
  | { id: number; error: string }

const TILE = 256 // pixels per edge of a source elevation tile
const TIMEOUT_MS = 15_000 // a stalled fetch must not hold a worker slot forever
const scope = self as unknown as Worker
let decodeCanvas: OffscreenCanvas | null = null

/** RGBA pixels of an image tile, with encoded values kept exact (no colour management). */
async function loadPixels(url: string) {
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(await res.blob(), { premultiplyAlpha: 'none', colorSpaceConversion: 'none' })
  decodeCanvas ??= new OffscreenCanvas(TILE, TILE)
  const ctx = decodeCanvas.getContext('2d', { willReadFrequently: true })!
  ctx.drawImage(bitmap, 0, 0, TILE, TILE)
  bitmap.close()
  return ctx.getImageData(0, 0, TILE, TILE).data
}

/**
 * Elevations (metres) of a whole Terrarium tile: height = R*256 + G + B/256 - 32768. Clamped at
 * 0: the source has no water mask, so sea pixels decode as noisy bathymetry/encoding error
 * rather than a clean zero, and that noise would go straight into the terrain mesh.
 */
async function decodeElevation(url: string) {
  const px = await loadPixels(url)
  const dem = new Float32Array(TILE * TILE)
  for (let i = 0; i < dem.length; i++) {
    const h = px[i * 4] * 256 + px[i * 4 + 1] + px[i * 4 + 2] / 256 - 32768
    dem[i] = h > 0 ? h : 0
  }
  return dem
}

async function terrain(req: TerrainRequest) {
  const dem = await decodeElevation(req.url)
  const n = req.samples
  const heights = new Float32Array(n * n)
  const step = (TILE - 1) / (n - 1)
  for (let row = 0; row < n; row++) {
    for (let col = 0; col < n; col++) {
      heights[row * n + col] = dem[Math.round(row * step) * TILE + Math.round(col * step)]
    }
  }
  return heights
}

const SETTLEMENTS: readonly string[] = ['city', 'town', 'village', 'hamlet'] satisfies PlaceKind[]

/** A name an operator can read: the Latin-script one where the data has it. */
const nameOf = (p: Record<string, unknown>) =>
  String(p['name:latin'] ?? p.name_en ?? p['name:en'] ?? p.name_int ?? p.name ?? '').trim()

async function places(req: PlacesRequest) {
  const out = new Map<string, Place>()
  await Promise.all(
    req.tiles.map(async ({ url, x, y, z }) => {
      const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) }).catch(() => null)
      if (!res?.ok) return // a missing tile just has no names in it
      const tile = new VectorTile(new PbfReader(await res.arrayBuffer()))
      const read = (layerName: string, kindOf: (p: Record<string, unknown>) => PlaceKind | null) => {
        const layer = tile.layers[layerName]
        for (let i = 0; i < (layer?.length ?? 0); i++) {
          const f = layer!.feature(i)
          const kind = kindOf(f.properties)
          const name = nameOf(f.properties)
          // A name with no Latin letters at all (some only exist in Arabic or Tifinagh here) is
          // left out rather than shown in a script most operators can't read.
          if (!kind || !/[a-z]/i.test(name) || f.type !== 1) continue
          const [lon, lat] = (f.toGeoJSON(x, y, z).geometry as { coordinates: number[] }).coordinates
          const ele = Number(f.properties.ele)
          // The same place appears in every tile that buffers it: keep one.
          out.set(`${kind}:${name}`, { name, kind, lat, lon, ...(Number.isFinite(ele) && ele > 0 && { ele }) })
        }
      }
      read('place', (p) => (SETTLEMENTS.includes(String(p.class)) ? (p.class as PlaceKind) : null))
      read('mountain_peak', (p) => (p.class === 'peak' || p.class === 'volcano' ? 'peak' : null))
    }),
  )
  return [...out.values()]
}

scope.onmessage = async (e: MessageEvent<WorkerRequest>) => {
  const req = e.data
  try {
    if (req.kind === 'terrain') {
      const heights = await terrain(req)
      scope.postMessage({ id: req.id, heights } satisfies WorkerResponse, [heights.buffer])
    } else {
      scope.postMessage({ id: req.id, places: await places(req) } satisfies WorkerResponse)
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
