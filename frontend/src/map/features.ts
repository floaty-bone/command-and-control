import { loadFeatures } from './tileWorkerClient'

export type PlaceKind = 'city' | 'town' | 'village' | 'peak'
export type RoadClass = 'motorway' | 'trunk' | 'primary' | 'secondary' | 'tertiary'
export type LonLat = [number, number]

/** A named settlement or peak. */
export interface Place {
  name: string
  kind: PlaceKind
  lat: number
  lon: number
  /** OpenMapTiles importance: lower is more important. */
  rank: number
  /** Peaks only: elevation in metres. */
  ele?: number
}

export interface Road {
  cls: RoadClass
  path: LonLat[]
}

/** A built-up area: an outer ring and any holes, each clipped to its tile. */
export interface Area {
  outer: LonLat[]
  holes: LonLat[][]
}

export interface MapFeatures {
  places: Place[]
  roads: Road[]
  areas: Area[]
  /** Building footprints, every ring an outline (outer edges and courtyards alike). */
  buildings: LonLat[][]
}

/**
 * One layer of ground detail: what to read, the vector-tile zoom to read it at, and how near the
 * camera has to be for it. Each kind of feature should come from one tier only: the same road
 * read at two zooms would be drawn twice.
 */
export interface FeatureTier {
  zoom: number
  /** Tiles are read this far around the point the camera is looking at. */
  radiusM: number
  /** And only while the camera is lower than this. */
  maxHeightM: number
  places: PlaceKind[]
  roads: RoadClass[]
  areas: boolean
  buildings: boolean
}

/** What one tile is read for: its URL and coordinates, and the tier's choice of features. */
export type FeatureTile = Omit<FeatureTier, 'zoom' | 'radiusM' | 'maxHeightM'> & {
  url: string
  x: number
  y: number
  z: number
}

export interface TileId {
  x: number
  y: number
  z: number
}

const tileX = (lon: number, z: number) => Math.floor(((lon + 180) / 360) * 2 ** z)
const tileY = (lat: number, z: number) => {
  const r = (lat * Math.PI) / 180
  return Math.floor(((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * 2 ** z)
}
const M_PER_DEG = 111_320

/** The tiles at zoom z within radiusM of a point, nearest first. */
export function tilesAround(lat: number, lon: number, radiusM: number, z: number): TileId[] {
  const dLat = radiusM / M_PER_DEG
  const dLon = radiusM / (M_PER_DEG * Math.max(0.1, Math.cos((lat * Math.PI) / 180)))
  const x0 = tileX(lon - dLon, z), x1 = tileX(lon + dLon, z)
  const y0 = tileY(Math.min(85, lat + dLat), z), y1 = tileY(Math.max(-85, lat - dLat), z)
  const cx = tileX(lon, z), cy = tileY(lat, z)
  const out: TileId[] = []
  for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) out.push({ x, y, z })
  return out.sort((a, b) => Math.hypot(a.x - cx, a.y - cy) - Math.hypot(b.x - cx, b.y - cy))
}

/** The vector tiles' URL template and deepest zoom, from their TileJSON. */
export async function featureSource(tileJsonUrl: string) {
  const tileJson = (await (await fetch(tileJsonUrl)).json()) as { tiles: string[]; maxzoom?: number }
  return { template: tileJson.tiles[0], maxZoom: tileJson.maxzoom ?? 14 }
}

/**
 * The terrain style's ground detail (names, roads, built-up areas, buildings) from one
 * OpenMapTiles-schema vector tile, read in a tile worker. All of it is drawn as geometry and text
 * rather than baked into image tiles, so it is as sharp as the rest of the interface and never
 * sits blurry while a tile loads.
 */
export async function fetchFeatureTile(template: string, tier: FeatureTier, { x, y, z }: TileId): Promise<MapFeatures> {
  const { places, roads, areas, buildings } = tier
  const url = template.replace('{z}', String(z)).replace('{x}', String(x)).replace('{y}', String(y))
  const features = await loadFeatures([{ url, x, y, z, places, roads, areas, buildings }])
  return { ...features, places: thin(features.places) }
}

const PEAK_CELL_DEG = 0.15 // ~15 km
const VILLAGE_CELL_DEG = 0.04 // ~4 km

/**
 * Few enough names to read the map through. Of the peaks, only the highest in each ~15 km cell;
 * of the villages, only the most important in each ~4 km cell. Cities and towns all stay.
 */
function thin(places: Place[]): Place[] {
  const best = new Map<string, Place>()
  const keep: Place[] = []
  for (const p of places) {
    const size = p.kind === 'peak' ? PEAK_CELL_DEG : p.kind === 'village' ? VILLAGE_CELL_DEG : 0
    if (!size) {
      keep.push(p)
      continue
    }
    const cell = `${p.kind}:${Math.floor(p.lat / size)},${Math.floor(p.lon / size)}`
    const held = best.get(cell)
    const better = p.kind === 'peak' ? (p.ele ?? 0) > (held?.ele ?? -1) : p.rank < (held?.rank ?? Infinity)
    if (!held || better) best.set(cell, p)
  }
  return [...keep, ...best.values()]
}
