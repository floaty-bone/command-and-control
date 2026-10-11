import {
  ArcType,
  Cartesian3,
  Cartographic,
  Color,
  ColorMaterialProperty,
  Math as CesiumMath,
  PolylineDashMaterialProperty,
  SceneTransforms,
  type Cartesian2,
  type Entity,
  type Viewer,
} from 'cesium'
import { advance, bearingTo, M_PER_DEG, metresBetween } from '../data/geo'
import { edgesCross, type LatLon, type ZoneShape } from '../data/zones'
import type { GroundHeight } from './groundPick'

export type DrawShape = 'polygon' | 'circle'

/** What the hint bar says: what to do next, or why the last click was refused. */
export interface DrawStatus {
  text: string
  error?: boolean
}

/** One leg of the draft: from node `i` to the next, as the panel lists it. */
export interface DraftLeg {
  bearing: number
  lengthM: number
}

/**
 * The draft as the coordinate panel sees it. Published on every change, so the panel is a plain
 * view of the drawer's state rather than a second copy of it.
 */
export interface DraftState {
  shape: DrawShape
  /** Polygon corners in order, or the single centre of a circle. */
  nodes: LatLon[]
  /** Circle only: the radius in metres, from the cursor until it is typed. */
  radiusM: number | null
  legs: DraftLeg[]
  perimeterM: number
  areaM2: number
  /** Whether `finish()` would be accepted now. */
  canFinish: boolean
  /** Which node the panel and the map are both highlighting. */
  selected: number | null
  status: DrawStatus
}

/** Smallest circle worth drawing; anything less is almost certainly a mis-click. */
const MIN_RADIUS_M = 50
/** How close, in screen pixels, a click must land to the first corner to close the polygon. */
const CLOSE_PX = 12

const DRAFT = Color.fromCssColorString('#0a84ff') // the accent: this is the operator's own action in progress

/** Draft edges are sampled this often, so they follow the ground the zone will actually cover. */
const DRAPE_M = 40
/** True metres above the sampled ground, clear of z-fighting with it (as the finished zones are). */
const DRAFT_LIFT_M = 8
/**
 * ...but the placed edges share one budget of samples for the whole draft, so a zone drawn across
 * 50 km costs the same to drape as one across 500 m. Spacing is widened to fit.
 */
const SAMPLE_BUDGET = 900
/** The rubber band is redrawn on every mouse move, so it gets a much smaller budget of its own. */
const BAND_BUDGET = 120
/**
 * How long after terrain stops streaming the draft is re-draped. Tile loading reaches zero pending
 * many times a second while the camera moves; re-sampling on each of those was the freeze.
 */
const RESAMPLE_IDLE_MS = 350

const toLatLon = (c: Cartesian3): LatLon => {
  const g = Cartographic.fromCartesian(c)
  return { lat: CesiumMath.toDegrees(g.latitude), lon: CesiumMath.toDegrees(g.longitude) }
}

/** A draft node: where it is, and the height to draw it at before terrain has streamed in. */
interface Node extends LatLon {
  /** Fallback height, from the pick that created it. */
  h: number
}

const asNode = (c: Cartesian3): Node => ({ ...toLatLon(c), h: Cartographic.fromCartesian(c).height })

/** Shoelace area of a ring, in m², on a flat frame centred on its first point. */
function ringAreaM2(ring: LatLon[]): number {
  if (ring.length < 3) return 0
  const cos = Math.cos((ring[0].lat * Math.PI) / 180)
  const p = ring.map((q) => ({ x: (q.lon - ring[0].lon) * M_PER_DEG * cos, y: (q.lat - ring[0].lat) * M_PER_DEG }))
  let twice = 0
  for (let i = 0, j = p.length - 1; i < p.length; j = i++) twice += p[j].x * p[i].y - p[i].x * p[j].y
  return Math.abs(twice) / 2
}

