import {
  BillboardCollection,
  Cartesian2,
  Cartesian3,
  Color,
  DistanceDisplayCondition,
  Ellipsoid,
  EllipsoidalOccluder,
  HorizontalOrigin,
  LabelCollection,
  LabelStyle,
  SceneTransforms,
  VerticalOrigin,
  type Billboard,
  type Label,
  type Scene,
} from 'cesium'
import type { LayerItem } from '../data/sources'

/**
 * Outside layers' points on the map (DATA_SOURCES_PLAN step 1): small outline glyphs in muted greys, one shape per
 * kind, many thousands at once in one billboard collection. Nothing is drawn until its layer is ticked. The
 * selected item is drawn lit, with its name beside it; nothing else carries a name.
 *
 * Lines and areas (power lines, generator fields) come with step 2.
 */

type Glyph = 'station' | 'airport' | 'airstrip' | 'heliport' | 'flash' | 'dot'

interface Look {
  glyph: Glyph
  /** A weather station's flight category, its one colour; null for everything else. */
  mark: string | null
  /** CSS pixels across. */
  size: number
  /** Drawn only with the camera closer than this, in metres. */
  maxM: number
  color: string
}

/** Muted greys, a faint tint per group; lit only when selected. */
const AIR = '#a9b6c6'
const WEATHER = '#b6bcc4'
const LIT = '#f5f5f7'
/** Flight categories in aviation's own colours, muted: the one thing a station's glyph says at a glance. */
const CATEGORY: Record<string, string> = { VFR: '#5fc27e', MVFR: '#6aa2e8', IFR: '#e8615a', LIFR: '#c779e0' }
/** Drawn however far out the camera is: a finite distance, since an infinite one never draws. */
const ALWAYS_M = 1e13

/** Lightning in the interface's warning colour, fading as it ages: struck in the last 5, 10 and 15 minutes. */
const FLASH_AGES: [number, string][] = [
  [5 * 60, 'rgba(255, 69, 58, 1)'],
  [10 * 60, 'rgba(255, 69, 58, 0.62)'],
  [Infinity, 'rgba(255, 69, 58, 0.36)'],
]

function lookOf(item: LayerItem): Look {
  const layer = item.layer.slice(item.layer.lastIndexOf('/') + 1)
  if (layer === 'lightning') {
    // A cell's five minutes end at `at`; its age from then picks its strength, its flashes its size.
    const age = item.at > 0 ? Date.now() / 1000 - item.at : 0
    const [band, color] = FLASH_AGES.find(([upTo]) => age < upTo) ?? FLASH_AGES[2]
    const size = item.magnitude >= 10 ? 11 : item.magnitude >= 3 ? 9 : 7
    return { glyph: 'flash', mark: `${band}:${size}`, size, maxM: ALWAYS_M, color }
  }
  if (layer === 'metar') return { glyph: 'station', mark: CATEGORY[item.kind] ?? null, size: 9, maxM: ALWAYS_M, color: WEATHER }
  if (layer === 'airports') return { glyph: 'airport', mark: null, size: 11, maxM: 5_000_000, color: AIR }
  if (layer === 'airstrips') return { glyph: 'airstrip', mark: null, size: 8, maxM: 600_000, color: AIR }
  if (layer === 'heliports') return { glyph: 'heliport', mark: null, size: 10, maxM: 200_000, color: AIR }
  return { glyph: 'dot', mark: null, size: 7, maxM: 2_000_000, color: AIR }
}

