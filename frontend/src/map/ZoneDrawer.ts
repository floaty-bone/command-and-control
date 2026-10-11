import {
  ArcType,
  CallbackProperty,
  Cartesian3,
  Cartographic,
  Color,
  ColorMaterialProperty,
  Math as CesiumMath,
  SceneTransforms,
  type Cartesian2,
  type Entity,
  type Viewer,
} from 'cesium'
import { advance, metresBetween } from '../data/geo'
import { edgesCross, type LatLon, type ZoneShape } from '../data/zones'
import type { GroundHeight } from './groundPick'

export type DrawShape = 'polygon' | 'circle'

/** What the hint bar says: what to do next, or why the last click was refused. */
export interface DrawStatus {
  text: string
  error?: boolean
}

/** Smallest circle worth drawing; anything less is almost certainly a mis-click. */
const MIN_RADIUS_M = 50
/** How close, in screen pixels, a click must land to the first corner to close the polygon. */
const CLOSE_PX = 12

const DRAFT = Color.fromCssColorString('#0a84ff') // the accent: this is the operator's own action in progress

/** Draft edges are sampled this often, so they follow the ground the zone will actually cover. */
const DRAPE_M = 40
/** ...but never more than this many samples per edge or circle: a long edge must not cost a frame. */
const MAX_SAMPLES = 160

const toLatLon = (c: Cartesian3): LatLon => {
  const g = Cartographic.fromCartesian(c)
  return { lat: CesiumMath.toDegrees(g.latitude), lon: CesiumMath.toDegrees(g.longitude) }
}

/**
 * Drawing a zone on the map. Owns the draft (corners, a rubber-band edge to the cursor, the edge
 * that would close the ring) as Cesium entities, validates as it goes, and reports a finished
 * shape. Depth testing is off, like the finished zone outlines, so it never hides behind a ridge.
 *
 * The draft is **draped**: every edge is sampled along the ground between its corners, like the
 * finished outline. Drawn as straight 3D chords between corners at very different heights, edges
 * could look crossed in an oblique mountain view while not crossing on the ground (or the
 * reverse), so the operator saw one shape and the crossing check judged another.
 */
export class ZoneDrawer {
  private shape: DrawShape | null = null
  private corners: Cartesian3[] = []
  private cursor: Cartesian3 | null = null
  private line: Entity | null = null
  private dots: Entity[] = []
  /** Bumped whenever the draft or the terrain under it changes; the sampled line is reused until then. */
  private rev = 0
  private cache: { rev: number; positions: Cartesian3[] } | null = null
  private onTiles = (pending: number) => {
    if (pending === 0) this.rev++
  }
  private viewer: Viewer
  private ground: GroundHeight
  private onStatus: (status: DrawStatus | null) => void
  private onDone: (shape: ZoneShape) => void

  constructor(
    viewer: Viewer,
    ground: GroundHeight,
    onStatus: (status: DrawStatus | null) => void,
    onDone: (shape: ZoneShape) => void,
  ) {
    this.viewer = viewer
    this.ground = ground
    this.onStatus = onStatus
    this.onDone = onDone
  }

  get active() {
    return this.shape !== null
  }

  start(shape: DrawShape) {
    this.stop()
    this.shape = shape
    this.rev++
    this.viewer.scene.globe.tileLoadProgressEvent.addEventListener(this.onTiles)
    this.line = this.viewer.entities.add({
      polyline: {
        positions: new CallbackProperty(() => this.positions(), false),
        width: 1.5,
        arcType: ArcType.NONE,
        material: new ColorMaterialProperty(DRAFT),
        // @ts-expect-error -- supported at runtime, missing from Cesium's PolylineGraphics typings
        disableDepthTestDistance: Number.POSITIVE_INFINITY,
      },
    })
    this.report()
  }

  stop() {
    this.viewer.scene.globe.tileLoadProgressEvent.removeEventListener(this.onTiles)
    this.rev++
    if (this.line) this.viewer.entities.remove(this.line)
    for (const d of this.dots) this.viewer.entities.remove(d)
    this.line = null
    this.dots = []
    this.corners = []
    this.cursor = null
    this.shape = null
    this.onStatus(null)
    this.viewer.scene.requestRender()
  }

  /** A click on the ground at `hit`, which landed at `at` on screen. */
  click(at: Cartesian2, hit: Cartesian3) {
    if (this.shape === 'circle') return this.clickCircle(hit)
    if (this.shape !== 'polygon') return
    // Back on the first corner: close the ring.
    if (this.corners.length >= 3) {
      const first = SceneTransforms.worldToWindowCoordinates(this.viewer.scene, this.corners[0])
      if (first && Math.hypot(first.x - at.x, first.y - at.y) <= CLOSE_PX) return this.finish()
    }
    if (edgesCross([...this.corners, hit].map(toLatLon), false)) return this.refuse("Edges can't cross")
    this.corners.push(hit)
    this.rev++
    // The first corner is the close target, so it's the one drawn bigger.
    this.addDot(hit, this.corners.length === 1 ? 9 : 6)
    this.report()
  }

  private addDot(at: Cartesian3, pixelSize: number) {
    this.dots.push(
      this.viewer.entities.add({
        position: at,
        point: {
          pixelSize,
          color: Color.WHITE,
          outlineColor: DRAFT,
          outlineWidth: 2,
          disableDepthTestDistance: Number.POSITIVE_INFINITY,
        },
      }),
    )
  }

