/**
 * Close-up night view, past the last level of real night imagery (NASA VIIRS Black Marble,
 * ~500 m). Built only from real data: the measured night light says where and how brightly
 * the ground is lit; OpenStreetMap streets and buildings say where in that area the light
 * sits; the day satellite photo, dimmed to moonlight, gives the ground. Streets glow only
 * where VIIRS measured light, and only as strongly.
 */
import type { VectorTile } from '@mapbox/vector-tile'
import { TILE } from './relief'
import { is, road, tracePath } from './streets'

const UNLIT = [30, 28, 55] // Black Marble colour of unlit land; what's above it is emitted light
const MOONLIGHT = [0.05, 0.06, 0.09] // day photo → moonlit ground (dim, slightly blue)
const AMBIENT = 0.03 // light seen everywhere in a lit area (sky glow, unmapped lights)
const GAIN = 0.9 // light on streets and buildings
const EXPOSURE = 1.4
// Street lighting colour: sodium orange, turning to white LED where light is most intense.
const SODIUM = [1, 0.62, 0.3]
const LED = [1, 0.93, 0.82]

// Brighter streets carry more light: arterials are lit more densely than side streets.
const LIT_ROADS = [
  { filter: is('class', 'service'), minZoom: 14, width: road(0.8), core: 0.35 },
  { filter: is('class', 'minor'), minZoom: 0, width: road(1.2), core: 0.55 },
  { filter: is('class', 'tertiary', 'secondary'), minZoom: 0, width: road(1.8), core: 0.8 },
  { filter: is('class', 'primary', 'trunk', 'motorway'), minZoom: 0, width: road(2.8, 0.7), core: 1 },
]

/**
 * @param mask   scratch TILE x TILE canvas
 * @param day    day imagery for this tile (RGBA), or null
 * @param lights Black Marble for this tile, magnified to TILE x TILE (RGBA)
 * @param tile   vector tile `depth` levels above x/y/z, or null
 */
export function drawNight(
  mask: OffscreenCanvasRenderingContext2D,
  day: Uint8ClampedArray | null,
  lights: Uint8ClampedArray,
  tile: VectorTile | null,
  x: number,
  y: number,
  z: number,
  depth: number,
) {
  // Where light is emitted: glowing streets and faintly lit buildings, white on black.
  mask.globalCompositeOperation = 'source-over'
  mask.filter = 'none'
  mask.globalAlpha = 1
  mask.fillStyle = '#000'
  mask.fillRect(0, 0, TILE, TILE)
  if (tile) {
    mask.globalCompositeOperation = 'lighter'
    mask.lineCap = 'round'
    mask.lineJoin = 'round'
    mask.strokeStyle = '#fff'
    mask.fillStyle = '#fff'
    const buildings = z >= 15 ? tracePath(tile, 'building', x, y, depth, 'polygon') : null
    if (buildings) {
      mask.globalAlpha = 0.12 // lit windows
      mask.fill(buildings)
    }
    for (const r of LIT_ROADS) {
      if (z < r.minZoom) continue
      const path = tracePath(tile, 'transportation', x, y, depth, 'line', r.filter)
      if (!path) continue
      const w = r.width(z)
      // Soft halo of light spilling around the street, then the bright street itself.
      mask.filter = `blur(${Math.max(1, w)}px)`
      mask.globalAlpha = 0.2 * r.core
      mask.lineWidth = w * 3
      mask.stroke(path)
      mask.filter = 'none'
      mask.globalAlpha = r.core
      mask.lineWidth = w
      mask.stroke(path)
    }
  }
  const m = mask.getImageData(0, 0, TILE, TILE).data

  const out = new Uint8ClampedArray(TILE * TILE * 4)
  for (let i = 0; i < out.length; i += 4) {
    // Measured light intensity here, 0 (unlit) to 1 (sensor saturated, as in city centres).
    let intensity = 0
    for (let c = 0; c < 3; c++) intensity = Math.max(intensity, (lights[i + c] - UNLIT[c]) / (255 - UNLIT[c]))
    intensity = Math.max(0, intensity)
    const light = intensity * (AMBIENT + GAIN * (m[i] / 255))
    const led = 0.4 * intensity ** 4 // only the most intense areas lean white
    for (let c = 0; c < 3; c++) {
      const tint = SODIUM[c] + (LED[c] - SODIUM[c]) * led
      // Film-like response, so bright streets roll off to white instead of clipping into a wash.
      const glow = 1 - Math.exp(-EXPOSURE * light * tint)
      out[i + c] = (day ? day[i + c] * MOONLIGHT[c] : 0) + 255 * glow
    }
    out[i + 3] = 255
  }
  return out
}
