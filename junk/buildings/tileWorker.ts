// Heavy tile work (fetch, image decode, vector-tile parsing) runs here, off the main thread.
import { VectorTile } from '@mapbox/vector-tile'
import { PbfReader } from 'pbf'

export interface TerrainRequest {
  kind: 'terrain'
  id: number
  url: string
  samples: number
}

export interface BuildingsRequest {
  kind: 'buildings'
  id: number
  url: string
  x: number
  y: number
  z: number
  max: number
}

export type WorkerRequest = TerrainRequest | BuildingsRequest

/** Building footprints packed into typed arrays so they transfer without copying. */
export interface PackedBuildings {
  coords: Float64Array // lon,lat pairs, rings back to back (closing point dropped)
  ringLengths: Uint32Array // vertices per ring
  polygonRings: Uint32Array // rings per polygon (first is the outer ring)
  top: Float32Array // render_height per polygon
  bottom: Float32Array // render_min_height per polygon
}

export type WorkerResponse =
  | { id: number; heights: Float32Array }
  | { id: number; buildings: PackedBuildings | null }
  | { id: number; error: string }

const SOURCE = 256
const scope = self as unknown as Worker
let canvas: OffscreenCanvas | null = null

async function terrain(req: TerrainRequest) {
  const res = await fetch(req.url)
  if (!res.ok) throw new Error(`terrain ${res.status}`)
  // Elevation is encoded in RGB, so the pixels must not be colour-managed or premultiplied.
  const bitmap = await createImageBitmap(await res.blob(), {
    premultiplyAlpha: 'none',
    colorSpaceConversion: 'none',
  })
  canvas ??= new OffscreenCanvas(SOURCE, SOURCE)
  const ctx = canvas.getContext('2d', { willReadFrequently: true })!
  ctx.drawImage(bitmap, 0, 0, SOURCE, SOURCE)
  bitmap.close()
  const px = ctx.getImageData(0, 0, SOURCE, SOURCE).data
  const n = req.samples
  const heights = new Float32Array(n * n)
  const step = (SOURCE - 1) / (n - 1)
  for (let row = 0; row < n; row++) {
    for (let col = 0; col < n; col++) {
      const i = (Math.round(row * step) * SOURCE + Math.round(col * step)) * 4
      heights[row * n + col] = px[i] * 256 + px[i + 1] + px[i + 2] / 256 - 32768
    }
  }
  return heights
}

async function buildings(req: BuildingsRequest): Promise<PackedBuildings | null> {
  const res = await fetch(req.url)
  if (!res.ok) return null
  const layer = new VectorTile(new PbfReader(await res.arrayBuffer())).layers.building
  if (!layer) return null

  const coords: number[] = []
  const ringLengths: number[] = []
  const polygonRings: number[] = []
  const top: number[] = []
  const bottom: number[] = []

  for (let i = 0; i < layer.length && polygonRings.length < req.max; i++) {
    const f = layer.feature(i)
    const geo = f.toGeoJSON(req.x, req.y, req.z).geometry
    const polys = geo.type === 'Polygon' ? [geo.coordinates] : geo.type === 'MultiPolygon' ? geo.coordinates : []
    const t = Number(f.properties.render_height ?? 6)
    const b = Number(f.properties.render_min_height ?? 0)
    for (const rings of polys) {
      polygonRings.push(rings.length)
      top.push(t)
      bottom.push(b)
      for (const ring of rings) {
        ringLengths.push(ring.length - 1)
        for (let k = 0; k < ring.length - 1; k++) coords.push(ring[k][0], ring[k][1])
      }
    }
  }
  if (polygonRings.length === 0) return null
  return {
    coords: new Float64Array(coords),
    ringLengths: new Uint32Array(ringLengths),
    polygonRings: new Uint32Array(polygonRings),
    top: new Float32Array(top),
    bottom: new Float32Array(bottom),
  }
}

scope.onmessage = async (e: MessageEvent<WorkerRequest>) => {
  const req = e.data
  try {
    if (req.kind === 'terrain') {
      const heights = await terrain(req)
      scope.postMessage({ id: req.id, heights } satisfies WorkerResponse, [heights.buffer])
    } else {
      const packed = await buildings(req)
      const transfer = packed
        ? [packed.coords.buffer, packed.ringLengths.buffer, packed.polygonRings.buffer, packed.top.buffer, packed.bottom.buffer]
        : []
      scope.postMessage({ id: req.id, buildings: packed } satisfies WorkerResponse, transfer)
    }
  } catch (err) {
    scope.postMessage({ id: req.id, error: String(err) } satisfies WorkerResponse)
  }
}
