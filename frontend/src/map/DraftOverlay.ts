import { SceneTransforms, type Cartesian2, type Cartesian3, type Scene } from 'cesium'
import type { DraftView } from './ZoneDrawer'

/** The draft's colours: the interface's neutrals, as the rest of the app draws what is being made. */
const LINE = 'rgba(245, 245, 247, 0.85)'
const LINE_FAINT = 'rgba(245, 245, 247, 0.45)'
const FILL = '#0d0d0f'
const MARK = '#f5f5f7'
const FONT = "10px -apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Inter Variable', 'Segoe UI Variable', system-ui, sans-serif"

/**
 * The zone draft's corners and rubber band, on a 2D canvas over the map. Drawn after every frame (so it
 * moves with the camera) and straight from a mouse move (so the band is under the cursor the moment it
 * moves, with no Cesium frame or geometry rebuild in between). Every mark lands on whole pixels.
 */
export class DraftOverlay {
  private canvas: HTMLCanvasElement
  private ctx: CanvasRenderingContext2D
  private width = 1
  private height = 1
  private ratio = 1
  private blank = true

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas
    this.ctx = canvas.getContext('2d')!
  }

  resize(width: number, height: number) {
    this.ratio = Math.min(window.devicePixelRatio || 1, 2)
    this.width = width
    this.height = height
    this.canvas.width = Math.round(width * this.ratio)
    this.canvas.height = Math.round(height * this.ratio)
    this.canvas.style.width = `${width}px`
    this.canvas.style.height = `${height}px`
    this.blank = false
  }

  draw(scene: Scene, view: DraftView | null) {
    const ctx = this.ctx
    if (!view) {
      // Nothing being drawn: clear once, then leave the canvas alone.
      if (!this.blank) ctx.clearRect(0, 0, this.canvas.width, this.canvas.height)
      this.blank = true
      return
    }
    this.blank = false
    ctx.setTransform(this.ratio, 0, 0, this.ratio, 0, 0)
    ctx.clearRect(0, 0, this.width, this.height)
    const at = (p: Cartesian3) => SceneTransforms.worldToWindowCoordinates(scene, p) ?? null
    const nodes = view.nodes.map(at)
    const cursor = view.cursor

    // The rubber band: dashed from the last corner to the cursor, and on to the first once it would
    // close a ring. A circle being sized shows its ring instead.
    ctx.lineWidth = 1
    ctx.setLineDash([4, 4])
    if (view.ring) {
      const ring = view.ring.map(at)
      ctx.strokeStyle = LINE
      ctx.beginPath()
      ring.forEach((p, i) => p && (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)))
      ctx.stroke()
    } else if (view.shape === 'polygon' && cursor && nodes.length) {
      const last = nodes[nodes.length - 1]
      if (last) this.segment(last, cursor, LINE)
      const first = nodes[0]
      if (nodes.length >= 2 && first) this.segment(cursor, first, LINE_FAINT)
    }
    ctx.setLineDash([])

    // The corners: small squares in the dark fill with a light edge; the selected one filled. The
    // first is the close target, so it is drawn larger, and lights up when a click would close the ring.
    const closing =
      view.shape === 'polygon' &&
      nodes.length >= 3 &&
      cursor !== null &&
      nodes[0] !== null &&
      Math.hypot(nodes[0].x - cursor.x, nodes[0].y - cursor.y) <= view.closePx
    nodes.forEach((p, i) => {
      if (!p) return
      const first = view.shape === 'polygon' && i === 0 && nodes.length >= 3
      const size = first ? 9 : 7
      const lit = view.selected === i || (first && closing)
      // The fill on whole pixels, the 1 px edge on the half pixel inside it: both crisp.
      const x = Math.round(p.x) - (size - 1) / 2
      const y = Math.round(p.y) - (size - 1) / 2
      ctx.fillStyle = lit ? MARK : FILL
      ctx.fillRect(x, y, size, size)
      ctx.strokeStyle = MARK
      ctx.strokeRect(x + 0.5, y + 0.5, size - 1, size - 1)
      if (view.shape === 'polygon') this.label(String(i + 1), Math.round(p.x) + 8, Math.round(p.y) - 6)
    })
  }

  /** A dashed segment between two screen points. */
  private segment(a: Cartesian2, b: Cartesian2, colour: string) {
    const ctx = this.ctx
    ctx.strokeStyle = colour
    ctx.beginPath()
    ctx.moveTo(a.x, a.y)
    ctx.lineTo(b.x, b.y)
    ctx.stroke()
  }

  /** A corner's number, light on a thin dark halo so it reads over any ground. */
  private label(text: string, x: number, y: number) {
    const ctx = this.ctx
    ctx.font = FONT
    ctx.textBaseline = 'middle'
    ctx.lineJoin = 'round'
    ctx.lineWidth = 3
    ctx.strokeStyle = 'rgba(13, 13, 15, 0.85)'
    ctx.strokeText(text, x, y)
    ctx.fillStyle = MARK
    ctx.fillText(text, x, y)
    ctx.lineWidth = 1
  }
}
