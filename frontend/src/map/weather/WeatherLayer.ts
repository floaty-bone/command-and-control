import { Cartesian2, Cartesian3, Cartesian4, Cartographic, ImageryLayer, Math as CesiumMath, Rectangle, SceneTransforms, SingleTileImageryProvider, type Material, type Viewer } from 'cesium'
import type { WeatherRun } from '../../data/sources'
import { WxFrame } from './wxData'
import { fieldById, windAt, type FieldId, type Rgba } from './wxFields'

/**
 * The weather on the map (WEATHER_PLAN.md step 2). A field is drawn as a translucent picture of the grid draped
 * over the terrain: one for the world grid, one for the fine grid where it is held, each pixel a grid point and
 * smoothed between them by the GPU. Wind is thousands of thin fading streaks moving with the wind across the
 * screen, as earth.nullschool draws it: when the camera stops, the wind under each 8-pixel cell is turned into a
 * velocity on screen, and the streaks follow it until the camera moves again. Nothing runs while nothing is ticked.
 */

export interface WeatherShown {
  run: WeatherRun | null
  timeMs: number
  /** Metres above sea level; 0 for the surface. */
  levelM: number
  field: FieldId | null
  wind: boolean
  /** The selected asset's wind limit, m/s: wind past it is drawn in the warning colour. */
  limitMs: number | null
  /** Where among the imagery layers the drape goes: above the base imagery, below the place names. */
  insertAt: number
  /**
   * The terrain style's ground material, which draws the drape itself (it replaces any imagery under it); null
   * in a style without one, where the drape is imagery.
   */
  ground: Material | null
}

/** A box of the globe, degrees. */
export interface Box {
  south: number
  west: number
  north: number
  east: number
}

const CELL = 8
/** Places kept per streak: its tail, faded from its head. */
const TAIL = 10
/** Screen pixels a frame per metre a second of wind. */
const PX_PER_MS = 0.15
/** Streaks per square pixel, and at most. */
const DENSITY = 1 / 300
const MAX_STREAKS = 8000
/** Grid point spacing of the pictures, degrees. */
const WORLD_RES = 1
const FINE_RES = 0.05
const MAX_PX = 2048
/** Widest view sent to the node as one to fetch the fine grid over; wider, the world grid serves. */
const VIEW_MAX_DEG = 30

const NEUTRAL = [214, 214, 220]
const WARNING = [255, 69, 58]

export class WeatherLayer {
  private viewer: Viewer
  private canvas: HTMLCanvasElement
  private shown: WeatherShown | null = null
  private frame: WxFrame | null = null
  private generation = 0
  private layers: ImageryLayer[] = []
  private drapeKey = ''
  /** The run and time the frame was read for, by what the run holds: a source republished unchanged is the same. */
  private runKey = ''
  private field: { vx: Float32Array; vy: Float32Array; speed: Float32Array; cols: number; rows: number } | null = null
  /** Each streak's last `TAIL` places, newest at `head`, and its age and life in frames. */
  private streaks: { x: Float32Array; y: Float32Array; age: Int16Array; life: Int16Array; sp: Float32Array; head: number } | null = null
  private raf = 0
  private moving = false
  private removers: (() => void)[] = []
  /** The view the node is told to fetch weather over, as the camera stops. */
  onView: ((boxes: Box[]) => void) | null = null
  /** The frame shown has changed: what the strip and the legend read. */
  onFrame: ((f: WxFrame | null) => void) | null = null

  constructor(viewer: Viewer, canvas: HTMLCanvasElement) {
    this.viewer = viewer
    this.canvas = canvas
    const cam = viewer.camera
    const start = () => {
      this.moving = true
      this.clearStreaks()
    }
    const end = () => {
      this.moving = false
      if (this.active) {
        this.buildField()
        this.sendView()
      }
    }
    cam.moveStart.addEventListener(start)
    cam.moveEnd.addEventListener(end)
    this.removers.push(() => cam.moveStart.removeEventListener(start), () => cam.moveEnd.removeEventListener(end))
  }

  private get active(): boolean {
    return !!this.shown && !!this.shown.run && (this.shown.wind || !!this.shown.field)
  }

  /** What to draw; cheap to call on every render, it does work only when something changed. */
  set(shown: WeatherShown) {
    const before = this.shown
    this.shown = shown
    const wasActive = !!before && !!before.run && (before.wind || !!before.field)
    if (!this.active) {
      if (wasActive) {
        this.generation++
        this.frame = null
        this.runKey = ''
        this.onFrame?.(null)
        this.removeDrape()
        this.stopWind()
        this.onView?.([])
      }
      return
    }
    const run = shown.run!
    const runKey = `${run.model}|${run.runMs}|${run.tiles.length}|${run.pending}|${shown.timeMs}`
    const needFrame = runKey !== this.runKey
    if (needFrame) {
      this.runKey = runKey
      const gen = ++this.generation
      void WxFrame.load(run, shown.timeMs).then((f) => {
        if (gen !== this.generation) return
        this.frame = f
        this.onFrame?.(f)
        this.redraw(true)
      })
    } else {
      const drape = before?.levelM !== shown.levelM || before?.field !== shown.field || before?.insertAt !== shown.insertAt
      const wind = before?.levelM !== shown.levelM || before?.wind !== shown.wind
      if (drape || wind) this.redraw(drape, wind)
    }
    if (!wasActive) this.sendView()
  }

