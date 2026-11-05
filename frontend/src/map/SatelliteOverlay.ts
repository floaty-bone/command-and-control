import { ClassificationType, Color, ImageMaterialProperty, Math as CesiumMath, Rectangle, type Entity, type Viewer } from 'cesium'
import type { Source } from '../data/sources'

/**
 * Satellite infrared over the map (WEATHER_PLAN.md step 4): for each satellite ticked, one picture of the view (and a
 * margin) from its map service, asked for again when the camera stops, drawn on the ground like a zone's fill so it
 * shows in either map style. Infrared is turned into what a pilot reads off it: cold cloud tops white, lower cloud
 * grey, the warm ground clear, so the map under it still reads. Neighbouring satellites meet at their sources'
 * edges. For looking at only: the decision data (storm cells, the models' cloud, radar) is held on board.
 */

/** The widest a picture is asked for, pixels. */
const MAX_PX = 1280
/** Around the view, as a fraction of its size, so a small pan needs no new picture. */
const MARGIN = 0.25

interface Shown {
  entity: Entity
  box: [number, number, number, number]
  url: string
}

export class SatelliteOverlay {
  private readonly viewer: Viewer
  private sources: Source[] = []
  private shown = new Map<string, Shown>()
  private seq = 0
  private readonly removeMove: () => void

  constructor(viewer: Viewer) {
    this.viewer = viewer
    this.removeMove = viewer.camera.moveEnd.addEventListener(() => this.refresh())
  }

  /** Draws exactly these imagery sources; none hides it. */
  set(sources: Source[]) {
    this.sources = sources.filter((s) => s.imagery)
    for (const [id, s] of this.shown) {
      if (this.sources.some((x) => x.id === id)) continue
      this.viewer.entities.remove(s.entity)
      this.shown.delete(id)
    }
    this.refresh()
  }

  /** The view and a margin, degrees: south, west, north, east; null when the camera sees past the globe's edge. */
  private view(): [number, number, number, number] | null {
    const r = this.viewer.camera.computeViewRectangle()
    if (!r) return null
    let [s, w, n, e] = [r.south, r.west, r.north, r.east].map(CesiumMath.toDegrees)
    if (e < w) e += 360
    const dl = (n - s) * MARGIN
    const dw = (e - w) * MARGIN
    return [Math.max(-85, s - dl), w - dw, Math.min(85, n + dl), e + dw]
  }

  private refresh() {
    const view = this.view()
    if (!view || !this.sources.length) return
    const seq = ++this.seq
    for (const src of this.sources) {
      const im = src.imagery!
      // The part of the view this satellite draws; a view across the dateline is drawn west of it only.
      const s = Math.max(view[0], im.south)
      const n = Math.min(view[2], im.north)
      const w = Math.max(Math.min(view[1], 180), im.west)
      const e = Math.min(Math.min(view[3], 180), im.east)
      const had = this.shown.get(src.id)
      if (s >= n || w >= e) {
        if (had) had.entity.show = false
        continue
      }
      const box: [number, number, number, number] = [s, w, n, e]
      const aspect = (e - w) / Math.max(1e-6, n - s)
      const width = Math.round(aspect >= 1 ? MAX_PX : MAX_PX * aspect)
      const height = Math.round(aspect >= 1 ? MAX_PX / aspect : MAX_PX)
      const sep = src.url.includes('?') ? '&' : '?'
      const url =
        `${src.url}${sep}SERVICE=WMS&REQUEST=GetMap&VERSION=1.3.0&LAYERS=${encodeURIComponent(im.layer)}&STYLES=${encodeURIComponent(im.style)}` +
        `&CRS=EPSG:4326&BBOX=${s.toFixed(3)},${w.toFixed(3)},${n.toFixed(3)},${e.toFixed(3)}&WIDTH=${width}&HEIGHT=${height}&FORMAT=image/png&TRANSPARENT=TRUE`
      if (had?.url === url) {
        had.entity.show = true
        continue
      }
      void picture(url).then((canvas) => {
        if (seq !== this.seq || !canvas || !this.sources.some((x) => x.id === src.id)) return
        const old = this.shown.get(src.id)
        if (old) this.viewer.entities.remove(old.entity)
        const entity = this.viewer.entities.add({
          rectangle: {
            coordinates: Rectangle.fromDegrees(w, s, e, n),
            material: new ImageMaterialProperty({ image: canvas, transparent: true, color: Color.WHITE }),
            classificationType: ClassificationType.TERRAIN,
          },
        })
        this.shown.set(src.id, { entity, box, url })
        this.viewer.scene.requestRender()
      })
    }
  }

  destroy() {
    this.removeMove()
    for (const s of this.shown.values()) this.viewer.entities.remove(s.entity)
    this.shown.clear()
  }
}

/** The service's picture as infrared reads: brightness kept as grey, and as opacity, so the warm ground is clear. */
async function picture(url: string): Promise<HTMLCanvasElement | null> {
  const img = new Image()
  img.crossOrigin = 'anonymous'
  img.src = url
  try {
    await img.decode()
  } catch {
    return null
  }
  const canvas = document.createElement('canvas')
  canvas.width = img.naturalWidth
  canvas.height = img.naturalHeight
  const g = canvas.getContext('2d', { willReadFrequently: true })
  if (!g || !canvas.width) return null
  g.drawImage(img, 0, 0)
  const data = g.getImageData(0, 0, canvas.width, canvas.height)
  const px = data.data
  for (let k = 0; k < px.length; k += 4) {
    const lum = (0.299 * px[k] + 0.587 * px[k + 1] + 0.114 * px[k + 2]) / 255
    // Below a mid grey (warm ground, the sea) clear; brighter tops more opaque, never fully so.
    const a = Math.min(1, Math.max(0, (lum - 0.42) / 0.45))
    const grey = Math.round(170 + 85 * lum)
    px[k] = px[k + 1] = px[k + 2] = grey
    px[k + 3] = Math.round(a * px[k + 3] * 0.72)
  }
  g.putImageData(data, 0, 0)
  return canvas
}
