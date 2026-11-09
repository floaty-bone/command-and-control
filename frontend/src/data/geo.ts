/**
 * Geometry on the sphere for the map and the simulation. Distances and bearings are great-circle ones, so an asset
 * steered by `bearingTo` every tick flies the great circle the node planned, across an ocean as across a valley.
 * `advance` moves a single tick's few metres on the flat, where that is accurate to well under a metre.
 */

export const KNOT_MS = 0.514444
export const M_PER_DEG = 111_320
/** The mean Earth radius, metres: the node's (`c2_route::geo::EARTH_R`). */
export const EARTH_R = 6_371_008.8

const RAD = Math.PI / 180
const cosLat = (lat: number) => Math.cos(lat * RAD)

/** Great-circle distance, metres. */
export const metresBetween = (lat1: number, lon1: number, lat2: number, lon2: number) => {
  const dp = (lat2 - lat1) * RAD
  const dl = (lon2 - lon1) * RAD
  const h = Math.sin(dp / 2) ** 2 + Math.cos(lat1 * RAD) * Math.cos(lat2 * RAD) * Math.sin(dl / 2) ** 2
  return 2 * EARTH_R * Math.asin(Math.min(1, Math.sqrt(h)))
}

/** The initial great-circle course, degrees clockwise from north: the `heading` convention used throughout. */
export const bearingTo = (lat1: number, lon1: number, lat2: number, lon2: number) => {
  const p1 = lat1 * RAD
  const p2 = lat2 * RAD
  const dl = (lon2 - lon1) * RAD
  const y = Math.sin(dl) * Math.cos(p2)
  const x = Math.cos(p1) * Math.sin(p2) - Math.sin(p1) * Math.cos(p2) * Math.cos(dl)
  return ((Math.atan2(y, x) / RAD) + 360) % 360
}

/**
 * Points along the great circle from `a` to `b`, `a` left out and `b` last, no more than `stepM` apart: for drawing a
 * long leg on the globe, where the straight chord between its ends runs under the ground (630 km under at 5,700 km).
 * `f` is each point's share of the way, for interpolating a height.
 */
export function alongGreatCircle(a: { lat: number; lon: number }, b: { lat: number; lon: number }, stepM: number) {
  const d = metresBetween(a.lat, a.lon, b.lat, b.lon)
  const n = Math.max(1, Math.ceil(d / stepM))
  const out: { lat: number; lon: number; f: number }[] = []
  const sigma = d / EARTH_R
  if (n === 1 || sigma < 1e-9) return [{ lat: b.lat, lon: b.lon, f: 1 }]
  const v = (p: { lat: number; lon: number }) => [Math.cos(p.lat * RAD) * Math.cos(p.lon * RAD), Math.cos(p.lat * RAD) * Math.sin(p.lon * RAD), Math.sin(p.lat * RAD)]
  const [va, vb] = [v(a), v(b)]
  for (let i = 1; i <= n; i++) {
    const f = i / n
    const ka = Math.sin((1 - f) * sigma) / Math.sin(sigma)
    const kb = Math.sin(f * sigma) / Math.sin(sigma)
    const x = ka * va[0] + kb * vb[0]
    const y = ka * va[1] + kb * vb[1]
    const z = ka * va[2] + kb * vb[2]
    out.push({ lat: Math.atan2(z, Math.hypot(x, y)) / RAD, lon: Math.atan2(y, x) / RAD, f })
  }
  return out
}

/**
 * The heading that flies a clockwise circle of `radiusM` round a centre: along the tangent when on
 * the circle, turning in towards it from outside (straight at it from far off) and out from inside.
 */
export const orbitHeading = (lat: number, lon: number, center: { lat: number; lon: number }, radiusM: number) => {
  const off = (metresBetween(lat, lon, center.lat, center.lon) - radiusM) / radiusM
  const correction = Math.max(-1, Math.min(1, off)) * 90
  return (bearingTo(lat, lon, center.lat, center.lon) - 90 + correction + 360) % 360
}

/** The point `metres` along `heading` from lat/lon: one tick's move, on the flat. */
export const advance = (lat: number, lon: number, heading: number, metres: number) => {
  const h = (heading * Math.PI) / 180
  return {
    lat: lat + (metres * Math.cos(h)) / M_PER_DEG,
    lon: lon + (metres * Math.sin(h)) / (M_PER_DEG * cosLat(lat)),
  }
}