  private clickCircle(hit: Cartesian3) {
    if (!this.corners.length) {
      this.corners.push(hit)
      this.rev++
      this.addDot(hit, 7) // the centre, so it's clear what the radius is measured from
      return this.report()
    }
    const center = toLatLon(this.corners[0])
    const edge = toLatLon(hit)
    const radiusM = metresBetween(center.lat, center.lon, edge.lat, edge.lon)
    if (radiusM < MIN_RADIUS_M) return this.refuse(`Too small: at least ${MIN_RADIUS_M} m`)
    this.complete({ circle: { center, radiusM } })
  }

  /** The cursor moved over the ground (or off it, `null`): the rubber band follows. */
  move(hit: Cartesian3 | null) {
    if (!this.shape) return
    this.cursor = hit
    this.rev++
    if (this.shape === 'circle' && this.corners.length) this.report()
    this.viewer.scene.requestRender()
  }

  /** Enter: close the polygon from wherever the corners have got to. */
  finish() {
    if (this.shape !== 'polygon') return
    if (this.corners.length < 3) return this.refuse('A zone needs at least 3 corners')
    const ring = this.corners.map(toLatLon)
    if (edgesCross(ring, true)) return this.refuse("Edges can't cross")
    this.complete({ polygon: ring })
  }

  /** Backspace: take back the last corner (or the circle's centre). */
  undo() {
    if (!this.corners.length) return
    this.corners.pop()
    this.rev++
    const dot = this.dots.pop()
    if (dot) this.viewer.entities.remove(dot)
    this.report()
    this.viewer.scene.requestRender()
  }

  private complete(shape: ZoneShape) {
    this.stop()
    this.onDone(shape)
  }

  private refuse(text: string) {
    this.onStatus({ text, error: true })
  }

  private report() {
    const n = this.corners.length
    if (this.shape === 'circle') {
      if (!n) return this.onStatus({ text: 'Click the centre · Esc to cancel' })
      const c = toLatLon(this.corners[0])
      const r = this.cursor ? toLatLon(this.cursor) : c
      const m = Math.round(metresBetween(c.lat, c.lon, r.lat, r.lon))
      return this.onStatus({ text: `Radius ${m} m · click to set · Backspace to move the centre` })
    }
    if (!n) return this.onStatus({ text: 'Click to place the first corner · Esc to cancel' })
    if (n < 3) return this.onStatus({ text: 'Click to add corners · Backspace to undo · Esc to cancel' })
    this.onStatus({ text: 'Click the first corner or press Enter to finish · Backspace to undo' })
  }

  /** The ground height at a point (as drawn, exaggerated), or `fallback` where terrain hasn't loaded. */
  private groundAt(p: LatLon, fallback: number) {
    return this.ground(p.lat, p.lon) ?? fallback
  }

  /** The edge a→b as ground points every ~40 m, excluding b (the next edge starts there). */
  private drape(a: Cartesian3, b: Cartesian3): Cartesian3[] {
    const pa = toLatLon(a)
    const pb = toLatLon(b)
    const ha = Cartographic.fromCartesian(a).height
    const hb = Cartographic.fromCartesian(b).height
    const steps = Math.min(MAX_SAMPLES, Math.max(1, Math.ceil(metresBetween(pa.lat, pa.lon, pb.lat, pb.lon) / DRAPE_M)))
    return Array.from({ length: steps }, (_, s) => {
      const f = s / steps
      const p = { lat: pa.lat + (pb.lat - pa.lat) * f, lon: pa.lon + (pb.lon - pa.lon) * f }
      return Cartesian3.fromDegrees(p.lon, p.lat, this.groundAt(p, ha + (hb - ha) * f))
    })
  }

  /** Sampling the ground is the costly part, so a frame that changed nothing reuses the last line. */
  private positions(): Cartesian3[] {
    if (this.cache?.rev !== this.rev) this.cache = { rev: this.rev, positions: this.draftPositions() }
    return this.cache.positions
  }

  /** The draft as drawn this frame: corners, the edge to the cursor, and the edge back to the start. */
  private draftPositions(): Cartesian3[] {
    if (this.shape === 'circle') {
      if (!this.corners.length || !this.cursor) return []
      const center = this.corners[0]
      const c = toLatLon(center)
      const e = toLatLon(this.cursor)
      const r = metresBetween(c.lat, c.lon, e.lat, e.lon)
      const height = Cartographic.fromCartesian(center).height
      const n = Math.min(MAX_SAMPLES, Math.max(32, Math.ceil((2 * Math.PI * r) / DRAPE_M)))
      return Array.from({ length: n + 1 }, (_, i) => {
        const p = advance(c.lat, c.lon, (i * 360) / n, r)
        return Cartesian3.fromDegrees(p.lon, p.lat, this.groundAt(p, height))
      })
    }
    const points = this.cursor ? [...this.corners, this.cursor] : [...this.corners]
    if (points.length < 2) return points
    const ring = points.length >= 3 ? [...points, points[0]] : points
    const draped: Cartesian3[] = []
    for (let i = 0; i < ring.length - 1; i++) draped.push(...this.drape(ring[i], ring[i + 1]))
    draped.push(ring[ring.length - 1])
    return draped
  }
}
