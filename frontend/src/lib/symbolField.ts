import * as THREE from 'three'

/**
 * NATO symbols as the map's lit marks draw them (IDENTITY_PLAN step 5): `milsymbol` draws each distinct 2525C symbol
 * once, as thin white strokes, and that drawing is turned into a small distance field the glyph shader samples, so a
 * symbol gets the same lit line, glow, shade and faint tint inside as every other mark. The red channel is how far a
 * texel is from the nearest stroke (0 on it, 1 at `MAX_TEXELS` or more), the green whether it is inside the frame.
 *
 * `milsymbol` is loaded the first time a symbol is asked for, so the map pays nothing for it until NATO symbols are
 * switched on; until it has loaded, and its field is made, a mark keeps its usual shape.
 */

/** Texels across a field: the glyph's square (`GLYPH_HALF` 26 px either side) at two texels a pixel. */
export const FIELD_TEXELS = 104
/** Pixels the field covers either side of the mark's centre. */
export const FIELD_HALF_PX = 26
/** How far a distance is kept, in texels; past it, everything reads as far. */
const MAX_TEXELS = 12
/** The same in pixels, for the shader. */
export const FIELD_MAX_PX = MAX_TEXELS / 2
/** A friendly ground frame's width, in texels: about 17 px, a little larger than a lit mark so its icon reads. */
const FRIEND_WIDTH_TEXELS = 34

type Milsymbol = typeof import('milsymbol').default

let lib: Milsymbol | null = null
let loading = false
/** The `size` milsymbol is given, worked out once so a friendly ground frame is `FRIEND_WIDTH_TEXELS` wide. */
let size = 0
const fields = new Map<string, THREE.DataTexture | null>()

const OPTIONS = { frame: true, fill: false, icon: true, monoColor: '#ffffff', outlineWidth: 0, infoFields: false, strokeWidth: 4 }

/** The field for a symbol id, or null while it isn't ready yet (or the id isn't one milsymbol draws). */
export function fieldFor(sidc: string): THREE.DataTexture | null {
  if (fields.has(sidc)) return fields.get(sidc) ?? null
  if (!lib) {
    if (!loading) {
      loading = true
      void import('milsymbol').then((m) => (lib = m.default))
    }
    return null
  }
  const field = make(lib, sidc)
  fields.set(sidc, field)
  return field
}

function make(ms: Milsymbol, sidc: string): THREE.DataTexture | null {
  if (!size) {
    const reference = new ms.Symbol('SFGP-----------', { ...OPTIONS, size: 100 }).asCanvas(1)
    size = (100 * FRIEND_WIDTH_TEXELS) / reference.width
  }
  const symbol = new ms.Symbol(sidc, { ...OPTIONS, size })
  if (!symbol.isValid()) return null
  const drawn = symbol.asCanvas(1)
  const anchor = symbol.getAnchor()
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = FIELD_TEXELS
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx) return null
  ctx.drawImage(drawn, Math.round(FIELD_TEXELS / 2 - anchor.x), Math.round(FIELD_TEXELS / 2 - anchor.y))
  const alpha = ctx.getImageData(0, 0, FIELD_TEXELS, FIELD_TEXELS).data
  const n = FIELD_TEXELS
  const at = (x: number, y: number) => alpha[(y * n + x) * 4 + 3] / 255

  // The strokes, as points at their texels' centres.
  const strokes: number[] = []
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (at(x, y) > 0.35) strokes.push(x, y)

  // Inside the frame: what can't be reached from the edge without crossing a stroke.
  const outside = new Uint8Array(n * n)
  const queue: number[] = []
  const visit = (x: number, y: number) => {
    if (x < 0 || y < 0 || x >= n || y >= n) return
    const i = y * n + x
    if (outside[i] || at(x, y) > 0.1) return
    outside[i] = 1
    queue.push(i)
  }
  for (let k = 0; k < n; k++) visit(k, 0), visit(k, n - 1), visit(0, k), visit(n - 1, k)
  while (queue.length) {
    const i = queue.pop()!
    const x = i % n
    const y = (i - x) / n
    visit(x + 1, y), visit(x - 1, y), visit(x, y + 1), visit(x, y - 1)
  }

  // Each texel's distance to the nearest stroke, within reach; written bottom row first, as GL reads a texture.
  const data = new Uint8Array(n * n * 4)
  for (let y = 0; y < n; y++) {
    for (let x = 0; x < n; x++) {
      let best = MAX_TEXELS * MAX_TEXELS
      for (let k = 0; k < strokes.length; k += 2) {
        const dx = strokes[k] - x
        const dy = strokes[k + 1] - y
        const d2 = dx * dx + dy * dy
        if (d2 < best) best = d2
      }
      const o = ((n - 1 - y) * n + x) * 4
      data[o] = Math.round((Math.min(Math.sqrt(best), MAX_TEXELS) / MAX_TEXELS) * 255)
      data[o + 1] = outside[y * n + x] ? 0 : 255
      data[o + 3] = 255
    }
  }
  const texture = new THREE.DataTexture(data, n, n, THREE.RGBAFormat)
  texture.magFilter = THREE.LinearFilter
  texture.minFilter = THREE.LinearFilter
  texture.needsUpdate = true
  return texture
}