  /** The base imagery was swapped (a new map style): the drape is put back above it. */
  restack() {
    this.drapeKey = ''
    this.redraw(true, false)
  }

  /** Draws the drape again, and the wind's field on screen, as asked. */
  private redraw(drape: boolean, wind = true) {
    const s = this.shown
    if (!s) return
    if (drape) this.drawDrape()
    if (s.wind && this.frame) {
      if (wind && !this.moving) this.buildField()
      this.startWind()
    } else this.stopWind()
  }

  // ---- The field, draped ----

  private grounds = new Set<Material>()

  private removeDrape() {
    const il = this.viewer.imageryLayers
    for (const l of this.layers) if (il.contains(l)) il.remove(l, true)
    this.layers = []
    for (const g of this.grounds) g.uniforms.wxOn = 0
    this.grounds.clear()
    this.drapeKey = ''
    this.viewer.scene.requestRender()
  }

  private drawDrape() {
    const s = this.shown
    const f = this.frame
    const def = fieldById(s?.field ?? null)
    if (!s || !f || !def) {
      this.removeDrape()
      return
    }
    const key = `${f.model}|${f.runMs}|${f.timeMs}|${s.levelM}|${def.id}|${s.insertAt}|${s.ground ? 'ground' : 'imagery'}`
    if (key === this.drapeKey && this.layers.every((l) => this.viewer.imageryLayers.contains(l))) return
    // The fine grid's box, whole: its squares, and the world grid between them. The ground's shader draws it alone
    // inside its box and the world's picture outside; as imagery, the world's is left clear inside the box.
    const b = f.fineBox
    const inBox = (lat: number, lon: number) => !!b && lat >= b[0] && lat <= b[2] && lon >= b[1] && lon <= b[3]
    const world = picture(-90, -180, 90, 180, WORLD_RES, (lat, lon) => (!s.ground && inBox(lat, lon) ? null : def.color(def.value(f, lat, lon, s.levelM))))
    const fine = b ? picture(b[0], b[1], b[2], b[3], FINE_RES, (lat, lon) => def.color(def.value(f, lat, lon, s.levelM))) : null
    this.removeDrape()
    if (s.ground) {
      const u = s.ground.uniforms
      u.wxWorld = world?.canvas ?? blank()
      u.wxFine = fine?.canvas ?? blank()
      u.wxFineRect = fine && b ? new Cartesian4(CesiumMath.toRadians(b[1]), CesiumMath.toRadians(b[0]), CesiumMath.toRadians(b[3]), CesiumMath.toRadians(b[2])) : new Cartesian4(0, 0, 0, 0)
      u.wxOn = 1
      this.grounds.add(s.ground)
      this.drapeKey = key
      this.viewer.scene.requestRender()
      return
    }
    const pictures = [world, fine].filter((x): x is NonNullable<typeof x> => !!x)
    const il = this.viewer.imageryLayers
    let at = Math.min(s.insertAt, il.length)
    for (const p of pictures) {
      const provider = new SingleTileImageryProvider({ url: p.canvas.toDataURL(), rectangle: p.rect, tileWidth: p.canvas.width, tileHeight: p.canvas.height })
      const layer = new ImageryLayer(provider, {})
      il.add(layer, at++)
      this.layers.push(layer)
    }
    this.drapeKey = key
    this.viewer.scene.requestRender()
  }

  // ---- Wind, as streaks ----

