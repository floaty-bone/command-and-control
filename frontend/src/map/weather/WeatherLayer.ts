import * as Cesium from 'cesium'
import { Cartesian2, Cartesian3, Cartesian4, Cartographic, Color, Math as CesiumMath, SceneTransforms, type Material, type Viewer } from 'cesium'
import type { WeatherRun } from '../../data/sources'
import { objectUrl } from '../../lib/useNodePicture'
import { busy } from '../../lib/busy'
import { fieldsRead } from './wxData'
import { ask, tell } from './wxEngine'
import { classOf, fieldById, LEVELS, rampAt, scaled, WIND_READS, type FieldDef, type FieldId } from './wxFields'
import type { FrameInfo, Picture, ProbeAnswer } from './wxWorker'
import { weatherMaterial } from './wxShader'

/**
 * The weather on the map (WEATHER_PLAN.md step 2). A field is drawn by the globe's shader (`wxShader.ts`) from two
 * pictures of its values: the world's, and the view's, drawn again each time the camera stops. The shader sorts every
 * screen pixel into the field's classes with a hairline at each edge, so the drawing is crisp at every zoom. Wind
 * is thousands of thin streaks moving with the wind across the screen, as earth.nullschool draws it: when the
 * camera stops, the wind under each 8-pixel cell is turned into a velocity on screen, and the streaks follow it
 * until the camera moves again. Nothing runs while nothing is ticked.
 */

/** An airfield's latest report, as the probe names it. */
interface Station {
  name: string
  lat: number
  lon: number
  wind: string
}

export interface WeatherShown {
  run: WeatherRun | null
  /** Regional hazard grids read over the model where they hold a value (DAFS over the US). */
  hazards?: WeatherRun[]
  timeMs: number
  /** Metres above sea level; 0 for the surface. */
  levelM: number
  field: FieldId | null
  wind: boolean
  /** Whether the readout at the pointer is shown. */
  probe: boolean
  /** The selected asset's wind limit, m/s: wind past it is drawn in the warning colour. */
  limitMs: number | null
  /**
   * The terrain style's ground material, which draws the weather with the ground; null in a style without one,
   * where the weather is a translucent material of its own over the imagery.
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
/** The world picture's pixel spacing, degrees: finer than the world grid, so the GPU's smoothing follows its own. */
const WORLD_RES = 0.25
/**
 * The view's picture: what is on screen and a margin round it, at about this many pixels across, drawn again each
 * time the camera stops (as the wind is), so every field is as sharp as what is held under the view, everywhere in
 * it, with no box of its own to show an edge. Wider than `VIEW_PIC_MAX_DEG` the world picture serves alone.
 */
const VIEW_PX = 1280
const VIEW_MARGIN = 0.35
const VIEW_PIC_MAX_DEG = 100
/** The finest the view's picture gets, degrees: finer than radar's 0.02° squares. */
const VIEW_MIN_RES = 0.004
/** Widest view sent to the node as one to fetch the fine grid over; wider, the world grid serves. */
const VIEW_MAX_DEG = 30

/** The radar networks: a radar value from anything else is a model's forecast radar. */
const RADARS = ['MRMS', 'OPERA']

/** The hours either side of the one shown whose tiles are fetched ahead, nearest first. */
const PREFETCH_H = [1, -1, 2, 3, 6]
/** The hours either side whose pictures are made ahead, as the camera stands: the next step either way. */
const PREPARE_H = [1, -1]

const NEUTRAL = [214, 214, 220]
const WARNING = [255, 69, 58]

const color = ([r, g, b, a]: number[]) => new Color(r / 255, g / 255, b / 255, a / 255)

export class WeatherLayer {
  private viewer: Viewer
  private canvas: HTMLCanvasElement
  private shown: WeatherShown | null = null
  private frame: FrameInfo | null = null
  private generation = 0
  private drapeKey = ''
  /** Counts the drapes asked for, so a view's picture still being drawn for an older one is dropped. */
  private drapeGen = 0
  /** The field whose colour ramp the material holds. */
  private rampFor = ''
  /** The world picture of the field drawn, kept while only the view changes. */
  private worldPic: { key: string; canvas: HTMLCanvasElement | null } | null = null
  /** The run and time the frame was read for, by what the run holds: a source republished unchanged is the same. */
  private runKey = ''
  /** The materials the weather is drawn by now, and the one this layer puts over imagery. */
  private drawing = new Set<Material>()
  private overlay: Material | null = null
  private field: { vx: Float32Array; vy: Float32Array; speed: Float32Array; cols: number; rows: number } | null = null
  /** Each streak's last `TAIL` places, newest at `head`, and its age and life in frames. */
  private streaks: { x: Float32Array; y: Float32Array; age: Int16Array; life: Int16Array; sp: Float32Array; head: number } | null = null
  private raf = 0
  private moving = false
  private removers: (() => void)[] = []
  /** The readout at the pointer: what is ticked, at the point under it. */
  private probe: HTMLDivElement
  /** The airfields' latest reports, for the probe's nearest one (WEATHER_PLAN.md step 4). */
  private stations: Station[] = []