/**
 * Drawing a zone on the map. Owns the draft (nodes, a rubber-band edge to the cursor, the edge
 * that would close the ring) as Cesium entities, validates as it goes, and reports a finished
 * shape. Depth testing is off, like the finished zone outlines, so it never hides behind a ridge.
 *
 * The draft is **draped**: every edge is sampled along the ground between its nodes, like the
 * finished outline. Drawn as straight 3D chords between nodes at very different heights, edges
 * could look crossed in an oblique mountain view while not crossing on the ground (or the
 * reverse), so the operator saw one shape and the crossing check judged another.
 *
 * Nothing here is drawn from a `CallbackProperty`. A non-constant property is re-read every frame,
 * and assigning a polyline's positions rebuilds its geometry whether or not the value changed — so
 * the draft used to re-upload a few thousand points on every frame the camera moved, which is what
 * froze the map while sketching. Instead the line is written only when the draft actually changes,
 * and it is split in two: the placed edges (rare, dense) and the rubber band (every mouse move,
 * deliberately coarse).
 */
export class ZoneDrawer {
  private shape: DrawShape | null = null
  private nodes: Node[] = []
  private cursor: Node | null = null
  /** Circle only: the radius once typed. Until then it follows the cursor. */
  private typedRadiusM: number | null = null
  private selected: number | null = null
  private status: DrawStatus = { text: '' }

  /** The placed edges: solid, dense, rewritten only when the nodes or the terrain change. */
  private placedLine: Entity | null = null
  /** The legs touching the cursor: dashed, coarse, rewritten on every mouse move. */
  private bandLine: Entity | null = null
  private dots: Entity[] = []
  private tags: Entity[] = []

  /** Set when the placed edges need re-draping; cleared by `syncPlaced`. */
  private placedDirty = true
  private resampleTimer: number | undefined
  private cameraMoving = false

  private onTiles = (pending: number) => {
    // Terrain refined under the draft. Re-drape once it has settled and the camera has stopped,
    // never per event: while zooming this fires continuously.
    if (pending !== 0) return
    this.scheduleResample()
  }
  private onMoveStart = () => {
    this.cameraMoving = true
  }
  private onMoveEnd = () => {
    this.cameraMoving = false
    this.scheduleResample()
  }

  private viewer: Viewer
  private ground: GroundHeight
  private onDone: (shape: ZoneShape) => void
  /** The only thing published: the panel is a view of this, hint text included. */
  private onDraft: (draft: DraftState | null) => void
  private tag: (fill: Color, lift?: number) => Record<string, unknown>

  constructor(
    viewer: Viewer,
    ground: GroundHeight,
    onDone: (shape: ZoneShape) => void,
    onDraft: (draft: DraftState | null) => void,
    tag: (fill: Color, lift?: number) => Record<string, unknown>,
  ) {
    this.viewer = viewer
    this.ground = ground
    this.onDone = onDone
    this.onDraft = onDraft
    this.tag = tag
  }

  get active() {
    return this.shape !== null
  }

  start(shape: DrawShape) {
    this.stop()
    this.shape = shape
    this.placedDirty = true
    const scene = this.viewer.scene
    scene.globe.tileLoadProgressEvent.addEventListener(this.onTiles)
    scene.camera.moveStart.addEventListener(this.onMoveStart)
    scene.camera.moveEnd.addEventListener(this.onMoveEnd)
    this.placedLine = this.viewer.entities.add({
      polyline: {
        positions: [],
        width: 1.75,
        arcType: ArcType.NONE,
        material: new ColorMaterialProperty(DRAFT),
        // @ts-expect-error -- supported at runtime, missing from Cesium's PolylineGraphics typings
        disableDepthTestDistance: Number.POSITIVE_INFINITY,
      },
    })
    // Dashed: what the shape *would* be, as against the edges already committed.
    this.bandLine = this.viewer.entities.add({
      polyline: {
        positions: [],
        width: 1.5,
        arcType: ArcType.NONE,
        material: new PolylineDashMaterialProperty({ color: DRAFT.withAlpha(0.85), dashLength: 9 }),
        // @ts-expect-error -- supported at runtime, missing from Cesium's PolylineGraphics typings
        disableDepthTestDistance: Number.POSITIVE_INFINITY,
      },
    })
    this.report()
  }