/** A glyph drawn once per look at device pixels, kept by its key: the collection's atlas holds each once. */
const images = new Map<string, { key: string; canvas: HTMLCanvasElement }>()
function image(look: Look, lit: boolean): { key: string; canvas: HTMLCanvasElement } {
  const { glyph, size, mark } = look
  const color = lit ? LIT : look.color
  const key = `${glyph}:${size}:${color}:${mark}:${lit}`
  const held = images.get(key)
  if (held) return held
  const dpr = window.devicePixelRatio || 1
  const pad = 2
  const css = size + pad * 2
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = Math.ceil(css * dpr)
  const g = canvas.getContext('2d')!
  g.scale(dpr, dpr)
  const c = css / 2
  const r = size / 2 - 0.5
  g.lineWidth = lit ? 1.5 : 1
  g.strokeStyle = color
  g.fillStyle = color
  // A tight glow, like the marks: light, not a shadow.
  g.shadowColor = color
  g.shadowBlur = lit ? 3 : 1.5
  const ring = (radius: number, alpha = 1) => {
    g.globalAlpha = alpha
    g.beginPath()
    g.arc(c, c, radius, 0, Math.PI * 2)
    g.stroke()
    g.globalAlpha = 1
  }
  switch (glyph) {
    case 'station':
      // A ring with its flight category as a dot in it: VFR to LIFR at a glance, nothing else coloured.
      ring(r)
      if (mark) {
        g.shadowBlur = 0
        g.fillStyle = mark
        g.beginPath()
        g.arc(c, c, r * 0.5, 0, Math.PI * 2)
        g.fill()
      }
      break
    case 'airport':
      // The chart symbol: a ring with a runway through it.
      ring(r * 0.7)
      g.beginPath()
      g.moveTo(c - r, c + r * 0.35)
      g.lineTo(c + r, c - r * 0.35)
      g.stroke()
      break
    case 'airstrip':
      ring(r)
      break
    case 'heliport': {
      ring(r)
      const h = r * 0.5
      g.beginPath()
      g.moveTo(c - h * 0.7, c - h)
      g.lineTo(c - h * 0.7, c + h)
      g.moveTo(c + h * 0.7, c - h)
      g.lineTo(c + h * 0.7, c + h)
      g.moveTo(c - h * 0.7, c)
      g.lineTo(c + h * 0.7, c)
      g.stroke()
      break
    }
    case 'flash': {
      // A plus, as flight bags mark a strike: no ring, no glow beyond the marks' own.
      const h = r * 0.9
      g.lineWidth = lit ? 2 : 1.5
      g.beginPath()
      g.moveTo(c - h, c)
      g.lineTo(c + h, c)
      g.moveTo(c, c - h)
      g.lineTo(c, c + h)
      g.stroke()
      break
    }
    case 'dot':
      ring(r)
      break
  }
  const out = { key, canvas }
  images.set(key, out)
  return out
}

/** Sets a billboard's glyph by its key, so thousands of the same glyph share one image in the atlas. */
function setGlyph(b: Billboard, look: Look, lit: boolean) {
  const { key, canvas } = image(look, lit)
  if (canvas.width > 0 && canvas.height > 0) b.setImage(key, canvas)
}

interface Drawn {
  item: LayerItem
  look: Look
  billboard: Billboard
}

export class LayerOverlay {
  private readonly billboards: BillboardCollection
  private readonly labels: LabelCollection
  private label: Label | null = null
  private drawn = new Map<string, Drawn>()
  private selectedId: string | null = null
  private readonly scratch = new Cartesian2()
  /** Marks are drawn over the terrain (no depth test, so a slope never swallows one), so the globe can't hide
   * those beyond the horizon itself: they are hidden here whenever the camera has moved. */
  private readonly occluder = new EllipsoidalOccluder(Ellipsoid.WGS84, Cartesian3.ZERO)
  private readonly lastCamera = new Cartesian3()
  private readonly removeCull: () => void
  /** What was last drawn, and the timer that redraws it as lightning ages (a strike fades without a new report). */
  private last: LayerItem[] = []
  private readonly ageTimer: ReturnType<typeof setInterval>

  private readonly scene: Scene
  /** The ground's height as drawn at a point, or undefined until its tile is in. */
  private readonly groundAt: (lat: number, lon: number) => number | undefined
  /** The map's label font and its rasterising scale, so the name reads like the place names. */
  private readonly font: { css: (size: number) => string; scale: number; halo: Color; outline: number }

  constructor(scene: Scene, groundAt: (lat: number, lon: number) => number | undefined, font: LayerOverlay['font']) {
    this.scene = scene
    this.groundAt = groundAt
    this.font = font
    this.billboards = scene.primitives.add(new BillboardCollection({ scene })) as BillboardCollection
    this.labels = scene.primitives.add(new LabelCollection({ scene })) as LabelCollection
    this.ageTimer = setInterval(() => {
      if (this.last.some((i) => i.kind === 'flash')) this.set(this.last, this.selectedId)
    }, 30_000)
    this.removeCull = scene.preRender.addEventListener(() => {
      const cam = scene.camera.positionWC
      // A hundredth of the camera's height moved: enough to change what is over the horizon.
      const height = Cartesian3.magnitude(cam) - 6_371_000
      if (Cartesian3.distance(cam, this.lastCamera) < Math.max(10, height * 0.01)) return
      this.cull()
    })
  }

  /** Shows only what is on this side of the horizon. */
  private cull() {
    const cam = this.scene.camera.positionWC
    Cartesian3.clone(cam, this.lastCamera)
    this.occluder.cameraPosition = cam
    for (const d of this.drawn.values()) d.billboard.show = this.occluder.isPointVisible(d.billboard.position)
    if (this.label && this.selectedId) {
      const d = this.drawn.get(this.selectedId)
      this.label.show = !!d?.billboard.show
    }
  }