  /** The METARs held, whether or not their layer is drawn. */
  setStations(items: { name: string; coords: [number, number][]; tags: [string, string][] }[]) {
    this.stations = items.flatMap((i) => {
      const [lat, lon] = i.coords[0] ?? []
      if (lat === undefined) return []
      const tag = (k: string) => i.tags.find(([key]) => key === k)?.[1] ?? ''
      const dir = tag('Wind °')
      const kt = tag('Wind kt')
      const gust = tag('Gust kt')
      const wind = kt ? `${dir === 'VRB' || !dir ? 'VRB' : `${dir.padStart(3, '0')}°`} ${kt}${gust ? ` G ${gust}` : ''} kt` : ''
      return [{ name: i.name, lat, lon, wind }]
    })
  }

  /** The nearest airfield's report within 30 km: "GMMX 14 km · 140° 6 kt". */
  private nearestStation(lat: number, lon: number): string | null {
    let best: { d: number; s: Station } | null = null
    const k = Math.cos((lat * Math.PI) / 180)
    for (const s of this.stations) {
      const d = Math.hypot(s.lat - lat, (s.lon - lon) * k) * 111.2
      if (d <= 30 && (!best || d < best.d)) best = { d, s }
    }
    return best ? `${best.s.name} ${Math.round(best.d)} km${best.s.wind ? ` · ${best.s.wind}` : ''}` : null
  }
  private pointer: { x: number; y: number; cx: number; cy: number } | null = null
  private probeFrame = 0
  /** The view the node is told to fetch weather over, as the camera stops. */
  onView: ((boxes: Box[]) => void) | null = null
  /** The frame shown has changed: what the strip and the legend read. */
  onFrame: ((f: FrameInfo | null) => void) | null = null
  /** Asks the worker for the hours either side of the one shown; run once that one is drawn. */
  private prefetch: ((pictures: { box: [number, number, number, number]; res: number; view: [number, number, number, number] | null }[]) => void) | null = null
  /** The latest readout and wind asked of the worker: an answer to an older one is dropped. */
  private probeAsk = 0
  private fieldAsk = 0
  /** Counts camera moves, so a wind field worked out for a view the camera has left isn't used. */
  private camGen = 0

  constructor(viewer: Viewer, canvas: HTMLCanvasElement) {
    this.viewer = viewer
    this.canvas = canvas
    const cam = viewer.camera
    const start = () => {
      this.moving = true
      this.camGen++
      this.clearStreaks()
      if (this.probe) this.probe.hidden = true
    }
    const end = () => {
      this.moving = false
      if (this.active) {
        this.buildField()
        this.drawDrape()
        this.sendView()
      }
    }
    cam.moveStart.addEventListener(start)
    cam.moveEnd.addEventListener(end)
    this.removers.push(() => cam.moveStart.removeEventListener(start), () => cam.moveEnd.removeEventListener(end))

    this.probe = document.createElement('div')
    this.probe.className = 'wx-probe'
    this.probe.setAttribute('role', 'tooltip')
    this.probe.hidden = true
    document.body.appendChild(this.probe)
    const el = viewer.canvas
    const move = (e: PointerEvent) => {
      const r = el.getBoundingClientRect()
      this.pointer = { x: e.clientX - r.left, y: e.clientY - r.top, cx: e.clientX, cy: e.clientY }
      if (!this.probeFrame) this.probeFrame = requestAnimationFrame(() => ((this.probeFrame = 0), this.showProbe()))
    }
    const leave = () => {
      this.pointer = null
      this.probe.hidden = true
    }
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerleave', leave)
    this.removers.push(() => el.removeEventListener('pointermove', move), () => el.removeEventListener('pointerleave', leave), () => this.probe.remove())
  }