  stop() {
    const scene = this.viewer.scene
    scene.globe.tileLoadProgressEvent.removeEventListener(this.onTiles)
    scene.camera.moveStart.removeEventListener(this.onMoveStart)
    scene.camera.moveEnd.removeEventListener(this.onMoveEnd)
    clearTimeout(this.resampleTimer)
    this.resampleTimer = undefined
    for (const e of [this.placedLine, this.bandLine, ...this.dots, ...this.tags]) {
      if (e) this.viewer.entities.remove(e)
    }
    this.placedLine = null
    this.bandLine = null
    this.dots = []
    this.tags = []
    this.nodes = []
    this.cursor = null
    this.typedRadiusM = null
    this.selected = null
    this.shape = null
    this.onDraft(null)
    this.viewer.scene.requestRender()
  }

  // --- Clicking on the map ------------------------------------------------

  /** A click on the ground at `hit`, which landed at `at` on screen. */
  click(at: Cartesian2, hit: Cartesian3) {
    if (this.shape === 'circle') return this.clickCircle(hit)
    if (this.shape !== 'polygon') return
    // Back on the first node: close the ring.
    if (this.nodes.length >= 3) {
      const first = this.positionOf(0)
      const window_ = first && SceneTransforms.worldToWindowCoordinates(this.viewer.scene, first)
      if (window_ && Math.hypot(window_.x - at.x, window_.y - at.y) <= CLOSE_PX) return this.finish()
    }
    const node = asNode(hit)
    if (edgesCross([...this.nodes, node], false)) return this.refuse("Edges can't cross")
    this.nodes.push(node)
    this.selected = this.nodes.length - 1
    this.changed()
  }

  private clickCircle(hit: Cartesian3) {
    if (!this.nodes.length) {
      this.nodes.push(asNode(hit))
      this.selected = 0
      return this.changed()
    }
    const edge = toLatLon(hit)
    const c = this.nodes[0]
    const radiusM = metresBetween(c.lat, c.lon, edge.lat, edge.lon)
    if (radiusM < MIN_RADIUS_M) return this.refuse(`Too small: at least ${MIN_RADIUS_M} m`)
    this.complete({ circle: { center: this.latLon(c), radiusM } })
  }

  /** The cursor moved over the ground (or off it, `null`): the rubber band follows. */
  move(hit: Cartesian3 | null) {
    if (!this.shape) return
    this.cursor = hit ? asNode(hit) : null
    this.syncBand()
    if (this.shape === 'circle' && this.nodes.length && this.typedRadiusM === null) this.publish()
    this.viewer.scene.requestRender()
  }

  // --- Editing the draft by the numbers -----------------------------------

