import {
  Cartesian2,
  Cartesian3,
  Cartographic,
  Color,
  ColorGeometryInstanceAttribute,
  EllipsoidTerrainProvider,
  GeometryInstance,
  Math as CesiumMath,
  PerInstanceColorAppearance,
  PolygonGeometry,
  PolygonHierarchy,
  Primitive,
  sampleTerrain,
  type Viewer,
} from 'cesium'
import { loadBuildings } from './tileWorkerClient'

const Z = 14 // OpenMapTiles building data tops out here
const MAX_CAMERA_HEIGHT = 8000 // metres; buildings only matter when zoomed in
const RADIUS = 1 // tiles around the view centre (3x3)
const MAX_CACHED = 25
const MAX_PER_TILE = 8000
const CHUNK = 400 // polygons per primitive, so main-thread work is spread across frames
const GRID = 4 // each tile is split into GRID x GRID cells so off-screen chunks are frustum-culled
const TERRAIN_LEVEL = 14 // same grid as the building tiles: one terrain tile per building tile

interface Tile {
  x: number
  y: number
  primitives: Primitive[]
}

function lonLatToTile(lon: number, lat: number) {
  const n = 2 ** Z
  const x = Math.floor(((lon + 180) / 360) * n)
  const rad = (lat * Math.PI) / 180
  const y = Math.floor(((1 - Math.asinh(Math.tan(rad)) / Math.PI) / 2) * n)
  return { x, y }
}

const nextTurn = () => new Promise<void>((r) => setTimeout(r, 0))

/**
 * Extruded 3D buildings from OpenMapTiles-schema vector tiles (OpenStreetMap
 * data), placed on the terrain. Provider-agnostic: any server exposing the
 * `building` layer with render_height / render_min_height works.
 * Parsing happens in a worker and geometry is built a chunk at a time.
 */
export class BuildingsLayer {
  private viewer: Viewer
  private tileUrl: Promise<string>
  private tiles = new Map<string, Tile>()
  private generation = 0
  private building = new Set<Primitive>()
  private poll: number | undefined

  constructor(viewer: Viewer, tileJsonUrl: string) {
    this.viewer = viewer
    this.tileUrl = fetch(tileJsonUrl)
      .then((r) => r.json())
      .then((j: { tiles: string[] }) => j.tiles[0])
  }

  private setShown(tile: Tile, show: boolean) {
    for (const p of tile.primitives) {
      p.show = show
      if (show && !p.ready) this.track(p)
    }
  }

  /**
   * Geometry is built in workers but only advances when a frame renders, so keep requesting
   * frames until every visible primitive is ready. Hidden ones don't build, so they're dropped.
   */
  private track(primitive: Primitive) {
    this.building.add(primitive)
    this.poll ??= window.setInterval(() => {
      for (const p of this.building) if (p.isDestroyed() || p.ready || !p.show) this.building.delete(p)
      if (this.building.size > 0 && !this.viewer.isDestroyed()) return this.viewer.scene.requestRender()
      window.clearInterval(this.poll)
      this.poll = undefined
    }, 100)
  }

  /** Load buildings around the view centre, or hide them when zoomed out. */
  update() {
    const { scene, camera } = this.viewer
    if (camera.positionCartographic.height > MAX_CAMERA_HEIGHT) {
      for (const t of this.tiles.values()) this.setShown(t, false)
      scene.requestRender()
      return
    }
    const centre = new Cartesian2(scene.canvas.clientWidth / 2, scene.canvas.clientHeight / 2)
    const ray = camera.getPickRay(centre)
    const hit = ray && scene.globe.pick(ray, scene)
    if (!hit) return
    const c = Cartographic.fromCartesian(hit)
    const mid = lonLatToTile(CesiumMath.toDegrees(c.longitude), CesiumMath.toDegrees(c.latitude))

    const wanted = new Set<string>()
    for (let dx = -RADIUS; dx <= RADIUS; dx++) {
      for (let dy = -RADIUS; dy <= RADIUS; dy++) {
        const x = mid.x + dx
        const y = mid.y + dy
        const key = `${x}/${y}`
        wanted.add(key)
        const existing = this.tiles.get(key)
        if (existing) {
          this.setShown(existing, true)
        } else {
          const tile: Tile = { x, y, primitives: [] }
          this.tiles.set(key, tile)
          void this.load(tile, key)
        }
      }
    }
    // Hide tiles outside the window, and evict extras beyond the cache size.
    for (const [key, t] of this.tiles) if (!wanted.has(key)) this.setShown(t, false)
    for (const [key, t] of this.tiles) {
      if (this.tiles.size <= MAX_CACHED) break
      if (wanted.has(key)) continue
      this.removeTile(t)
      this.tiles.delete(key)
    }
    scene.requestRender()
  }

  private removeTile(tile: Tile) {
    if (this.viewer.isDestroyed()) return
    for (const p of tile.primitives) this.viewer.scene.primitives.remove(p)
    tile.primitives = []
  }