  /**
   * The values of what is ticked at the point under the pointer, in one quiet card above and to the left of it
   * (an asset's or track's card takes below and right): wind from where and how strong, the field's value and its
   * class. Hidden while the camera moves, off the globe, and where nothing is held.
   */
  private showProbe() {
    const s = this.shown
    const f = this.frame
    const p = this.pointer
    const el = this.probe
    if (!s || !s.probe || !f || !p || !this.active || this.moving) {
      el.hidden = true
      return
    }
    const globe = this.viewer.scene.globe
    const hit = this.viewer.camera.pickEllipsoid(new Cartesian2(p.x, p.y), globe.ellipsoid)
    if (!hit) {
      el.hidden = true
      return
    }
    const c = globe.ellipsoid.cartesianToCartographic(hit)
    const lat = CesiumMath.toDegrees(c.latitude)
    const lon = CesiumMath.toDegrees(c.longitude)
    const { seq, answer } = ask<{ answer: ProbeAnswer | null }>({ kind: 'probe', frame: f.id, field: s.field, wind: s.wind, levelM: s.levelM, lat, lon, view: this.viewRect() })
    this.probeAsk = seq
    void answer.then(({ answer: a }) => {
      if (seq !== this.probeAsk || this.moving || !this.pointer) return
      if (!a) {
        el.hidden = true
        return
      }
      this.renderProbe(s, a, lat, lon, p)
    })
  }

