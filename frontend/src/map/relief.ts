/**
 * Terrain shading for flat basemaps, so topography reads even from straight above.
 * Pure function of a decoded elevation tile, so it runs in a worker (or anywhere).
 */
export const TILE = 256

const EARTH_CIRCUMFERENCE = 40_075_016.686

/**
 * There is no sun. Relief is shaded from two measures that depend only on the shape of the
 * ground, never on which way it faces, so every flank of a ridge is drawn identically and
 * nothing is left in the dark:
 *
 *  - steepness darkens, separating flanks from level ground;
 *  - local form lightens convex ground and darkens hollows. Steepness alone cannot tell a
 *    ridge crest from a valley floor — both are flat — so this is what keeps topography
 *    legible once a light direction is gone.
 */
// Local form carries most of the signal, so it is weighted above raw steepness. These are
// measured against real High Atlas tiles rather than guessed: the aim is that nothing crushes
// to black, ridges brighten without clipping, and the spread stays as wide as a sun hillshade's.
const STEEP_DARKEN = 0.2 // max alpha of black on the steepest ground
const FORM_LIGHTEN = 0.44 // max alpha of white on ridges and spurs
const FORM_DARKEN = 0.48 // max alpha of black in gullies and basins
// Texels out to which ground is compared against its surroundings to judge convexity. Small
// enough to pick out individual spurs and gullies, wide enough not to just echo the gradient.
const FORM_RADIUS = 6
const FORM_GAIN = 1.4 // real terrain only swings this measure a fraction of its range
// Steepness that counts as fully steep, as a slope tangent. Mountain terrain sits near the top
// of its range: measured across these tiles the 95th percentile is ~2.17, and a lower ceiling
// saturates the median pixel, which flattens the whole tile to one tone.
const STEEP_FULL = 2.2

/**
 * Shades `pixels` (TILE x TILE RGBA, modified in place) with hillshading from `dem`.
 * @param dem   TILE x TILE elevations (metres) of the source tile
 * @param x,y,z the output tile
 * @param depth how many levels the output is below the source (0 = same tile); the output
 *              then covers a sub-square of the source, sampled bilinearly
 */
export function shadeRelief(
  pixels: Uint8ClampedArray,
  dem: Float32Array,
  x: number,
  y: number,
  z: number,
  depth: number,
  exaggeration: number,
) {
  const span = TILE / 2 ** depth
  const ox = (x % 2 ** depth) * span
  const oy = (y % 2 ** depth) * span
  const step = span / TILE
  const n = 2 ** z
  // The elevation data is ~30 m: past z13 shading would only show its interpolation blotches,
  // so it fades out as the street detail takes over.
  const strength = Math.min(1, Math.max(0, (17 - z) / 4))
  if (strength === 0) return

  const height = (sx: number, sy: number) => {
    sx = Math.min(TILE - 1, Math.max(0, sx))
    sy = Math.min(TILE - 1, Math.max(0, sy))
    const x0 = Math.floor(sx)
    const y0 = Math.floor(sy)
    const x1 = Math.min(TILE - 1, x0 + 1)
    const y1 = Math.min(TILE - 1, y0 + 1)
    const fx = sx - x0
    const fy = sy - y0
    const top = dem[y0 * TILE + x0] * (1 - fx) + dem[y0 * TILE + x1] * fx
    const bottom = dem[y1 * TILE + x0] * (1 - fx) + dem[y1 * TILE + x1] * fx
    return top * (1 - fy) + bottom * fy
  }

  for (let row = 0; row < TILE; row++) {
    const lat = Math.atan(Math.sinh(Math.PI * (1 - (2 * (y + (row + 0.5) / TILE)) / n)))
    const metresPerTexel = (EARTH_CIRCUMFERENCE * Math.cos(lat)) / (TILE * n)
    const k = exaggeration / (2 * metresPerTexel)
    const sy = oy + (row + 0.5) * step - 0.5

    const r = FORM_RADIUS * step
    // Scales a height difference across the ring into the same units as the gradient below.
    const formK = (2 * k) / FORM_RADIUS

    for (let col = 0; col < TILE; col++) {
      const sx = ox + (col + 0.5) * step - 0.5
      const h = height(sx, sy)
      if (h <= 0) continue // sea: leave flat

      // Steepness, from central differences (y grows southward in the tile). Only the
      // magnitude is used, so the direction of the slope never affects the result.
      const gx = (height(sx + step, sy) - height(sx - step, sy)) * k
      const gy = (height(sx, sy + step) - height(sx, sy - step)) * k
      const steep = Math.min(1, Math.sqrt(gx * gx + gy * gy) / STEEP_FULL)

      // Local form: this point against the mean of a ring around it. Above its surroundings
      // is convex, below is a hollow.
      const ring =
        (height(sx + r, sy) +
          height(sx - r, sy) +
          height(sx, sy + r) +
          height(sx, sy - r) +
          height(sx + r, sy + r) +
          height(sx - r, sy - r) +
          height(sx + r, sy - r) +
          height(sx - r, sy + r)) /
        8
      const form = Math.max(-1, Math.min(1, (h - ring) * formK * FORM_GAIN))

      const lighten = Math.max(0, form) * FORM_LIGHTEN
      const darken = steep * STEEP_DARKEN + Math.max(0, -form) * FORM_DARKEN
      const net = lighten - darken
      const tint = net >= 0 ? 255 : 0
      const a = strength * Math.min(1, Math.abs(net))
      const i = (row * TILE + col) * 4
      pixels[i] += (tint - pixels[i]) * a
      pixels[i + 1] += (tint - pixels[i + 1]) * a
      pixels[i + 2] += (tint - pixels[i + 2]) * a
    }
  }
}
