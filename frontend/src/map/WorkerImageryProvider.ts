import { Credit, Event, WebMercatorTilingScheme, type Request } from 'cesium'
import { TILE } from './relief'
import type { TileJob } from './tileWorker'
import { isBusy, loadTile } from './tileWorkerClient'

const MAX_LEVEL = 20
const VECTOR_MAX_LEVEL = 14 // OpenMapTiles data tops out here; deeper tiles magnify it

/**
 * Cesium imagery provider whose tiles are drawn in our tile workers from several sources
 * (vector data, elevation, other imagery). `job` describes a tile, or returns undefined
 * while it can't be made yet.
 */
export class WorkerImageryProvider {
  readonly tilingScheme = new WebMercatorTilingScheme()
  readonly rectangle = this.tilingScheme.rectangle
  readonly tileWidth = TILE
  readonly tileHeight = TILE
  readonly minimumLevel = 0
  readonly maximumLevel = MAX_LEVEL
  readonly hasAlphaChannel = false
  readonly errorEvent = new Event()
  readonly credit: Credit
  readonly tileDiscardPolicy = undefined
  readonly proxy = undefined
  private job: (x: number, y: number, level: number) => TileJob | undefined

  constructor(credit: string, job: (x: number, y: number, level: number) => TileJob | undefined) {
    this.credit = new Credit(credit)
    this.job = job
  }

  getTileCredits(): Credit[] | undefined {
    return undefined
  }

  requestImage(x: number, y: number, level: number, _request?: Request): Promise<ImageBitmap> | undefined {
    if (isBusy()) return undefined // Cesium retries next frame, in its own priority order
    const job = this.job(x, y, level)
    return job && loadTile(job)
  }

  pickFeatures() {
    return undefined
  }
}

/** URL of the tile `depth` levels above x/y/level, so deeper levels can magnify a source that stops early. */
export function tileUrl(template: string, x: number, y: number, level: number, maxLevel: number) {
  const depth = Math.max(0, level - maxLevel)
  const url = template
    .replace('{z}', String(level - depth))
    .replace('{x}', String(x >> depth))
    .replace('{y}', String(y >> depth))
  return { url, depth }
}

/** The (versioned) tile URL template from a TileJSON; undefined until it has loaded. */
function vectorTiles(tileJsonUrl: string) {
  let template: string | undefined
  fetch(tileJsonUrl)
    .then((r) => r.json())
    .then((j: { tiles: string[] }) => (template = j.tiles[0]))
    .catch((err) => console.warn('Vector tiles unavailable', err))
  return () => template
}

/** Our dark street map (streets.ts), shaded with the terrain's elevation tiles. */
export function streetsProvider(
  tileJson: string,
  credit: string,
  elevation: { tileUrl: string; maxZoom: number },
  exaggeration: number,
) {
  const vectors = vectorTiles(tileJson)
  return new WorkerImageryProvider(credit, (x, y, z) => {
    const template = vectors()
    if (!template) return undefined
    const vector = tileUrl(template, x, y, z, VECTOR_MAX_LEVEL)
    const dem = tileUrl(elevation.tileUrl, x, y, z, elevation.maxZoom)
    return {
      kind: 'streets',
      x,
      y,
      z,
      vectorUrl: vector.url,
      vectorDepth: vector.depth,
      elevationUrl: dem.url,
      elevationDepth: dem.depth,
      exaggeration,
    }
  })
}

/** Close-up night view (nightLights.ts) from measured night lights, streets and day imagery. */
export function nightProvider(
  tileJson: string,
  credit: string,
  lights: { url: string; maxZoom: number },
  day: { url: string; maxZoom: number },
) {
  const vectors = vectorTiles(tileJson)
  return new WorkerImageryProvider(credit, (x, y, z) => {
    const template = vectors()
    if (!template) return undefined
    const vector = tileUrl(template, x, y, z, VECTOR_MAX_LEVEL)
    const light = tileUrl(lights.url, x, y, z, lights.maxZoom)
    const photo = tileUrl(day.url, x, y, z, day.maxZoom)
    return {
      kind: 'night',
      x,
      y,
      z,
      vectorUrl: vector.url,
      vectorDepth: vector.depth,
      lightsUrl: light.url,
      lightsDepth: light.depth,
      dayUrl: photo.url,
      dayDepth: photo.depth,
    }
  })
}