  private renderProbe(s: WeatherShown, a: ProbeAnswer, lat: number, lon: number, p: { cx: number; cy: number }) {
    const el = this.probe
    // Key, value, tone, and for wind the bearing it blows toward, drawn as a small arrow before the value.
    const rows: [string, string, string, number?][] = []
    if (a.wind) {
      const [u, v] = a.wind
      if (!Number.isNaN(u) && !Number.isNaN(v)) {
        const from = Math.round(((Math.atan2(-u, -v) * 180) / Math.PI + 360) % 360)
        const sp = Math.hypot(u, v)
        const over = s.limitMs !== null && sp > s.limitMs
        rows.push(['Wind', `${String(from).padStart(3, '0')}° · ${sp.toFixed(sp < 10 ? 1 : 0)} m/s`, over ? 'warning' : '', (from + 180) % 360])
      }
    }
    const def = fieldById(s.field)
    if (def) {
      const v = a.value
      if (!Number.isNaN(v)) {
        const cls = def.ramp ? '' : classOf(def, v)
        let text = cls && !def.text(v).includes(cls) ? `${def.text(v)} · ${cls}` : def.text(v)
        // Where it comes from, for what is forecast from a regional grid or derived from the model.
        const src = a.source
        if (def.id === 'radar') text += src === 'H SAF' ? ' · satellite estimate' : RADARS.includes(src) ? ` · ${src}` : ` · forecast, ${src}`
        else if (def.id === 'tops') text += src === 'MRMS-ET' ? ' · echo top, MRMS' : ` · cloud top, ${src}`
        else if (def.derived) text += src === 'DAFS' ? ` · ${def.id === 'icing' ? 'IFI' : 'GTG'}` : ` · ${src}, derived`
        // At the surface the clouds layer is the total cover, cloud at any height above the point, not cloud on
        // the ground: said, as "OVC · Surface" read as overcast at ground level.
        rows.push([def.id === 'clouds' && s.levelM <= 0 ? 'Clouds, any height' : def.label, text, ''])
      }
    }
    // The surface, as the flight bags give it: wind and gust in knots, ceiling in feet, visibility; from RTMA's
    // analysis or HRRR over the US, the model elsewhere, and the nearest airfield's report within 30 km.
    const sfc = a.surface
    if (sfc && !Number.isNaN(sfc.v)) {
      const kt = (ms: number) => Math.round(ms / 0.514444)
      const from = Math.round(((Math.atan2(-sfc.u, -sfc.v) * 180) / Math.PI + 360) % 360)
      const gust = !Number.isNaN(sfc.gust) && kt(sfc.gust) >= kt(Math.hypot(sfc.u, sfc.v)) + 5 ? ` G ${kt(sfc.gust)}` : ''
      const parts = [`${String(from).padStart(3, '0')}° ${kt(Math.hypot(sfc.u, sfc.v))}${gust} kt`]
      if (!Number.isNaN(sfc.ceilM) && sfc.ceilM < 6000) parts.push(`ceiling ${(Math.round(sfc.ceilM / 0.3048 / 100) * 100).toLocaleString()} ft`)
      if (!Number.isNaN(sfc.visM)) parts.push(`vis ${sfc.visM >= 10_000 ? '10+' : (sfc.visM / 1000).toFixed(sfc.visM < 5000 ? 1 : 0)} km`)
      parts.push(sfc.source)
      rows.push(['Surface', parts.join(' · '), ''])
    }
    const metar = this.nearestStation(lat, lon)
    if (metar) rows.push(['METAR', metar, ''])
    if (!rows.length) {
      el.hidden = true
      return
    }
    const level = LEVELS.find((l) => l.m === s.levelM)?.label ?? `${s.levelM} m`
    const ns = `${Math.abs(lat).toFixed(2)}° ${lat >= 0 ? 'N' : 'S'}`
    const ew = `${Math.abs(lon).toFixed(2)}° ${lon >= 0 ? 'E' : 'W'}`
    el.replaceChildren(
      ...rows.map(([k, v, tone, toward]) => {
        const row = document.createElement('div')
        row.className = 'wx-probe__row'
        const a = document.createElement('span')
        a.className = 'wx-probe__key'
        a.textContent = k
        const b = document.createElement('span')
        b.className = 'wx-probe__value'
        if (tone) b.dataset.tone = tone
        if (toward !== undefined) {
          const arrow = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
          arrow.setAttribute('class', 'wx-probe__arrow')
          arrow.setAttribute('viewBox', '0 0 10 10')
          arrow.setAttribute('aria-hidden', 'true')
          arrow.style.transform = `rotate(${toward}deg)`
          arrow.innerHTML = '<path d="M5 1 L8 6 H6 V9 H4 V6 H2 Z" fill="currentColor"/>'
          b.append(arrow)
        }
        b.append(v)
        row.append(a, b)
        return row
      }),
      Object.assign(document.createElement('div'), { className: 'wx-probe__where', textContent: `${ns} ${ew} · ${level}` }),
    )
    el.hidden = false
    const { width, height } = el.getBoundingClientRect()
    // Tight to the pointer's tip above and left; when flipped below or right, clear of the cursor's own arrow.
    const NEAR = 4
    const CLEAR = 16
    const left = p.cx - NEAR - width < 4 ? p.cx + CLEAR : p.cx - NEAR - width
    const top = p.cy - NEAR - height < 4 ? p.cy + CLEAR : p.cy - NEAR - height
    el.style.transform = `translate(${left}px, ${top}px)`
  }

  /** Held from the moment weather is asked for until its picture is on the globe: the page's loading ring. */
  private waiting: (() => void) | null = null
  private wait() {
    this.waiting ??= busy('weather')
  }
  private settled() {
    this.waiting?.()
    this.waiting = null
  }

  private get active(): boolean {
    return !!this.shown && !!this.shown.run && (this.shown.wind || !!this.shown.field)
  }

