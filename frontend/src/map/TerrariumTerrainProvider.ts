import {
  Credit,
  Ellipsoid,
  Event,
  HeightmapTerrainData,
  TerrainProvider,
  WebMercatorTilingScheme,
  type Request,
  type TerrainData,
} from 'cesium'
import { isBusy, loadHeights } from './tileWorkerClient'

const SAMPLES = 129 // heights per tile edge (the source PNGs are 256x256)
const MAX_CACHED_TILES = 800

/**
 * Cesium terrain provider for "Terrarium" elevation PNG tiles
 * (height = R*256 + G + B/256 - 32768 metres). Provider-agnostic: works with
 * any XYZ endpoint serving that encoding, including a self-hosted one.
 * Decoding happens in web workers and decoded tiles are kept in an LRU cache,
 * so revisiting an area costs nothing.
 */
export class TerrariumTerrainProvider {
  readonly tilingScheme = new WebMercatorTilingScheme()
  readonly errorEvent = new Event()
  readonly credit: Credit
  readonly hasWaterMask = false
  readonly hasVertexNormals = false
  readonly availability = undefined

  private levelZeroError = TerrainProvider.getEstimatedLevelZeroGeometricErrorForAHeightmap(
    Ellipsoid.WGS84,
    SAMPLES,
    this.tilingScheme.getNumberOfXTilesAtLevel(0),
  )
  private cache = new Map<string, Promise<Float32Array>>()
  /** The same tiles once decoded, for heightAt. Evicted with `cache`. */
  private decoded = new Map<string, Float32Array>()
  private urlTemplate: string
  private maxLevel: number
  private coastline?: string

  /** `coastline`: TileJSON of OpenMapTiles vector tiles whose ocean sets where the sea is. */
  constructor(urlTemplate: string, maxLevel: number, credit: string, coastline?: string) {
    this.urlTemplate = urlTemplate
    this.maxLevel = maxLevel
    this.credit = new Credit(credit)
    this.coastline = coastline
  }

  getLevelMaximumGeometricError(level: number) {
    return this.levelZeroError / (1 << level)
  }

  getTileDataAvailable(_x: number, _y: number, level: number) {
    return level <= this.maxLevel
  }

  loadTileDataAvailability() {
    return undefined
  }

  requestTileGeometry(x: number, y: number, level: number, _request?: Request): Promise<TerrainData> | undefined {
    const key = `${level}/${x}/${y}`
    let heights = this.cache.get(key)
    if (heights) {
      this.cache.delete(key) // refresh LRU position
    } else if (isBusy()) {
      return undefined // Cesium retries next frame, in its own priority order
    } else {
      const url = this.urlTemplate.replace('{z}', String(level)).replace('{x}', String(x)).replace('{y}', String(y))
      heights = loadHeights(url, SAMPLES, { x, y, z: level, coastline: this.coastline })
      heights.then(
        (h) => this.cache.has(key) && this.decoded.set(key, h),
        () => this.cache.delete(key),
      )
    }
    this.cache.set(key, heights)
    if (this.cache.size > MAX_CACHED_TILES) {
      const oldest = this.cache.keys().next().value!
      this.cache.delete(oldest)
      this.decoded.delete(oldest)
    }

    // Cesium may transfer the buffer to a worker, so every request gets its own copy.
    return heights.then(
      (h) => new HeightmapTerrainData({ buffer: h.slice(), width: SAMPLES, height: SAMPLES, childTileMask: 15 }),
    )
  }

  /**
   * Ground height in true metres at a point, from the most detailed tile decoded so far, or
   * undefined before any tile covering it has arrived.
   *
   * This is what the app places things on the ground with, instead of `globe.getHeight`. That
   * ray-casts the tile's mesh, and until Cesium has built a picking index for the tile it tests
   * every one of its ~33,000 triangles: several milliseconds a call. Sampling an outline, a
   * draft edge or a search pattern took hundreds of calls, enough to stall whole seconds. This
   * reads the same heights the mesh is built from, bilinearly, in well under a microsecond.
   */
  heightAt(lat: number, lon: number): number | undefined {
    const latR = Math.max(-MAX_LAT, Math.min(MAX_LAT, (lat * Math.PI) / 180))
    const sin = Math.sin(latR)
    // Web Mercator, as fractions of the whole map: x eastward from the antimeridian, y southward
    // from the top edge. A heightmap tile's rows run north to south, evenly in Mercator y.
    const mx = (lon + 180) / 360
    const my = 0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI)
    for (let level = this.maxLevel; level >= 0; level--) {
      const n = 1 << level
      const fx = mx * n
      const fy = my * n
      const x = Math.min(n - 1, Math.floor(fx))
      const y = Math.min(n - 1, Math.floor(fy))
      const h = this.decoded.get(`${level}/${x}/${y}`)
      if (!h) continue
      const col = (fx - x) * (SAMPLES - 1)
      const row = (fy - y) * (SAMPLES - 1)
      const c0 = Math.min(SAMPLES - 2, Math.floor(col))
      const r0 = Math.min(SAMPLES - 2, Math.floor(row))
      const u = col - c0
      const v = row - r0
      const i = r0 * SAMPLES + c0
      const top = h[i] + (h[i + 1] - h[i]) * u
      const bottom = h[i + SAMPLES] + (h[i + SAMPLES + 1] - h[i + SAMPLES]) * u
      return top + (bottom - top) * v
    }
    return undefined
  }
}

/** Web Mercator's latitude limit, in radians: the map is square, so it stops short of the poles. */
const MAX_LAT = 2 * Math.atan(Math.exp(Math.PI)) - Math.PI / 2
