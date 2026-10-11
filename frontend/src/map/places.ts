import { loadPlaces } from './tileWorkerClient'

export type PlaceKind = 'city' | 'town' | 'village' | 'hamlet' | 'peak'

/** A named settlement or peak, for the terrain style's place names. */
export interface Place {
  name: string
  kind: PlaceKind
  lat: number
  lon: number
  /** Peaks only: elevation in metres. */
  ele?: number
}

/** A lon/lat box, and the vector-tile zoom to read it at (deeper zooms carry smaller places). */
export interface PlaceRegion {
  west: number
  south: number
  east: number
  north: number
  zoom: number
}

const tileX = (lon: number, z: number) => Math.floor(((lon + 180) / 360) * 2 ** z)
const tileY = (lat: number, z: number) => {
  const r = (lat * Math.PI) / 180
  return Math.floor(((1 - Math.log(Math.tan(r) + 1 / Math.cos(r)) / Math.PI) / 2) * 2 ** z)
}

/**
 * Every named place in `regions`, read once from OpenMapTiles-schema vector tiles in the tile
 * workers. Names are drawn as screen-space text rather than baked into ground tiles, so they are
 * as sharp as the rest of the interface and never sit blurry while a tile loads.
 */
export async function fetchPlaces(tileJsonUrl: string, regions: PlaceRegion[]): Promise<Place[]> {
  const tileJson = (await (await fetch(tileJsonUrl)).json()) as { tiles: string[]; maxzoom?: number }
  const template = tileJson.tiles[0]
  const tiles: { url: string; x: number; y: number; z: number }[] = []
  for (const r of regions) {
    const z = Math.min(r.zoom, tileJson.maxzoom ?? 14)
    for (let y = tileY(r.north, z); y <= tileY(r.south, z); y++) {
      for (let x = tileX(r.west, z); x <= tileX(r.east, z); x++) {
        tiles.push({ url: template.replace('{z}', String(z)).replace('{x}', String(x)).replace('{y}', String(y)), x, y, z })
      }
    }
  }
  return thin(await loadPlaces(tiles))
}

const PEAK_CELL_DEG = 0.08 // ~8 km

/**
 * Fewer names, so the ones left can be read. Hamlets go (there are hundreds in these valleys), and
 * of the peaks only the highest in each ~8 km cell stays: the summits an operator navigates by.
 */
function thin(places: Place[]): Place[] {
  const peaks = new Map<string, Place>()
  for (const p of places) {
    if (p.kind !== 'peak' || !p.ele) continue
    const cell = `${Math.floor(p.lat / PEAK_CELL_DEG)},${Math.floor(p.lon / PEAK_CELL_DEG)}`
    if ((peaks.get(cell)?.ele ?? 0) < p.ele) peaks.set(cell, p)
  }
  return [...places.filter((p) => p.kind !== 'peak' && p.kind !== 'hamlet'), ...peaks.values()]
}