  /** What to draw; cheap to call on every render, it does work only when something changed. */
  set(shown: WeatherShown) {
    const before = this.shown
    this.shown = shown
    // For the headless checks in development: what the layer was last told to draw.
    if (import.meta.env.DEV) Object.assign(window, { __wxShown: shown })
    if (!shown.probe) this.probe.hidden = true
    const wasActive = !!before && !!before.run && (before.wind || !!before.field)
    if (!this.active) {
      this.settled()
      if (wasActive) {
        this.generation++
        this.frame = null
        this.runKey = ''
        this.onFrame?.(null)
        this.removeDrape()
        this.stopWind()
        this.probe.hidden = true
        this.onView?.([])
      }
      return
    }
    const run = shown.run!
    const hazards = shown.hazards ?? []
    // Only what the layers drawn read is fetched and decoded: a field's one or two of a tile's twenty.
    const names = fieldsRead([...(fieldById(shown.field)?.reads ?? []), ...(shown.wind ? WIND_READS : [])])
    const runKey = [run, ...hazards].map((r) => `${r.model}|${r.runMs}|${r.tiles.length}|${r.pending}`).join('|') + `|${shown.timeMs}|${[...names].join(',')}`
    const needFrame = runKey !== this.runKey
    if (needFrame) {
      this.runKey = runKey
      // Only what the operator changed (a field, wind, level, time, model) is waited on; new data arriving is not.
      const asked = !before || before.field !== shown.field || before.wind !== shown.wind || before.levelM !== shown.levelM || before.timeMs !== shown.timeMs || before.run?.model !== shown.run?.model || !wasActive
      if (asked) this.wait()
      const gen = ++this.generation
      const timeMs = shown.timeMs
      const was = this.frame
      const { seq, answer } = ask<{ info?: FrameInfo | null }>({
        kind: 'frame',
        base: objectUrl(''),
        run,
        timeMs,
        overlays: hazards,
        names: [...names],
        previous: was?.id ?? null,
        keep: was ? [was.id] : [],
      })
      void answer.then(({ info, error }) => {
        if (gen !== this.generation) return
        if (error) return this.settled()
        performance.mark('wx-frame')
        this.frame = info ? { ...info, id: seq } : null
        this.onFrame?.(this.frame)
        this.redraw(true)
        this.showProbe()
        // The hours either side, fetched and decoded while this one is looked at (once it is drawn, so they don't
        // hold it up): stepping to them reads what is already here, as the weather apps' time bars do.
        this.prefetch = (pictures) => {
          for (const dh of PREFETCH_H) tell({ kind: 'prefetch', run, timeMs: timeMs + dh * 3_600_000, overlays: hazards, names: [...names] })
          const field = this.shown?.field
          if (!pictures.length || !field) return
          const times = PREPARE_H.map((dh) => timeMs + dh * 3_600_000)
          tell({ kind: 'prepare', run, times, overlays: hazards, names: [...names], field, levelM: this.shown!.levelM, pictures })
        }
        if (!fieldById(shown.field)) {
          this.settled()
          this.prefetchNow([])
        }
      })
    } else {
      const drape = before?.levelM !== shown.levelM || before?.field !== shown.field || before?.ground !== shown.ground
      const wind = before?.levelM !== shown.levelM || before?.wind !== shown.wind
      if (drape || wind) this.redraw(drape, wind)
    }
    if (!wasActive) this.sendView()
  }

  /** The map's style was swapped (its ground material with it): the weather is drawn again by the new one. */
  restack() {
    this.drapeKey = ''
    this.rampFor = ''
    this.redraw(true, false)
  }

  /** Draws the field again, and the wind's field on screen, as asked. */
  private redraw(drape: boolean, wind = true) {
    const s = this.shown
    if (!s) return
    if (drape) this.drawDrape()
    if (s.wind && this.frame) {
      if (wind && !this.moving) this.buildField()
      this.startWind()
    } else this.stopWind()
  }

  // ---- The field ----

