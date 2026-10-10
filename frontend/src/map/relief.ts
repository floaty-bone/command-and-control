/**
 * Terrain shading for flat basemaps, so topography reads even from straight above.
 * Pure function of a decoded elevation tile, so it runs in a worker (or anywhere).
 */
export const TILE = 256

const EARTH_CIRCUMFERENCE = 40_075_016.686
// Sun from the north-west, 45° up: the cartographic convention, so slopes read as raised, not sunken.
const SUN_E = -0.5
const SUN_N = 0.5
const SUN_UP = Math.SQRT1_2

/**
 * Wrap lighting — (dot + 1) / 2 rather than max(0, dot).
 *
 * Clamping at the terminator collapses every slope steeper than the sun's grazing angle onto
 * one flat black, so a whole hillside facing away from the sun carries no readable shape at
 * all. Wrapping keeps those slopes separating by steepness while leaving the sunlit side
 * arithmetically identical, which is what lets both sides of a ridge be read at once.
 */
const FLAT = (SUN_UP + 1) / 2 // value over level ground, which stays untinted
const LIT_SPAN = 1 - FLAT // brightest case: a 45° slope square to the sun
// Darkest case worth scaling to: a slope of MAX_SLOPE facing directly away. The sun's
// horizontal component equals SUN_UP here, so the unit normal's dot product is
// SUN_UP * (cos - sin). Steeper ground is rare at 30 m sampling and simply clamps.
const MAX_SLOPE = Math.PI / 3
const SHADE_SPAN = FLAT - (1 + SUN_UP * (Math.cos(MAX_SLOPE) - Math.sin(MAX_SLOPE))) / 2
// LAND (streets.ts) is a dark grey again, so highlights have most of the room to climb toward
// white, while shadows (already close to black) need a bit more alpha to read as darkening
// rather than just blending into the base.
const HIGHLIGHT = 0.36 // max alpha of white on sunlit slopes
const SHADOW = 0.48 // max alpha of black on shaded slopes

/** A bilinear sampler over a TILE x TILE `dem`, clamped at the edges. */
function sampler(dem: Float32Array) {
  return (sx: number, sy: number) => {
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
}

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

  const height = sampler(dem)

  for (let row = 0; row < TILE; row++) {
    const lat = Math.atan(Math.sinh(Math.PI * (1 - (2 * (y + (row + 0.5) / TILE)) / n)))
    const metresPerTexel = (EARTH_CIRCUMFERENCE * Math.cos(lat)) / (TILE * n)
    const k = exaggeration / (2 * metresPerTexel)
    const sy = oy + (row + 0.5) * step - 0.5

    for (let col = 0; col < TILE; col++) {
      const sx = ox + (col + 0.5) * step - 0.5
      if (height(sx, sy) <= 0) continue // sea: leave flat
      // Surface normal from central differences (y grows southward in the tile).
      const nx = -(height(sx + step, sy) - height(sx - step, sy)) * k
      const ny = (height(sx, sy + step) - height(sx, sy - step)) * k
      const dot = (nx * SUN_E + ny * SUN_N + SUN_UP) / Math.sqrt(nx * nx + ny * ny + 1)

      // White on lit slopes, black on shaded ones, nothing on flat ground.
      const d = (dot + 1) / 2 - FLAT
      const tint = d >= 0 ? 255 : 0
      const a =
        strength *
        (d >= 0
          ? Math.min(1, d / LIT_SPAN) * HIGHLIGHT
          : Math.min(1, -d / SHADE_SPAN) * SHADOW)
      const i = (row * TILE + col) * 4
      pixels[i] += (tint - pixels[i]) * a
      pixels[i + 1] += (tint - pixels[i + 1]) * a
      pixels[i + 2] += (tint - pixels[i + 2]) * a
    }
  }
}
