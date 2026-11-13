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
/** A tile whose squares are being made (503) is asked for again this often, for at most this long. */
const WAIT_STEP_MS = 2_000
const WAIT_MAX_MS = 60_000
/** While tiles are drawn flat (or partly flat), the node is asked this often whether it has them whole. */
const PROBE_MS = 30_000
/** The most of them asked at one probe. */
const PROBE_MAX = 32

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const statusOf = (e: unknown) => Number(/^(\d{3}) /.exec(String(e instanceof Error ? e.message : e))?.[1] ?? 0)

/**
 * Cesium terrain provider for "Terrarium" elevation PNG tiles (height = R*256 + G + B/256 - 32768 metres), all from
 * the page's node (TERRAIN_PLAN.md steps 4 and 5): the terrain the planner decides on at zoom 9 and deeper, the terrain
 * store's overviews above, the sea already set to exactly 0 m by the node. The browser asks nothing else for terrain,
 * so with the internet cut the map draws as before. Decoding happens in web workers and decoded tiles are kept in an
 * LRU cache, so revisiting an area costs nothing.
 *
 * A tile still being made (503) is waited for, up to a minute. One the node can't give (404, still not made, or the
 * node unreachable) fails, and Cesium draws its parent stretched in its place (at zoom 0, flat at sea level); one the
 * node says is partly flat (`x-terrain: partial`) is drawn as it is. Once the node gives such a tile whole, every such
 * tile is dropped and `onRecovered` called, for the globe to load them again.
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
  private edgeToEdgeFrom: number
  /** Tiles drawn flat or partly flat, by key: their URL. */
  private fallback = new Map<string, string>()
  private probe?: ReturnType<typeof setInterval>
  /** Called once the node gives tiles that were drawn flat: the globe should load its tiles again. */
  onRecovered?: () => void

  /** `edgeToEdgeFrom`: the first zoom whose pixels are heights at points edge to edge (the node's own tiles). */
  constructor(urlTemplate: string, maxLevel: number, credit: string, edgeToEdgeFrom: number) {
    this.urlTemplate = urlTemplate
    this.maxLevel = maxLevel
    this.credit = new Credit(credit)
    this.edgeToEdgeFrom = edgeToEdgeFrom
  }

  destroy() {
    clearInterval(this.probe)
  }

  private url(x: number, y: number, level: number) {
    return this.urlTemplate.replace('{z}', String(level)).replace('{x}', String(x)).replace('{y}', String(y))
  }

  private drawnFlat(key: string, url: string) {
    this.fallback.set(key, url)
    this.probe ??= setInterval(() => void this.check(), PROBE_MS)
  }

  /** A tile from the node: waited for while it's made, flat where the node has none. */
  private async load(key: string, x: number, y: number, level: number): Promise<Float32Array> {
    const url = this.url(x, y, level)
    const began = performance.now()
    for (;;) {
      try {
        const { heights, partial } = await loadHeights(url, SAMPLES, { edgeToEdge: level >= this.edgeToEdgeFrom })
        if (partial) this.drawnFlat(key, url)
        return heights
      } catch (e) {
        if (statusOf(e) === 503 && performance.now() - began < WAIT_MAX_MS) {
          await sleep(WAIT_STEP_MS)
          continue
        }
        this.drawnFlat(key, url)
        // Failed, Cesium draws the parent tile stretched (the store's overview, which every zoom above 0 has) until
        // `onRecovered` has it load again; with no parent, flat at sea level.
        if (level > 0) throw e
        return new Float32Array(SAMPLES * SAMPLES)
      }
    }
  }

  /**
   * Whether the node now gives whole any tile drawn flat (each asked in turn, a few at once, the most recent first);
   * if it does, every such tile is loaded again.
   */
  private async check() {
    const urls = [...this.fallback.values()].reverse().slice(0, PROBE_MAX)
    if (!urls.length) return
    const whole = async (url: string) =>
      fetch(url, { cache: 'no-store' }).then((r) => r.ok && r.headers.get('x-terrain') !== 'partial', () => false)
    let any = false
    for (let i = 0; i < urls.length && !any; i += 4) {
      any = (await Promise.all(urls.slice(i, i + 4).map(whole))).some(Boolean)
    }
    if (!any) return
    for (const key of this.fallback.keys()) {
      this.cache.delete(key)
      this.decoded.delete(key)
    }
    this.fallback.clear()
    clearInterval(this.probe)
    this.probe = undefined
    this.onRecovered?.()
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
      heights = this.load(key, x, y, level)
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
      this.fallback.delete(oldest)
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
