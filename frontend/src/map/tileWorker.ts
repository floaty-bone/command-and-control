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
  x: number
  y: number
  z: number
  /** TileJSON of OpenMapTiles-schema vector tiles to take the coastline from, if any. */
  coastline?: string
}

/** Names, roads, rivers, built-up areas and buildings from a set of vector tiles (see map/features.ts). */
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
 * Elevations (metres) of a whole Terrarium tile: height = R*256 + G + B/256 - 32768. Kept as they
 * are, below sea level included: plenty of dry land lies below it. Only the coastline (below)
 * decides what is sea.
 */
async function decodeElevation(url: string) {
  const px = await loadPixels(url)
  const dem = new Float32Array(TILE * TILE)
  for (let i = 0; i < dem.length; i++) dem[i] = px[i * 4] * 256 + px[i * 4 + 1] + px[i * 4 + 2] / 256 - 32768
  return dem
}

const COAST_MAX_ZOOM = 14 // the vector tiles' deepest zoom; deeper terrain reads its ancestor
/** Land is kept at least this far above 0 m, so only the sea sits at exactly 0. */
const LAND_GAP_M = 1
/**
 * Land between this and 0 m is noise around sea level (Essaouira's streets read -1 to 1 m) and is
 * lifted to LAND_GAP_M; left alone it drew rings of 0 m contour all over low towns. Real basins
 * below sea level (Sebkha Tah, -63 m) are far deeper and keep their height.
 */
const NOISE_BELOW_M = -5
/** Heights below this, somewhere in the tile, mean it may touch the sea: look the coast up. */
const LOW_M = 20
let coastTemplate: Promise<string> | null = null
let maskCanvas: OffscreenCanvas | null = null

/**
 * Which pixels of terrain tile x/y/z are ocean, from the OpenStreetMap coastline, or null if
 * it couldn't be read. The elevation data alone can't say: a low coastal town (Essaouira's streets
 * read 0-1 m) is as flat as the sea beside it, and there is metres of noise just offshore.
 */
async function oceanMask(tileJson: string, x: number, y: number, z: number) {
  coastTemplate ??= fetch(tileJson)
    .then((r) => r.json() as Promise<{ tiles: string[] }>)
    .then((j) => j.tiles[0])
  coastTemplate.catch(() => (coastTemplate = null)) // try again on a later tile
  const vz = Math.min(z, COAST_MAX_ZOOM)
  const scale = 2 ** (z - vz)
  const vx = Math.floor(x / scale)
  const vy = Math.floor(y / scale)
  const url = (await coastTemplate).replace('{z}', String(vz)).replace('{x}', String(vx)).replace('{y}', String(vy))
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!res.ok) return null
  const layer = new VectorTile(new PbfReader(await res.arrayBuffer())).layers.water
  maskCanvas ??= new OffscreenCanvas(TILE, TILE)
  const ctx = maskCanvas.getContext('2d', { willReadFrequently: true })!
  ctx.setTransform(1, 0, 0, 1, 0, 0)
  ctx.clearRect(0, 0, TILE, TILE)
  // Vector-tile coordinates (0..extent across the tile) to this terrain tile's pixels.
  const k = (TILE * scale) / (layer?.extent ?? 4096)
  ctx.setTransform(k, 0, 0, k, -(x - vx * scale) * TILE, -(y - vy * scale) * TILE)
  ctx.beginPath()
  for (let i = 0; i < (layer?.length ?? 0); i++) {
    const f = layer!.feature(i)
    if (f.type !== 3 || f.properties.class !== 'ocean') continue
    for (const ring of f.loadGeometry()) {
      ring.forEach((p, j) => (j ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)))
      ctx.closePath()
    }
  }
  ctx.fillStyle = '#000'
  ctx.fill('evenodd')
  const px = ctx.getImageData(0, 0, TILE, TILE).data
  const ocean = new Uint8Array(TILE * TILE)
  for (let i = 0; i < ocean.length; i++) ocean[i] = px[i * 4 + 3] >= 128 ? 1 : 0
  return ocean
}

async function terrain(req: TerrainRequest) {
  const dem = await decodeElevation(req.url)
  // The sea is wherever OpenStreetMap's ocean is, and only there: flat at exactly 0 m. Land never
  // sits flat at 0 (see NOISE_BELOW_M), so the ground shader, which draws flat 0 m ground as sea,
  // never takes a low town or a basin below sea level for sea. A coastline that fails to load
  // fails the tile, and Cesium asks for it again, rather than leaving the seabed showing.
  if (req.coastline && dem.some((h) => h < LOW_M)) {
    const ocean = await oceanMask(req.coastline, req.x, req.y, req.z)
    for (let i = 0; i < dem.length; i++) {
      const h = dem[i]
      dem[i] = ocean?.[i] ? 0 : h > NOISE_BELOW_M && h < LAND_GAP_M ? LAND_GAP_M : h
    }
  }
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
      const heights = await terrain(req)
      scope.postMessage({ id: req.id, heights } satisfies WorkerResponse, [heights.buffer])
    } else {
      scope.postMessage({ id: req.id, features: await features(req) } satisfies WorkerResponse)
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