  /** The wind on screen: a velocity for every cell, from the wind on the ground under it. */
  private buildField() {
    const s = this.shown
    const f = this.frame
    if (!s || !f || !s.wind) return
    const { scene, camera } = this.viewer
    const w = this.canvas.clientWidth
    const h = this.canvas.clientHeight
    if (!w || !h) return
    const cols = Math.ceil(w / CELL) + 1
    const rows = Math.ceil(h / CELL) + 1
    const vx = new Float32Array(cols * rows).fill(NaN)
    const vy = new Float32Array(cols * rows).fill(NaN)
    const speed = new Float32Array(cols * rows).fill(NaN)
    const ellipsoid = scene.globe.ellipsoid
    const px = new Cartesian2()
    const hit = new Cartesian3()
    const carto = new Cartographic()
    const moved = new Cartesian3()
    const out = new Cartesian2()
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        px.x = c * CELL
        px.y = r * CELL
        if (!camera.pickEllipsoid(px, ellipsoid, hit)) continue
        ellipsoid.cartesianToCartographic(hit, carto)
        const lat = CesiumMath.toDegrees(carto.latitude)
        const lon = CesiumMath.toDegrees(carto.longitude)
        const [u, v] = windAt(f, lat, lon, s.levelM)
        if (Number.isNaN(u) || Number.isNaN(v)) continue
        const sp = Math.hypot(u, v)
        // Which way that is on screen: the point a little way downwind, projected.
        const d = 0.01
        const lat2 = lat + (v / (sp || 1)) * d
        const lon2 = lon + ((u / (sp || 1)) * d) / Math.max(0.05, Math.cos(CesiumMath.toRadians(lat)))
        Cartesian3.fromDegrees(lon2, lat2, 0, ellipsoid, moved)
        if (!SceneTransforms.worldToWindowCoordinates(scene, moved, out)) continue
        const dx = out.x - px.x
        const dy = out.y - px.y
        const len = Math.hypot(dx, dy)
        if (!(len > 1e-6)) continue
        const k = r * cols + c
        vx[k] = (dx / len) * sp * PX_PER_MS
        vy[k] = (dy / len) * sp * PX_PER_MS
        speed[k] = sp
      }
    }
    this.field = { vx, vy, speed, cols, rows }
    this.seed()
  }

  private seed() {
    const w = this.canvas.clientWidth
    const h = this.canvas.clientHeight
    const n = Math.min(MAX_STREAKS, Math.round(w * h * DENSITY))
    const x = new Float32Array(n * TAIL)
    const y = new Float32Array(n * TAIL)
    const age = new Int16Array(n)
    const life = new Int16Array(n)
    const sp = new Float32Array(n)
    for (let k = 0; k < n; k++) {
      life[k] = 40 + Math.floor(Math.random() * 60)
      this.place(x, y, k, Math.random() * w, Math.random() * h)
      age[k] = TAIL + Math.floor(Math.random() * (life[k] - TAIL))
    }
    this.streaks = { x, y, age, life, sp, head: 0 }
  }

  /** A streak born at a point: its whole tail there, so it grows out of it. */
  private place(x: Float32Array, y: Float32Array, k: number, px: number, py: number) {
    x.fill(px, k * TAIL, (k + 1) * TAIL)
    y.fill(py, k * TAIL, (k + 1) * TAIL)
  }

  private sample(x: number, y: number): [number, number, number] | null {
    const f = this.field
    if (!f) return null
    const c = x / CELL
    const r = y / CELL
    const c0 = Math.floor(c)
    const r0 = Math.floor(r)
    if (c0 < 0 || r0 < 0 || c0 >= f.cols - 1 || r0 >= f.rows - 1) return null
    const dc = c - c0
    const dr = r - r0
    const k = r0 * f.cols + c0
    const ks = [k, k + 1, k + f.cols, k + f.cols + 1]
    const ws = [(1 - dc) * (1 - dr), dc * (1 - dr), (1 - dc) * dr, dc * dr]
    let vx = 0
    let vy = 0
    let sp = 0
    for (let i = 0; i < 4; i++) {
      const a = f.vx[ks[i]]
      if (Number.isNaN(a)) return null
      vx += a * ws[i]
      vy += f.vy[ks[i]] * ws[i]
      sp += f.speed[ks[i]] * ws[i]
    }
    return [vx, vy, sp]
  }

  private startWind() {
    if (this.raf) return
    let last = 0
    const step = (t: number) => {
      this.raf = requestAnimationFrame(step)
      // About 40 frames a second is smooth enough for streaks, and leaves the GPU to the globe.
      if (t - last < 24 || this.moving || document.hidden) return
      last = t
      this.drawStreaks()
    }
    this.raf = requestAnimationFrame(step)
  }

  private stopWind() {
    if (this.raf) cancelAnimationFrame(this.raf)
    this.raf = 0
    this.field = null
    this.streaks = null
    this.clearStreaks()
  }

  private clearStreaks() {
    const ctx = this.canvas.getContext('2d')
    ctx?.clearRect(0, 0, this.canvas.width, this.canvas.height)
  }

  private drawStreaks() {
    const cv = this.canvas
    const dpr = window.devicePixelRatio || 1
    const w = cv.clientWidth
    const h = cv.clientHeight
    if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) {
      cv.width = Math.round(w * dpr)
      cv.height = Math.round(h * dpr)
      this.buildField()
    }
    const ctx = cv.getContext('2d')
    const s = this.streaks
    if (!ctx || !s || !this.field) return
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    ctx.clearRect(0, 0, w, h)
    ctx.lineWidth = 1
    ctx.lineCap = 'round'
    const limit = this.shown?.limitMs ?? null
    const head = (s.head + 1) % TAIL
    const n = s.age.length
    // Move every streak's head on.
    for (let k = 0; k < n; k++) {
      const o = k * TAIL
      const prev = o + s.head
      const v = s.age[k]++ < s.life[k] ? this.sample(s.x[prev], s.y[prev]) : null
      if (!v) {
        this.place(s.x, s.y, k, Math.random() * w, Math.random() * h)
        s.age[k] = 0
        s.sp[k] = 0
        continue
      }
      s.x[o + head] = s.x[prev] + v[0]
      s.y[o + head] = s.y[prev] + v[1]
      s.sp[k] = v[2]
    }
    s.head = head
    // Then draw their tails, batched by how far back a segment is and how strong the wind: a few paths a frame,
    // not thousands. Past the selected asset's limit, the warning colour.
    const AGES = 3
    const paths: Path2D[][] = Array.from({ length: AGES }, () => [new Path2D(), new Path2D(), new Path2D(), new Path2D(), new Path2D()])
    for (let k = 0; k < n; k++) {
      if (s.age[k] < 2) continue
      const band = limit !== null && s.sp[k] > limit ? 4 : Math.min(3, Math.floor(s.sp[k] / 6))
      const o = k * TAIL
      const len = Math.min(TAIL - 1, s.age[k] - 1)
      for (let j = 0; j < len; j++) {
        const a = o + ((head - j + TAIL) % TAIL)
        const b = o + ((head - j - 1 + TAIL) % TAIL)
        const p = paths[Math.min(AGES - 1, Math.floor((j * AGES) / (TAIL - 1)))][band]
        p.moveTo(s.x[a], s.y[a])
        p.lineTo(s.x[b], s.y[b])
      }
    }
    const strength = [0.4, 0.58, 0.76, 0.92, 1]
    const fade = [1, 0.55, 0.25]
    for (let g = 0; g < AGES; g++) {
      for (let band = 0; band < 5; band++) {
        const c = band === 4 ? WARNING : NEUTRAL
        ctx.strokeStyle = `rgba(${c[0]}, ${c[1]}, ${c[2]}, ${(strength[band] * fade[g]).toFixed(3)})`
        ctx.stroke(paths[g][band])
      }
    }
  }

  // ---- The view, for the node ----

  private sendView() {
    if (!this.onView || !this.active) return
    const r = this.viewer.camera.computeViewRectangle(this.viewer.scene.globe.ellipsoid)
    if (!r) return this.onView([])
    const box: Box = {
      south: CesiumMath.toDegrees(r.south),
      west: CesiumMath.toDegrees(r.west),
      north: CesiumMath.toDegrees(r.north),
      east: CesiumMath.toDegrees(r.east),
    }
    const width = (((box.east - box.west) % 360) + 360) % 360
    this.onView(box.north - box.south <= VIEW_MAX_DEG && width <= VIEW_MAX_DEG ? [box] : [])
  }

  destroy() {
    this.generation++
    this.stopWind()
    this.removeDrape()
    for (const r of this.removers) r()
  }
}