  private removeDrape() {
    this.settled()
    for (const m of this.drawing) m.uniforms.wxOn = 0
    this.drawing.clear()
    const globe = this.viewer.scene.globe
    if (this.overlay && globe.material === this.overlay) globe.material = undefined as unknown as Material
    this.drapeKey = ''
    this.rampFor = ''
    this.drapeGen++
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
    const base = `${this.runKey}|${s.levelM}|${def.id}`
    const b = this.viewPictureBox()
    const key = `${base}|${s.ground ? 'ground' : 'overlay'}|${b ? b.map((x) => x.toFixed(3)).join(',') : 'world'}`
    if (key === this.drapeKey) return
    this.drapeKey = key
    const gen = ++this.drapeGen
    // Pictures still being drawn for an older drawing are dropped by the worker.
    tell({ kind: 'cancel', gen })
    const alive = () => gen === this.drapeGen
    const frame = f.id
    // Both pictures are drawn by the weather's worker, and what is on the globe changes only when both are done,
    // all at once: never a coarse picture for a moment, never the field jumping while new tiles come in. The view's
    // picture is drawn inside its box, the world's outside it (seen only while the camera moves past the margin).
    // The view decides the grid the view's picture is read from (`WxFrame.reader`); the world's, the world grid.
    const view = b ? this.viewRect() : null
    const draw = (box: [number, number, number, number], res: number, v: [number, number, number, number] | null) =>
      ask<{ picture?: Picture | null; cancelled?: boolean }>({ kind: 'picture', gen, frame, field: def.id, levelM: s.levelM, box, res, view: v }).answer.then((a) =>
        a.cancelled ? undefined : a.picture ? canvasOf(a.picture) : null,
      )
    void (async () => {
      // Under a view's picture the world's is seen only while panning, and coarser does. So with a view, its
      // picture is drawn first and put on the globe at once, over the world's as it was; the world's follows. On its
      // own, the world's is the picture.
      const wkey = `${base}|${b ? 'under' : 'alone'}`
      const heldWorld = this.worldPic?.key === wkey ? this.worldPic.canvas : undefined
      const sameField = (k: string) => k.endsWith(`|${s.levelM}|${def.id}|under`) || k.endsWith(`|${s.levelM}|${def.id}|alone`)
      const wbox: [number, number, number, number] = [-90, -180, 90, 180]
      const wres = b ? WORLD_RES * 2 : WORLD_RES
      const drawWorld = () => draw(wbox, wres, null)
      const res = b ? Math.max(VIEW_MIN_RES, (b[3] - b[1]) / VIEW_PX, (b[2] - b[0]) / VIEW_PX) : 0
      // The pictures the hours either side are made ahead with: these, as the camera stands.
      const ahead = [...(b ? [{ box: b, res, view }] : []), { box: wbox, res: wres, view: null }]
      if (b) {
        const fine = await draw(b, res, view)
        if (fine === undefined || !alive()) return
        // Under it until the world's comes: the world's last picture of this field, else none.
        const was = this.worldPic
        const under = heldWorld !== undefined ? heldWorld : was && sameField(was.key) ? was.canvas : null
        this.applyDrape(def, s, under, fine, b)
        if (heldWorld !== undefined) return this.prefetchNow(ahead)
        const world = await drawWorld()
        if (world === undefined || !alive()) return
        this.worldPic = { key: wkey, canvas: world }
        this.applyDrape(def, s, world, fine, b)
      } else {
        const world = heldWorld !== undefined ? heldWorld : await drawWorld()
        if (world === undefined || !alive()) return
        this.worldPic = { key: wkey, canvas: world }
        this.applyDrape(def, s, world, null, null)
      }
      this.prefetchNow(ahead)
    })()
  }

  private prefetchNow(pictures: { box: [number, number, number, number]; res: number; view: [number, number, number, number] | null }[]) {
    const p = this.prefetch
    this.prefetch = null
    p?.(pictures)
  }

