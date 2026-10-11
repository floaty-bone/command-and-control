/**
 * Flat-earth helpers for the simulation. Everything here moves a few kilometres at most, where
 * treating a degree as a fixed number of metres (scaled by latitude for longitude) is accurate to
 * well under a metre, and far cheaper than great-circle maths on every tick.
 */

export const KNOT_MS = 0.514444
export const M_PER_DEG = 111_320

const cosLat = (lat: number) => Math.cos((lat * Math.PI) / 180)

export const metresBetween = (lat1: number, lon1: number, lat2: number, lon2: number) =>
  Math.hypot((lat2 - lat1) * M_PER_DEG, (lon2 - lon1) * M_PER_DEG * cosLat((lat1 + lat2) / 2))

/** Bearing in degrees clockwise from north — the `heading` convention used throughout. */
export const bearingTo = (lat1: number, lon1: number, lat2: number, lon2: number) => {
  const north = (lat2 - lat1) * M_PER_DEG
  const east = (lon2 - lon1) * M_PER_DEG * cosLat((lat1 + lat2) / 2)
  return ((Math.atan2(east, north) * 180) / Math.PI + 360) % 360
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

/** The point `metres` along `heading` from lat/lon. */
export const advance = (lat: number, lon: number, heading: number, metres: number) => {
  const h = (heading * Math.PI) / 180
  return {
    lat: lat + (metres * Math.cos(h)) / M_PER_DEG,
    lon: lon + (metres * Math.sin(h)) / (M_PER_DEG * cosLat(lat)),
  }
}