/** A clear pixel, for a picture with nothing in it. */
let clear: HTMLCanvasElement | null = null
function blank(): HTMLCanvasElement {
  if (!clear) {
    clear = document.createElement('canvas')
    clear.width = 1
    clear.height = 1
  }
  return clear
}

/**
 * A picture of the grid over a box: one pixel per grid point at `res` degrees, north row first, coloured by
 * `color` (null leaves it clear). Null when nothing in it is coloured.
 */
function picture(s: number, w: number, n: number, e: number, res: number, color: (lat: number, lon: number) => Rgba | null): { canvas: HTMLCanvasElement; rect: Rectangle } | null {
  let width = Math.round((e - w) / res)
  let height = Math.round((n - s) / res)
  const scale = Math.max(1, width / MAX_PX, height / MAX_PX)
  width = Math.max(1, Math.round(width / scale))
  height = Math.max(1, Math.round(height / scale))
  const dx = (e - w) / width
  const dy = (n - s) / height
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d')
  if (!ctx) return null
  const img = ctx.createImageData(width, height)
  let any = false
  for (let i = 0; i < height; i++) {
    const lat = n - (i + 0.5) * dy
    for (let j = 0; j < width; j++) {
      const c = color(lat, w + (j + 0.5) * dx)
      if (!c || c[3] === 0) continue
      const o = (i * width + j) * 4
      img.data[o] = c[0]
      img.data[o + 1] = c[1]
      img.data[o + 2] = c[2]
      img.data[o + 3] = c[3]
      any = true
    }
  }
  if (!any) return null
  ctx.putImageData(img, 0, 0)
  return { canvas, rect: Rectangle.fromDegrees(w, s, e, n) }
}