  private async load(tile: Tile, key: string) {
    const generation = this.generation
    const alive = () => generation === this.generation && this.tiles.get(key) === tile && !this.viewer.isDestroyed()
    try {
      const url = (await this.tileUrl)
        .replace('{z}', String(Z))
        .replace('{x}', String(tile.x))
        .replace('{y}', String(tile.y))
      const packed = await loadBuildings(url, tile.x, tile.y, Z, MAX_PER_TILE)
      if (!packed || !alive()) return

      const { coords, ringLengths, polygonRings, top, bottom } = packed
      const count = polygonRings.length

      // Start of each polygon's outer ring in `coords`, for one batched terrain lookup.
      const ringStart = new Uint32Array(ringLengths.length + 1)
      for (let i = 0; i < ringLengths.length; i++) ringStart[i + 1] = ringStart[i] + ringLengths[i]
      const firstRing = new Uint32Array(count)
      for (let p = 0, r = 0; p < count; r += polygonRings[p++]) firstRing[p] = r

      const ground = await this.sampleGround(coords, ringStart, firstRing)
      if (!alive()) return

      // Group polygons into compact cells (by first vertex) so each primitive's bounding volume is
      // small: in a close-up most of them fall outside the view and are culled before drawing.
      let minLon = Infinity, maxLon = -Infinity, minLat = Infinity, maxLat = -Infinity
      for (let p = 0; p < count; p++) {
        const i = ringStart[firstRing[p]] * 2
        minLon = Math.min(minLon, coords[i]); maxLon = Math.max(maxLon, coords[i])
        minLat = Math.min(minLat, coords[i + 1]); maxLat = Math.max(maxLat, coords[i + 1])
      }
      const cells: number[][] = Array.from({ length: GRID * GRID }, () => [])
      for (let p = 0; p < count; p++) {
        const i = ringStart[firstRing[p]] * 2
        const cx = Math.min(GRID - 1, Math.floor(((coords[i] - minLon) / (maxLon - minLon || 1)) * GRID))
        const cy = Math.min(GRID - 1, Math.floor(((coords[i + 1] - minLat) / (maxLat - minLat || 1)) * GRID))
        cells[cy * GRID + cx].push(p)
      }
      const chunks: number[][] = []
      for (const cell of cells) for (let from = 0; from < cell.length; from += CHUNK) chunks.push(cell.slice(from, from + CHUNK))

      // Primitives aren't exaggerated with the terrain, so lift each footprint onto the exaggerated ground.
      const { verticalExaggeration: exaggeration, verticalExaggerationRelativeHeight: relative } = this.viewer.scene

      for (const chunk of chunks) {
        const instances: GeometryInstance[] = []
        for (const p of chunk) {
          const floor = (ground[p] - relative) * exaggeration + relative
          const base = floor + bottom[p]
          const roof = floor + Math.max(top[p], bottom[p] + 2)
          const rings: Cartesian3[][] = []
          for (let r = firstRing[p]; r < firstRing[p] + polygonRings[p]; r++) {
            rings.push(Cartesian3.fromDegreesArray(Array.from(coords.subarray(ringStart[r] * 2, ringStart[r + 1] * 2))))
          }
          const hierarchy = new PolygonHierarchy(
            rings[0],
            rings.slice(1).map((h) => new PolygonHierarchy(h)),
          )
          // Taller buildings are slightly lighter so the skyline reads at a glance.
          const shade = 0.55 + (Math.min(top[p], 120) / 120) * 0.3
          instances.push(
            new GeometryInstance({
              geometry: new PolygonGeometry({
                polygonHierarchy: hierarchy,
                height: base,
                extrudedHeight: roof,
                closeBottom: false, // sits on the ground: never visible
                vertexFormat: PerInstanceColorAppearance.VERTEX_FORMAT,
              }),
              attributes: {
                color: ColorGeometryInstanceAttribute.fromColor(new Color(shade, shade, shade + 0.03, 1)),
              },
            }),
          )
        }
        const primitive = this.viewer.scene.primitives.add(
          new Primitive({
            geometryInstances: instances,
            appearance: new PerInstanceColorAppearance({ flat: false, translucent: false, closed: true }),
            asynchronous: true,
            // Markers are picked in screen space, so skip the per-vertex pick colours and pick pass.
            allowPicking: false,
            vertexCacheOptimize: true,
            interleave: true,
          }),
        ) as Primitive
        tile.primitives.push(primitive)
        this.track(primitive)
        await nextTurn()
        if (!alive()) return
      }
    } catch (err) {
      console.warn('Buildings tile failed', key, err)
      this.tiles.delete(key)
    }
  }

  private async sampleGround(coords: Float64Array, ringStart: Uint32Array, firstRing: Uint32Array): Promise<number[]> {
    const provider = this.viewer.scene.terrainProvider
    const n = firstRing.length
    if (provider instanceof EllipsoidTerrainProvider) return new Array<number>(n).fill(0)
    try {
      const points: Cartographic[] = []
      for (let p = 0; p < n; p++) {
        const i = ringStart[firstRing[p]] * 2
        points.push(Cartographic.fromDegrees(coords[i], coords[i + 1]))
      }
      await sampleTerrain(provider, TERRAIN_LEVEL, points)
      return points.map((pt) => pt.height ?? 0)
    } catch {
      return new Array<number>(n).fill(0)
    }
  }

  dispose() {
    this.generation++
    window.clearInterval(this.poll)
    this.poll = undefined
    this.building.clear()
    for (const t of this.tiles.values()) this.removeTile(t)
    this.tiles.clear()
  }
}
