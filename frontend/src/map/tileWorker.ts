// Heavy tile work (fetch, image decode, vector tile parsing) runs here, off the main thread.
import { VectorTile } from '@mapbox/vector-tile'
import { PbfReader } from 'pbf'
import { PMTiles } from 'pmtiles'
import type { Area, FeatureTile, LonLat, MapFeatures, Place, PlaceKind, Road, RoadClass, WaterClass, Waterway } from './features'

export interface TerrainRequest {
  kind: 'terrain'
  id: number
  url: string
  samples: number
  /**
   * The tile's pixels are heights at points, edge to edge (pixel p at p/255 of the way across, the node's tiles):
   * each sample is read between them. Otherwise the nearest pixel is taken.
   */
  edgeToEdge?: boolean
}

/** Names, roads, rivers, built-up areas and buildings from a set of vector tiles (see map/features.ts). */
export interface FeaturesRequest {
  kind: 'features'
  id: number
  tiles: FeatureTile[]
}

export type WorkerRequest = TerrainRequest | FeaturesRequest

export type WorkerResponse =
  | { id: number; heights: Float32Array; partial: boolean }
  | { id: number; features: MapFeatures }
  | { id: number; error: string }

const TILE = 256 // pixels per edge of a source elevation tile
const TIMEOUT_MS = 15_000 // a stalled fetch must not hold a worker slot forever
const scope = self as unknown as Worker
let decodeCanvas: OffscreenCanvas | null = null

/**
 * RGBA pixels of an image tile, with encoded values kept exact (no colour management), and whether the server says
 * part of it is drawn flat for want of data (`x-terrain: partial`, the node's terrain).
 */
async function loadPixels(url: string) {
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const partial = res.headers.get('x-terrain') === 'partial'
  const bitmap = await createImageBitmap(await res.blob(), { premultiplyAlpha: 'none', colorSpaceConversion: 'none' })
  decodeCanvas ??= new OffscreenCanvas(TILE, TILE)
  const ctx = decodeCanvas.getContext('2d', { willReadFrequently: true })!
  ctx.drawImage(bitmap, 0, 0, TILE, TILE)
  bitmap.close()
  return { px: ctx.getImageData(0, 0, TILE, TILE).data, partial }
}

/**
 * Elevations (metres) of a whole Terrarium tile: height = R*256 + G + B/256 - 32768, kept as they are. The node has
 * already set the sea to exactly 0 m from GLO-30's water mask and kept land off it (TERRAIN_PLAN.md step 5), so the
 * ground shader, which draws flat 0 m ground as sea, needs nothing more here.
 */
async function terrain(req: TerrainRequest) {
  const { px, partial } = await loadPixels(req.url)
  const dem = new Float32Array(TILE * TILE)
  for (let i = 0; i < dem.length; i++) dem[i] = px[i * 4] * 256 + px[i * 4 + 1] + px[i * 4 + 2] / 256 - 32768
  const n = req.samples
  const heights = new Float32Array(n * n)
  const step = (TILE - 1) / (n - 1)
  if (req.edgeToEdge) {
    for (let row = 0; row < n; row++) {
      const fy = row * step
      const r0 = Math.min(TILE - 2, Math.floor(fy))
      const v = fy - r0
      for (let col = 0; col < n; col++) {
        const fx = col * step
        const c0 = Math.min(TILE - 2, Math.floor(fx))
        const u = fx - c0
        const i = r0 * TILE + c0
        const top = dem[i] + (dem[i + 1] - dem[i]) * u
        const bottom = dem[i + TILE] + (dem[i + TILE + 1] - dem[i + TILE]) * u
        heights[row * n + col] = top + (bottom - top) * v
      }
    }
    return { heights, partial }
  }
  for (let row = 0; row < n; row++) {
    for (let col = 0; col < n; col++) {
      heights[row * n + col] = dem[Math.round(row * step) * TILE + Math.round(col * step)]
    }
  }
  return { heights, partial }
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
  const waterways: Waterway[] = []
  const areas: Area[] = []
  const buildings: LonLat[][] = []
  await Promise.all(
    req.tiles.map(async (t) => {
      const res = await fetch(t.url, { signal: AbortSignal.timeout(TIMEOUT_MS) }).catch(() => null)
      if (!res?.ok) return // a missing tile just has nothing in it
      const tile = new VectorTile(new PbfReader(await res.arrayBuffer()))
      const bounds = tileBounds(t.x, t.y, t.z)
      // Tiles carry a margin of their neighbours' features; each one is kept by the tile it's in.
      const inTile = ([lon, lat]: LonLat) =>
        lon >= bounds.west && lon < bounds.east && lat > bounds.south && lat <= bounds.north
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
        if (!inTile([lon, lat])) return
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

      if (t.waterways.length) {
        // Rivers through tunnels and culverts are underground: left out, as they don't show on the ground.
        each('waterway', (f) => {
          const cls = f.properties.class as WaterClass
          if (f.type !== 2 || !t.waterways.includes(cls) || f.properties.brunnel === 'tunnel') return
          const g = geometry(f)
          const lines = (g.type === 'LineString' ? [g.coordinates] : g.coordinates) as LonLat[][]
          for (const path of lines) if (path.length > 1) waterways.push({ cls, path })
        })
      }

      if (t.areas) {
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

      if (t.buildings) {
        // Overture's footprints where its archive can be read, OpenStreetMap's in this tile if not.
        const archived = t.buildingsArchive ? await archiveTile(t.buildingsArchive, t.x, t.y, t.z).catch(() => null) : null
        const from = archived ?? tile
        // Footprints come merged into multipolygons; every ring is one outline.
        const layer = from.layers.building
        for (let i = 0; i < (layer?.length ?? 0); i++) {
          const f = layer!.feature(i)
          if (f.type !== 3) continue
          const g = geometry(f)
          const polygons = (g.type === 'Polygon' ? [g.coordinates] : g.coordinates) as LonLat[][][]
          for (const rings of polygons) {
            for (const ring of rings) {
              if (ring.length < 4) continue
              // A building on a tile edge is in both tiles: the one holding its middle draws it.
              let w = Infinity, e = -Infinity, s = Infinity, n = -Infinity
              for (const [lon, lat] of ring) {
                w = Math.min(w, lon); e = Math.max(e, lon); s = Math.min(s, lat); n = Math.max(n, lat)
              }
              if (inTile([(w + e) / 2, (s + n) / 2])) buildings.push(ring)
            }
          }
        }
      }
    }),
  )
  return { places: [...places.values()], roads, waterways, areas, buildings }
}

/** Open PMTiles archives by URL: each keeps its directory cached, so a tile costs one range request. */
const archives = new Map<string, PMTiles>()
async function archiveTile(url: string, x: number, y: number, z: number) {
  let archive = archives.get(url)
  if (!archive) archives.set(url, (archive = new PMTiles(url)))
  const res = await archive.getZxy(z, x, y)
  return res ? new VectorTile(new PbfReader(new Uint8Array(res.data))) : null
}

scope.onmessage = async (e: MessageEvent<WorkerRequest>) => {
  const req = e.data
  try {
    if (req.kind === 'terrain') {
      const { heights, partial } = await terrain(req)
      scope.postMessage({ id: req.id, heights, partial } satisfies WorkerResponse, [heights.buffer])
    } else {
      scope.postMessage({ id: req.id, features: await features(req) } satisfies WorkerResponse)
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