  /** Puts the field's pictures and colours on the material that draws it, at once. */
  private applyDrape(def: FieldDef, s: WeatherShown, world: HTMLCanvasElement | null, fine: HTMLCanvasElement | null, b: [number, number, number, number] | null) {
    let target = s.ground
    if (!target) {
      this.overlay ??= weatherMaterial()
      target = this.overlay
      this.viewer.scene.globe.material = target
    }
    for (const m of this.drawing) if (m !== target) m.uniforms.wxOn = 0
    this.drawing.clear()
    const u = target.uniforms
    // As textures on the GPU, not canvases: Cesium uploads a canvas a render after it is set, while the box below
    // takes at once, so for that render (held until the next one is asked for) the old picture stood in the new box.
    u.wxWorld = this.texture(world ?? blank())
    u.wxFine = this.texture(fine ?? blank())
    u.wxFineRect = fine && b ? new Cartesian4(CesiumMath.toRadians(b[1]), CesiumMath.toRadians(b[0]), CesiumMath.toRadians(b[3]), CesiumMath.toRadians(b[2])) : new Cartesian4(0, 0, 0, 0)
    const stops = def.stops.map((v) => scaled(def, v))
    u.wxStops = new Cartesian4(stops[0] ?? 2, stops[1] ?? 2, stops[2] ?? 2, stops[3] ?? 2)
    for (let k = 0; k < 5; k++) u[`wxC${k}`] = color(def.fills[Math.min(k, def.fills.length - 1)])
    u.wxMode = def.ramp ? 1 : 0
    if (def.ramp && this.rampFor !== def.id) {
      u.wxRamp = this.texture(rampPicture(def))
      this.rampFor = def.id
    }
    const iso = def.iso ? def.iso / (def.scale.hi - def.scale.lo) : 0
    u.wxLines = new Cartesian4(iso, def.iso ? 0.22 : 0, def.edge, 0)
    u.wxLineColor = color([...(def.edgeColor ?? [236, 236, 240]), 255])
    u.wxOn = 1
    this.drawing.add(target)
    this.viewer.scene.requestRender()
    // What the checks time a layer by: from asking for it to its picture on the globe.
    performance.mark('wx-drawn')
    this.settled()
  }

  /** A picture as a texture, ready this render; the material holding it destroys it when given the next. */
  private texture(canvas: HTMLCanvasElement): unknown {
    const C = Cesium as unknown as { Texture: new (o: object) => unknown; Sampler: new (o: object) => unknown }
    const context = (this.viewer.scene as unknown as { context: unknown }).context
    return new C.Texture({ context, source: canvas, sampler: new C.Sampler({ minificationFilter: Cesium.TextureMinificationFilter.LINEAR, magnificationFilter: Cesium.TextureMagnificationFilter.LINEAR }) })
  }

  /**
   * The box the view's picture covers, degrees (south, west, north, east): the view and a margin round it, on a
   * grid of a twentieth of its size so a small nudge of the camera doesn't draw it again. Null when the view is too
   * wide for one (the world picture serves) or crosses the date line.
   */
  private viewPictureBox(): [number, number, number, number] | null {
    const r = this.viewer.camera.computeViewRectangle(this.viewer.scene.globe.ellipsoid)
    if (!r) return null
    const [s, w, n, e] = [r.south, r.west, r.north, r.east].map((x) => CesiumMath.toDegrees(x))
    if (e <= w || e - w > VIEW_PIC_MAX_DEG || n - s > VIEW_PIC_MAX_DEG) return null
    const mx = (e - w) * VIEW_MARGIN
    const my = (n - s) * VIEW_MARGIN
    const q = Math.max(e - w, n - s) / 20
    const snap = (x: number, up: boolean) => (up ? Math.ceil(x / q) : Math.floor(x / q)) * q
    return [Math.max(-90, snap(s - my, false)), Math.max(-180, snap(w - mx, false)), Math.min(90, snap(n + my, true)), Math.min(180, snap(e + mx, true))]
  }

  /** What is on screen, degrees (south, west, north, east); null when the globe's edge is in view or it crosses the date line. */
  private viewRect(): [number, number, number, number] | null {
    const r = this.viewer.camera.computeViewRectangle(this.viewer.scene.globe.ellipsoid)
    if (!r || r.east <= r.west) return null
    return [r.south, r.west, r.north, r.east].map((x) => Math.round(CesiumMath.toDegrees(x) * 1000) / 1000) as [number, number, number, number]
  }

