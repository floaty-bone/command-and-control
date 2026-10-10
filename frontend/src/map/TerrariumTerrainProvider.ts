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
  private urlTemplate: string
  private maxLevel: number

  constructor(urlTemplate: string, maxLevel: number, credit: string) {
    this.urlTemplate = urlTemplate
    this.maxLevel = maxLevel
    this.credit = new Credit(credit)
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
      heights = loadHeights(url, SAMPLES)
      heights.catch(() => this.cache.delete(key))
    }
    this.cache.set(key, heights)
    if (this.cache.size > MAX_CACHED_TILES) this.cache.delete(this.cache.keys().next().value!)

    // Cesium may transfer the buffer to a worker, so every request gets its own copy.
    return heights.then(
      (h) => new HeightmapTerrainData({ buffer: h.slice(), width: SAMPLES, height: SAMPLES, childTileMask: 15 }),
    )
  }
}
