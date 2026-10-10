// Heavy tile work (fetch, image decode, map rendering) runs here, off the main thread.
import { VectorTile } from '@mapbox/vector-tile'
import { PbfReader } from 'pbf'
import { drawNight } from './nightLights'
import { shadeRelief, TILE } from './relief'
import { drawStreets } from './streets'

export interface TerrainRequest {
  kind: 'terrain'
  id: number
  url: string
  samples: number
}

// Rendered tiles. Each source is the tile `…Depth` levels above x/y/z (sources stop at
// different zooms; deeper tiles magnify a part of them).

/** A dark street-map tile: vector data drawn, then shaded with the terrain. */
export interface StreetsRequest {
  kind: 'streets'
  id: number
  x: number
  y: number
  z: number
  vectorUrl: string
  vectorDepth: number
  elevationUrl: string
  elevationDepth: number
  exaggeration: number
}

/** A close-up night tile: measured night light placed on streets, over a moonlit day photo. */
export interface NightRequest {
  kind: 'night'
  id: number
  x: number
  y: number
  z: number
  vectorUrl: string
  vectorDepth: number
  lightsUrl: string
  lightsDepth: number
  dayUrl: string
  dayDepth: number
}

export type WorkerRequest = TerrainRequest | StreetsRequest | NightRequest
/** A rendered-tile request, before the client assigns its id. */
export type TileJob = Omit<StreetsRequest, 'id'> | Omit<NightRequest, 'id'>

export type WorkerResponse =
  | { id: number; heights: Float32Array }
  | { id: number; image: ImageBitmap }
  | { id: number; error: string }

const TIMEOUT_MS = 15_000 // a stalled fetch must not hold a worker slot forever
const scope = self as unknown as Worker
let decodeCanvas: OffscreenCanvas | null = null
let drawCanvas: OffscreenCanvas | null = null

const context = (canvas: OffscreenCanvas) => canvas.getContext('2d', { willReadFrequently: true })!

/**
 * RGBA pixels of the part of an image tile covering the tile `depth` levels below it,
 * magnified to TILE x TILE. `raw` keeps encoded values exact (no colour management).
 */
async function loadPixels(url: string, x: number, y: number, depth: number, raw = false) {
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
  if (!res.ok) throw new Error(`${res.status} ${url}`)
  const bitmap = await createImageBitmap(
    await res.blob(),
    raw ? { premultiplyAlpha: 'none', colorSpaceConversion: 'none' } : {},
  )
  const span = bitmap.width / 2 ** depth
  decodeCanvas ??= new OffscreenCanvas(TILE, TILE)
  const ctx = context(decodeCanvas)
  ctx.imageSmoothingQuality = 'high'
  ctx.drawImage(bitmap, (x % 2 ** depth) * span, (y % 2 ** depth) * span, span, span, 0, 0, TILE, TILE)
  bitmap.close()
  return ctx.getImageData(0, 0, TILE, TILE).data
}

/** Elevations (metres) of a whole Terrarium tile: height = R*256 + G + B/256 - 32768. */
async function decodeElevation(url: string) {
  const px = await loadPixels(url, 0, 0, 0, true)
  const dem = new Float32Array(TILE * TILE)
  for (let i = 0; i < dem.length; i++) dem[i] = px[i * 4] * 256 + px[i * 4 + 1] + px[i * 4 + 2] / 256 - 32768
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

async function loadVectorTile(url: string) {
  try {
    const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS) })
    return res.ok ? new VectorTile(new PbfReader(await res.arrayBuffer())) : null
  } catch {
    return null // no vector data: the tile is drawn from its other sources
  }
}

async function streets(req: StreetsRequest) {
  const [tile, dem] = await Promise.all([
    loadVectorTile(req.vectorUrl),
    decodeElevation(req.elevationUrl).catch(() => null),
  ])
  drawCanvas ??= new OffscreenCanvas(TILE, TILE)
  const ctx = context(drawCanvas)
  drawStreets(ctx, tile, req.x, req.y, req.z, req.vectorDepth)
  const pixels = ctx.getImageData(0, 0, TILE, TILE)
  if (dem) shadeRelief(pixels.data, dem, req.x, req.y, req.z, req.elevationDepth, req.exaggeration)
  return pixels
}

async function night(req: NightRequest) {
  const [tile, lights, day] = await Promise.all([
    loadVectorTile(req.vectorUrl),
    loadPixels(req.lightsUrl, req.x, req.y, req.lightsDepth),
    loadPixels(req.dayUrl, req.x, req.y, req.dayDepth).catch(() => null),
  ])
  drawCanvas ??= new OffscreenCanvas(TILE, TILE)
  const pixels = drawNight(context(drawCanvas), day, lights, tile, req.x, req.y, req.z, req.vectorDepth)
  return new ImageData(pixels, TILE, TILE)
}

scope.onmessage = async (e: MessageEvent<WorkerRequest>) => {
  const req = e.data
  try {
    if (req.kind === 'terrain') {
      const heights = await terrain(req)
      scope.postMessage({ id: req.id, heights } satisfies WorkerResponse, [heights.buffer])
    } else {
      const pixels = req.kind === 'streets' ? await streets(req) : await night(req)
      // Cesium uploads imagery bitmaps pre-flipped (WebGL can't flip ImageBitmaps itself; its own
      // tile loader requests them the same way), so an unflipped tile would show upside down.
      const image = await createImageBitmap(pixels, { imageOrientation: 'flipY' })
      scope.postMessage({ id: req.id, image } satisfies WorkerResponse, [image])
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