  // ---- Wind, as streaks ----

  /**
   * The wind on screen: a velocity for every cell, from the wind on the ground under it. The places under the cells
   * are found here, the wind at them by the weather's worker; an answer for a view the camera has since left is
   * dropped.
   */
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
    const lats = new Float32Array(cols * rows).fill(NaN)
    const lons = new Float32Array(cols * rows).fill(NaN)
    const ellipsoid = scene.globe.ellipsoid
    const px = new Cartesian2()
    const hit = new Cartesian3()
    const carto = new Cartographic()
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        px.x = c * CELL
        px.y = r * CELL
        if (!camera.pickEllipsoid(px, ellipsoid, hit)) continue
        ellipsoid.cartesianToCartographic(hit, carto)
        lats[r * cols + c] = CesiumMath.toDegrees(carto.latitude)
        lons[r * cols + c] = CesiumMath.toDegrees(carto.longitude)
      }
    }
    const camGen = this.camGen
    const { seq, answer } = ask<{ u: Float32Array; v: Float32Array }>({ kind: 'wind', frame: f.id, levelM: s.levelM, lats, lons, view: this.viewRect() })
    this.fieldAsk = seq
    void answer.then(({ u, v }) => {
      if (seq !== this.fieldAsk || camGen !== this.camGen || this.moving || !this.shown?.wind) return
      const vx = new Float32Array(cols * rows).fill(NaN)
      const vy = new Float32Array(cols * rows).fill(NaN)
      const speed = new Float32Array(cols * rows).fill(NaN)
      const moved = new Cartesian3()
      const out = new Cartesian2()
      for (let k = 0; k < cols * rows; k++) {
        const lat = lats[k]
        const lon = lons[k]
        if (Number.isNaN(lat) || Number.isNaN(u[k]) || Number.isNaN(v[k])) continue
        const sp = Math.hypot(u[k], v[k])
        // Which way that is on screen: the point a little way downwind, projected.
        const d = 0.01
        const lat2 = lat + (v[k] / (sp || 1)) * d
        const lon2 = lon + ((u[k] / (sp || 1)) * d) / Math.max(0.05, Math.cos(CesiumMath.toRadians(lat)))
        Cartesian3.fromDegrees(lon2, lat2, 0, ellipsoid, moved)
        if (!SceneTransforms.worldToWindowCoordinates(scene, moved, out)) continue
        const dx = out.x - (k % cols) * CELL
        const dy = out.y - Math.floor(k / cols) * CELL
        const len = Math.hypot(dx, dy)
        if (!(len > 1e-6)) continue
        vx[k] = (dx / len) * sp * PX_PER_MS
        vy[k] = (dy / len) * sp * PX_PER_MS
        speed[k] = sp
      }
      this.field = { vx, vy, speed, cols, rows }
      this.seed()
    })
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
    this.settled()
    this.generation++
    this.stopWind()
    this.removeDrape()
    for (const r of this.removers) r()
  }
}

/** A heatmap's colours across the field's 0–1 scale, 256 × 1, for the shader to look up. */
function rampPicture(def: FieldDef): HTMLCanvasElement {
  const canvas = document.createElement('canvas')
  canvas.width = 256
  canvas.height = 1
  const ctx = canvas.getContext('2d')!
  const img = ctx.createImageData(256, 1)
  const { lo, hi, log } = def.scale
  for (let k = 0; k < 256; k++) {
    const t = k / 255
    const v = log ? lo * Math.pow(hi / lo, t) : lo + (hi - lo) * t
    img.data.set(rampAt(def, v), k * 4)
  }
  ctx.putImageData(img, 0, 0)
  return canvas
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

/** A picture from the worker as a canvas, for the GPU. */
function canvasOf(p: Picture): HTMLCanvasElement | null {
  const canvas = document.createElement('canvas')
  canvas.width = p.width
  canvas.height = p.height
  const ctx = canvas.getContext('2d')
  if (!ctx) return null
  ctx.putImageData(new ImageData(p.data as Uint8ClampedArray<ArrayBuffer>, p.width, p.height), 0, 0)
  return canvas
}
