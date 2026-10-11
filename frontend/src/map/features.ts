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
}

/**
 * A lon/lat box, the vector-tile zoom to read it at, and what to take from it. Each kind of
 * feature should come from one zoom only: the same road or area read at two zooms would be
 * drawn twice.
 */
export interface FeatureRegion {
  west: number
  south: number
  east: number
  north: number
  zoom: number
  places: PlaceKind[]
  roads: RoadClass[]
  areas: boolean
}

/** What one tile is read for: its URL and coordinates, and the region's choice of features. */
export type FeatureTile = Omit<FeatureRegion, 'west' | 'south' | 'east' | 'north' | 'zoom'> & {
  url: string
  x: number
  y: number
  z: number
}

const tileX = (lon: number, z: number) => Math.floor(((lon + 180) / 360) * 2 ** z)
const tileY = (lat: number, z: number) => {
  const r = (lat * Math.PI) / 180
  return Math.floor(((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * 2 ** z)
}

/**
 * The terrain style's ground detail (names, roads, built-up areas), read once from
 * OpenMapTiles-schema vector tiles in the tile workers. All of it is drawn as geometry and text
 * rather than baked into image tiles, so it is as sharp as the rest of the interface and never
 * sits blurry while a tile loads.
 */
export async function fetchFeatures(tileJsonUrl: string, regions: FeatureRegion[]): Promise<MapFeatures> {
  const tileJson = (await (await fetch(tileJsonUrl)).json()) as { tiles: string[]; maxzoom?: number }
  const template = tileJson.tiles[0]
  const tiles: FeatureTile[] = []
  for (const { west, south, east, north, zoom, ...what } of regions) {
    const z = Math.min(zoom, tileJson.maxzoom ?? 14)
    for (let y = tileY(north, z); y <= tileY(south, z); y++) {
      for (let x = tileX(west, z); x <= tileX(east, z); x++) {
        const url = template.replace('{z}', String(z)).replace('{x}', String(x)).replace('{y}', String(y))
        tiles.push({ url, x, y, z, ...what })
      }
    }
  }
  const features = await loadFeatures(tiles)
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