  private position(lat: number, lon: number) {
    return Cartesian3.fromDegrees(lon, lat, (this.groundAt(lat, lon) ?? 0) + 4)
  }

  /** Draws exactly these items, adding and removing only what changed. */
  set(items: LayerItem[], selectedId: string | null) {
    this.last = items
    const keep = new Set<string>()
    for (const item of items) {
      if (item.style !== 'point' || !item.coords.length) continue
      keep.add(item.id)
      const held = this.drawn.get(item.id)
      const [lat, lon] = item.coords[0]
      if (held) {
        if (held.item.coords[0][0] !== lat || held.item.coords[0][1] !== lon) held.billboard.position = this.position(lat, lon)
        held.item = item
        // A new report can change what it shows (a station's flight category).
        const look = lookOf(item)
        if (look.mark !== held.look.mark || look.color !== held.look.color) {
          held.look = look
          held.billboard.width = held.billboard.height = look.size + 4
          setGlyph(held.billboard, look, item.id === this.selectedId)
        }
        continue
      }
      const look = lookOf(item)
      const billboard = this.billboards.add({
        position: this.position(lat, lon),
        width: look.size + 4,
        height: look.size + 4,
        disableDepthTestDistance: Number.POSITIVE_INFINITY,
        distanceDisplayCondition: new DistanceDisplayCondition(0, look.maxM),
        id: item.id,
      })
      setGlyph(billboard, look, false)
      this.drawn.set(item.id, { item, look, billboard })
    }
    for (const [id, d] of this.drawn) {
      if (keep.has(id)) continue
      this.billboards.remove(d.billboard)
      this.drawn.delete(id)
    }
    this.select(selectedId)
    this.cull()
    this.scene.requestRender()
  }

  /** Lights the selected item and names it; the one before goes back to its quiet look. */
  select(id: string | null) {
    const before = this.selectedId ? this.drawn.get(this.selectedId) : undefined
    if (before) setGlyph(before.billboard, before.look, false)
    if (this.label) {
      this.labels.remove(this.label)
      this.label = null
    }
    this.selectedId = id
    const now = id ? this.drawn.get(id) : undefined
    if (!now) return
    setGlyph(now.billboard, now.look, true)
    const [lat, lon] = now.item.coords[0]
    this.label = this.labels.add({
      position: this.position(lat, lon),
      text: now.item.name || now.item.kind,
      font: this.font.css(8),
      style: LabelStyle.FILL_AND_OUTLINE,
      outlineWidth: this.font.outline,
      outlineColor: this.font.halo,
      fillColor: Color.fromCssColorString(LIT),
      horizontalOrigin: HorizontalOrigin.LEFT,
      verticalOrigin: VerticalOrigin.CENTER,
      pixelOffset: new Cartesian2(Math.round((now.look.size / 2 + 6) * (window.devicePixelRatio || 1)), 0),
      scale: this.font.scale,
      disableDepthTestDistance: Number.POSITIVE_INFINITY,
    })
    this.scene.requestRender()
  }

  /** The item drawn nearest a window point, within `radiusPx`, among those shown at this distance. */
  pick(at: Cartesian2, radiusPx = 8): string | null {
    const cam = this.scene.camera.positionWC
    let best: string | null = null
    let bestD = radiusPx
    for (const [id, d] of this.drawn) {
      if (!d.billboard.show) continue
      const pos = d.billboard.position
      if (Cartesian3.distance(cam, pos) > d.look.maxM) continue
      const w = SceneTransforms.worldToWindowCoordinates(this.scene, pos, this.scratch)
      if (!w) continue
      const dist = Math.hypot(w.x - at.x, w.y - at.y) - d.look.size / 2
      if (dist < bestD) {
        bestD = dist
        best = id
      }
    }
    return best
  }

  /** Where an item is drawn, for the map to frame it. */
  where(id: string): { lat: number; lon: number } | null {
    const d = this.drawn.get(id)
    return d ? { lat: d.item.coords[0][0], lon: d.item.coords[0][1] } : null
  }

  /** The ground under the items has refined: set them back on it. */
  reground() {
    for (const d of this.drawn.values()) {
      const [lat, lon] = d.item.coords[0]
      d.billboard.position = this.position(lat, lon)
    }
    if (this.label && this.selectedId) {
      const d = this.drawn.get(this.selectedId)
      if (d) this.label.position = this.position(d.item.coords[0][0], d.item.coords[0][1])
    }
  }

  destroy() {
    clearInterval(this.ageTimer)
    this.removeCull()
    this.scene.primitives.remove(this.billboards)
    this.scene.primitives.remove(this.labels)
  }
}