  /** Move node `i` to an exact position, keeping it on the ground. Refused if the edges would cross. */
  setNode(i: number, lat: number, lon: number) {
    const node = this.nodes[i]
    if (!node) return
    if (!Number.isFinite(lat) || !Number.isFinite(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) {
      return this.refuse('Out of range')
    }
    const moved: Node = { lat, lon, h: node.h }
    if (this.shape === 'polygon') {
      const ring = this.nodes.map((n, k) => (k === i ? moved : this.latLon(n)))
      if (edgesCross(ring, ring.length >= 3)) return this.refuse("Edges can't cross")
    }
    this.nodes[i] = moved
    this.selected = i
    this.changed()
  }

  /** Circle only: set the radius in metres outright. */
  setRadius(radiusM: number) {
    if (this.shape !== 'circle' || !this.nodes.length) return
    if (!Number.isFinite(radiusM) || radiusM < MIN_RADIUS_M) return this.refuse(`At least ${MIN_RADIUS_M} m`)
    this.typedRadiusM = radiusM
    this.changed()
  }

  /**
   * Add a node after `i`: on the midpoint of that leg, so the new one lands on the shape rather
   * than somewhere the operator has to go and find. After the last node it continues the last leg.
   */
  insertNodeAfter(i: number) {
    if (this.shape !== 'polygon' || !this.nodes.length) return
    const a = this.nodes[i]
    if (!a) return
    const b = this.nodes[i + 1] ?? this.nodes[0]
    const mid: Node =
      this.nodes.length === 1
        ? { ...advance(a.lat, a.lon, 90, 500), h: a.h }
        : { lat: (a.lat + b.lat) / 2, lon: (a.lon + b.lon) / 2, h: (a.h + b.h) / 2 }
    this.nodes.splice(i + 1, 0, mid)
    this.selected = i + 1
    this.changed()
  }

  removeNode(i: number) {
    if (!this.nodes[i]) return
    this.nodes.splice(i, 1)
    if (!this.nodes.length) this.typedRadiusM = null
    this.selected = this.nodes.length ? Math.min(i, this.nodes.length - 1) : null
    this.changed()
  }

  /** Which node the panel is pointing at; the map draws it larger. */
  select(i: number | null) {
    this.selected = i !== null && this.nodes[i] ? i : null
    this.syncDots()
    this.publish()
    this.viewer.scene.requestRender()
  }

  /** Enter: close the polygon (or the circle) from wherever the draft has got to. */
  finish() {
    if (this.shape === 'circle') {
      if (!this.nodes.length) return this.refuse('Place the centre first')
      const r = this.radius()
      if (r === null || r < MIN_RADIUS_M) return this.refuse(`Set a radius of at least ${MIN_RADIUS_M} m`)
      return this.complete({ circle: { center: this.latLon(this.nodes[0]), radiusM: r } })
    }
    if (this.shape !== 'polygon') return
    if (this.nodes.length < 3) return this.refuse('A zone needs at least 3 corners')
    const ring = this.nodes.map((n) => this.latLon(n))
    if (edgesCross(ring, true)) return this.refuse("Edges can't cross")
    this.complete({ polygon: ring })
  }

  /** Backspace: take back the last node (or the circle's centre). */
  undo() {
    if (!this.nodes.length) return
    this.removeNode(this.nodes.length - 1)
  }

  private complete(shape: ZoneShape) {
    this.stop()
    this.onDone(shape)
  }

  private refuse(text: string) {
    this.status = { text, error: true }
    this.publish()
  }

  /** Something about the draft changed: redraw all of it and tell the panel. */
  private changed() {
    this.placedDirty = true
    this.syncPlaced()
    this.syncBand()
    this.syncDots()
    this.report()
    this.viewer.scene.requestRender()
  }

  // --- State published to the panel ---------------------------------------

  private latLon(n: Node): LatLon {
    return { lat: n.lat, lon: n.lon }
  }

  /** The circle's radius: typed if it has been, else wherever the cursor is. */
  private radius(): number | null {
    if (this.typedRadiusM !== null) return this.typedRadiusM
    if (!this.nodes.length || !this.cursor) return null
    return metresBetween(this.nodes[0].lat, this.nodes[0].lon, this.cursor.lat, this.cursor.lon)
  }

  private report() {
    const n = this.nodes.length
    if (this.shape === 'circle') {
      this.status = n
        ? { text: 'Click the edge, or type a radius' }
        : { text: 'Click the centre, on the map' }
    } else if (!n) {
      this.status = { text: 'Click to place the first corner' }
    } else if (n < 3) {
      this.status = { text: 'Click to add corners' }
    } else {
      this.status = { text: 'Click the first corner or press Enter to finish' }
    }
    this.publish()
  }

  private publish() {
    if (!this.shape) return this.onDraft(null)
    const nodes = this.nodes.map((n) => this.latLon(n))
    const legs: DraftLeg[] = []
    let perimeterM = 0
    if (this.shape === 'polygon' && nodes.length >= 2) {
      // The closing leg counts once there are three corners: that is the shape being made.
      const ring = nodes.length >= 3 ? [...nodes, nodes[0]] : nodes
      for (let i = 0; i < ring.length - 1; i++) {
        const lengthM = metresBetween(ring[i].lat, ring[i].lon, ring[i + 1].lat, ring[i + 1].lon)
        legs.push({ bearing: bearingTo(ring[i].lat, ring[i].lon, ring[i + 1].lat, ring[i + 1].lon), lengthM })
        perimeterM += lengthM
      }
    }
    const r = this.radius()
    this.onDraft({
      shape: this.shape,
      nodes,
      radiusM: this.shape === 'circle' ? r : null,
      legs,
      perimeterM: this.shape === 'circle' ? (r ?? 0) * 2 * Math.PI : perimeterM,
      areaM2: this.shape === 'circle' ? Math.PI * (r ?? 0) ** 2 : ringAreaM2(nodes),
      canFinish:
        this.shape === 'circle'
          ? this.nodes.length > 0 && r !== null && r >= MIN_RADIUS_M
          : nodes.length >= 3 && !edgesCross(nodes, true),
      selected: this.selected,
      status: this.status,
    })
  }

  // --- Drawing ------------------------------------------------------------

  private scheduleResample() {
    clearTimeout(this.resampleTimer)
    this.resampleTimer = window.setTimeout(() => {
      this.resampleTimer = undefined
      if (!this.shape || this.cameraMoving) return
      this.placedDirty = true
      this.syncPlaced()
      this.syncBand()
      this.syncDots()
      this.viewer.scene.requestRender()
    }, RESAMPLE_IDLE_MS)
  }

  /**
   * The height to draw at a point: the ground under it (or its own fallback where terrain hasn't
   * loaded), lifted clear of the surface. Without the lift a small draft lying along a slope is
   * swallowed by the very terrain it was sampled from — the same reason finished zone outlines are
   * lifted. Exaggerated with the terrain, so the lift is the same on screen at any exaggeration.
   */
  private heightOf(p: LatLon, fallback: number) {
    return (this.ground(p.lat, p.lon) ?? fallback) + DRAFT_LIFT_M * (this.viewer.scene.verticalExaggeration || 1)
  }

  private positionOf(i: number): Cartesian3 | null {
    const n = this.nodes[i]
    if (!n) return null
    return Cartesian3.fromDegrees(n.lon, n.lat, this.heightOf(n, n.h))
  }

  /** The edge a→b as ground points `spacingM` apart, excluding b (the next edge starts there). */
  private drape(a: Node, b: Node, spacingM: number, cap: number): Cartesian3[] {
    const steps = Math.min(cap, Math.max(1, Math.ceil(metresBetween(a.lat, a.lon, b.lat, b.lon) / spacingM)))
    return Array.from({ length: steps }, (_, s) => {
      const f = s / steps
      const p = { lat: a.lat + (b.lat - a.lat) * f, lon: a.lon + (b.lon - a.lon) * f }
      return Cartesian3.fromDegrees(p.lon, p.lat, this.heightOf(p, a.h + (b.h - a.h) * f))
    })
  }

  /**
   * Spacing wide enough that the whole draft fits inside `budget` samples. A zone 60 km across is
   * drawn with the same number of points as one 600 m across, just coarser — on that scale a
   * sample every 40 m was thousands of points nobody could see.
   */
  private spacingFor(lengthM: number, budget: number) {
    return Math.max(DRAPE_M, lengthM / budget)
  }

  /** The solid line through the placed nodes. Only ever rewritten when something changed. */
  private syncPlaced() {
    if (!this.placedDirty || !this.placedLine?.polyline) return
    this.placedDirty = false
    const polyline = this.placedLine.polyline
    if (this.shape === 'circle') {
      const r = this.typedRadiusM
      // Only a typed radius is a committed circle; a cursor one is the rubber band's job.
      if (!this.nodes.length || r === null) {
        polyline.positions = [] as never
        return
      }
      polyline.positions = this.circlePositions(r, SAMPLE_BUDGET) as never
      return
    }
    const n = this.nodes.length
    if (n < 2) {
      polyline.positions = [] as never
      return
    }
    // Three nodes or more is a ring: the closing edge is part of the shape, not of the rubber band.
    const chain = n >= 3 ? [...this.nodes, this.nodes[0]] : this.nodes
    let lengthM = 0
    for (let i = 0; i < chain.length - 1; i++) {
      lengthM += metresBetween(chain[i].lat, chain[i].lon, chain[i + 1].lat, chain[i + 1].lon)
    }
    const spacing = this.spacingFor(lengthM, SAMPLE_BUDGET)
    const out: Cartesian3[] = []
    for (let i = 0; i < chain.length - 1; i++) out.push(...this.drape(chain[i], chain[i + 1], spacing, SAMPLE_BUDGET))
    out.push(Cartesian3.fromDegrees(chain[chain.length - 1].lon, chain[chain.length - 1].lat, this.heightOf(chain[chain.length - 1], chain[chain.length - 1].h)))
    polyline.positions = out as never
  }

  private circlePositions(radiusM: number, budget: number): Cartesian3[] {
    const c = this.nodes[0]
    const spacing = this.spacingFor(2 * Math.PI * radiusM, budget)
    const n = Math.min(budget, Math.max(48, Math.ceil((2 * Math.PI * radiusM) / spacing)))
    return Array.from({ length: n + 1 }, (_, i) => {
      const p = advance(c.lat, c.lon, (i * 360) / n, radiusM)
      return Cartesian3.fromDegrees(p.lon, p.lat, this.heightOf(p, c.h))
    })
  }

  /**
   * The dashed part: for a polygon the two legs joining the cursor to the draft, for a circle the
   * ring the cursor is sizing. Rewritten on every mouse move, so it is deliberately coarse.
   */
  private syncBand() {
    const polyline = this.bandLine?.polyline
    if (!polyline) return
    if (this.shape === 'circle') {
      // A typed radius replaces the cursor's: the committed ring is already drawn solid.
      const r = this.typedRadiusM === null ? this.radius() : null
      polyline.positions = (this.nodes.length && r !== null ? this.circlePositions(r, BAND_BUDGET) : []) as never
      return
    }
    if (!this.cursor || !this.nodes.length) {
      polyline.positions = [] as never
      return
    }
    const last = this.nodes[this.nodes.length - 1]
    const legs: [Node, Node][] = [[last, this.cursor]]
    // With two corners placed the cursor already closes a triangle, so show that edge too.
    if (this.nodes.length >= 2) legs.push([this.cursor, this.nodes[0]])
    const lengthM = legs.reduce((s, [a, b]) => s + metresBetween(a.lat, a.lon, b.lat, b.lon), 0)
    const spacing = this.spacingFor(lengthM, BAND_BUDGET)
    const out: Cartesian3[] = []
    for (const [a, b] of legs) {
      out.push(...this.drape(a, b, spacing, BAND_BUDGET))
      out.push(Cartesian3.fromDegrees(b.lon, b.lat, this.heightOf(b, b.h)))
    }
    polyline.positions = out as never
  }

  /**
   * A dot per node, numbered, with the selected one and the ring's closing target drawn larger.
   * Positions are reassigned in place; entities are only added or removed when the count changes.
   */
  private syncDots() {
    const n = this.nodes.length
    while (this.dots.length > n) {
      const dot = this.dots.pop()
      const tag = this.tags.pop()
      for (const e of [dot, tag]) if (e) this.viewer.entities.remove(e)
    }
    for (let i = 0; i < n; i++) {
      const at = this.positionOf(i)!
      const first = this.shape === 'polygon' && i === 0
      // The first corner is the close target and the selected one is what the panel points at:
      // both read as "this one", so both are drawn bigger.
      const size = this.selected === i ? 11 : first ? 9 : 6.5
      // A circle has one node; numbering it "1" says nothing.
      const text = this.shape === 'circle' ? '' : String(i + 1)
      if (!this.dots[i]) {
        this.dots[i] = this.viewer.entities.add({
          position: at,
          point: {
            pixelSize: size,
            color: Color.WHITE,
            outlineColor: DRAFT,
            outlineWidth: 2,
            disableDepthTestDistance: Number.POSITIVE_INFINITY,
          },
        })
        this.tags[i] = this.viewer.entities.add({
          position: at,
          label: { text, ...this.tag(DRAFT.brighten(0.5, new Color()), 11) },
        })
      } else {
        this.dots[i].position = at as never
        this.dots[i].point!.pixelSize = size as never
        this.tags[i].position = at as never
        this.tags[i].label!.text = text as never
      }
    }
  }
}
