// Heavy tile work (fetch, image decode, vector tile parsing) runs here, off the main thread.
import { VectorTile } from '@mapbox/vector-tile'
import { PbfReader } from 'pbf'
import type { Area, FeatureTile, LonLat, MapFeatures, Place, PlaceKind, Road, RoadClass } from './features'

export interface TerrainRequest {
  kind: 'terrain'
  id: number
  url: string
  samples: number
}

/** Names, roads and built-up areas from a set of vector tiles (see map/features.ts). */
export interface FeaturesRequest {
  kind: 'features'
  id: number
  tiles: FeatureTile[]
}

export type WorkerRequest = TerrainRequest | FeaturesRequest

export type WorkerResponse =
  | { id: number; heights: Float32Array }
  | { id: number; features: MapFeatures }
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

/** A name an operator can read: the Latin-script one where the data has it. */
const nameOf = (p: Record<string, unknown>) =>
  String(p['name:latin'] ?? p.name_en ?? p['name:en'] ?? p.name_int ?? p.name ?? '').trim()

const BUILT_UP: readonly string[] = ['residential', 'suburb', 'neighbourhood', 'commercial', 'retail', 'industrial']

/** Tile x/y/z's bounds in degrees. Web Mercator tile edges are meridians and parallels. */
function tileBounds(x: number, y: number, z: number) {
  const n = 2 ** z
  const lat = (row: number) => (Math.atan(Math.sinh(Math.PI * (1 - (2 * row) / n))) * 180) / Math.PI
  return { west: (x / n) * 360 - 180, east: ((x + 1) / n) * 360 - 180, north: lat(y), south: lat(y + 1) }
}

/**
 * A ring clipped to a lon/lat box (Sutherland-Hodgman). Vector tiles carry a buffer of geometry
 * past their edges, so neighbouring tiles' polygons overlap; a translucent fill drawn from both
 * would show the overlap as a darker seam. Clipped to its own tile, each piece is drawn once.
 */
function clipRing(ring: LonLat[], b: ReturnType<typeof tileBounds>): LonLat[] {
  const edges: [(p: LonLat) => boolean, (a: LonLat, c: LonLat) => LonLat][] = [
    [(p) => p[0] >= b.west, (a, c) => cross(a, c, 0, b.west)],
    [(p) => p[0] <= b.east, (a, c) => cross(a, c, 0, b.east)],
    [(p) => p[1] >= b.south, (a, c) => cross(a, c, 1, b.south)],
    [(p) => p[1] <= b.north, (a, c) => cross(a, c, 1, b.north)],
  ]
  let out = ring
  for (const [inside, at] of edges) {
    const input = out
    out = []
    for (let i = 0; i < input.length; i++) {
      const cur = input[i]
      const prev = input[(i + input.length - 1) % input.length]
      if (inside(cur)) {
        if (!inside(prev)) out.push(at(prev, cur))
        out.push(cur)
      } else if (inside(prev)) out.push(at(prev, cur))
    }
    if (!out.length) break
  }
  return out
}
/** Where segment a→c crosses the line `axis` = v. */
function cross(a: LonLat, c: LonLat, axis: 0 | 1, v: number): LonLat {
  const t = (v - a[axis]) / (c[axis] - a[axis])
  return [a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]
}

async function features(req: FeaturesRequest): Promise<MapFeatures> {
  const places = new Map<string, Place>()
  const roads: Road[] = []
  const areas: Area[] = []
  await Promise.all(
    req.tiles.map(async (t) => {
      const res = await fetch(t.url, { signal: AbortSignal.timeout(TIMEOUT_MS) }).catch(() => null)
      if (!res?.ok) return // a missing tile just has nothing in it
      const tile = new VectorTile(new PbfReader(await res.arrayBuffer()))
      const each = (layerName: string, fn: (f: ReturnType<VectorTile['layers'][string]['feature']>) => void) => {
        const layer = tile.layers[layerName]
        for (let i = 0; i < (layer?.length ?? 0); i++) fn(layer!.feature(i))
      }
      const geometry = (f: { toGeoJSON: (x: number, y: number, z: number) => { geometry: unknown } }) =>
        f.toGeoJSON(t.x, t.y, t.z).geometry as { type: string; coordinates: unknown }

      const addPlace = (f: { type: number; properties: Record<string, unknown> }, kind: PlaceKind) => {
        const name = nameOf(f.properties)
        // A name with no Latin letters (some here exist only in Arabic or Tifinagh) is left out
        // rather than shown in a script most operators can't read.
        if (!t.places.includes(kind) || !/[a-z]/i.test(name) || f.type !== 1) return
        const [lon, lat] = geometry(f as never).coordinates as LonLat
        const ele = Number(f.properties.ele)
        const rank = Number(f.properties.rank)
        // The same place appears in every tile that buffers it: keep one.
        places.set(`${kind}:${name}`, {
          name, kind, lat, lon,
          rank: Number.isFinite(rank) ? rank : 99,
          ...(Number.isFinite(ele) && ele > 0 && { ele }),
        })
      }
      each('place', (f) => addPlace(f, f.properties.class as PlaceKind))
      each('mountain_peak', (f) => f.properties.class === 'peak' && addPlace(f, 'peak'))

      if (t.roads.length) {
        each('transportation', (f) => {
          const cls = f.properties.class as RoadClass
          if (f.type !== 2 || !t.roads.includes(cls)) return
          const g = geometry(f)
          const lines = (g.type === 'LineString' ? [g.coordinates] : g.coordinates) as LonLat[][]
          for (const path of lines) if (path.length > 1) roads.push({ cls, path })
        })
      }

      if (t.areas) {
        const bounds = tileBounds(t.x, t.y, t.z)
        each('landuse', (f) => {
          if (f.type !== 3 || !BUILT_UP.includes(String(f.properties.class))) return
          const g = geometry(f)
          const polygons = (g.type === 'Polygon' ? [g.coordinates] : g.coordinates) as LonLat[][][]
          for (const [outer, ...holes] of polygons) {
            const clipped = clipRing(outer, bounds)
            if (clipped.length < 3) continue
            areas.push({ outer: clipped, holes: holes.map((h) => clipRing(h, bounds)).filter((h) => h.length >= 3) })
          }
        })
      }
    }),
  )
  return { places: [...places.values()], roads, areas }
}

scope.onmessage = async (e: MessageEvent<WorkerRequest>) => {
  const req = e.data
  try {
    if (req.kind === 'terrain') {
      const heights = await terrain(req)
      scope.postMessage({ id: req.id, heights } satisfies WorkerResponse, [heights.buffer])
    } else {
      scope.postMessage({ id: req.id, features: await features(req) } satisfies WorkerResponse)
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
