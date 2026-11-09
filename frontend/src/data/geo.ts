/**
 * Geometry on the WGS-84 ellipsoid for the map and the simulation (GEODESY_PLAN step 5), as the node has it
 * (`c2_route::geo`): distances and courses are geodesic, by Karney's algorithm (`geographiclib-geodesic`), exact
 * anywhere, poles and antimeridian included. Short distances, the simulator's every-tick checks, are measured by the
 * local radii of curvature, within 4 mm of Karney's up to 5 km and far cheaper (the node's `short_leg`).
 */
import { Geodesic } from 'geographiclib-geodesic'

export const KNOT_MS = 0.514444
/** Metres in a degree, for nudging a point a few metres on the map: not for measuring. */
export const M_PER_DEG = 111_320
/** The mean Earth radius, metres: the node's (`c2_route::geo::EARTH_R`). */
export const EARTH_R = 6_371_008.8

const WGS84 = Geodesic.WGS84
const A = 6_378_137
const F = 1 / 298.257223563
const E2 = F * (2 - F)
const RAD = Math.PI / 180

const wrapLon = (lon: number) => ((((lon + 180) % 360) + 360) % 360) - 180

/** Past this, or nearer a pole than `SHORT_MAX_LAT`, distances are Karney's (the node's thresholds). */
const SHORT_MAX_M = 5_000
const SHORT_MAX_LAT = 80

/** By the local radii at the middle latitude: [metres, course halfway along], or null where Karney's is needed. */
function short(lat1: number, lon1: number, lat2: number, lon2: number): [number, number] | null {
  if (Math.max(Math.abs(lat1), Math.abs(lat2)) > SHORT_MAX_LAT) return null
  const mid = ((lat1 + lat2) / 2) * RAD
  const w = Math.sqrt(1 - E2 * Math.sin(mid) ** 2)
  const north = (lat2 - lat1) * RAD * ((A * (1 - E2)) / (w * w * w))
  const east = wrapLon(lon2 - lon1) * RAD * (A / w) * Math.cos(mid)
  const d = Math.hypot(north, east)
  return d > SHORT_MAX_M ? null : [d, ((Math.atan2(east, north) / RAD) + 360) % 360]
}

/** Geodesic distance on WGS-84, metres. */
export const metresBetween = (lat1: number, lon1: number, lat2: number, lon2: number) =>
  short(lat1, lon1, lat2, lon2)?.[0] ?? WGS84.Inverse(lat1, lon1, lat2, lon2, Geodesic.DISTANCE).s12!

/** The course to steer, degrees clockwise from north (the `heading` convention used throughout): the geodesic's
 * initial course, or a short one's halfway along. */
export const bearingTo = (lat1: number, lon1: number, lat2: number, lon2: number) => {
  const s = short(lat1, lon1, lat2, lon2)
  if (s) return s[1]
  return (WGS84.Inverse(lat1, lon1, lat2, lon2, Geodesic.AZIMUTH).azi1! + 360) % 360
}

/**
 * Points along the geodesic from `a` to `b`, `a` left out and `b` last, no more than `stepM` apart: for drawing a
 * long leg on the globe, where the straight chord between its ends runs under the ground (630 km under at 5,700 km).
 * `f` is each point's share of the way, for interpolating a height.
 */
export function alongGeodesic(a: { lat: number; lon: number }, b: { lat: number; lon: number }, stepM: number) {
  const line = WGS84.InverseLine(a.lat, a.lon, b.lat, b.lon, Geodesic.LATITUDE | Geodesic.LONGITUDE | Geodesic.DISTANCE_IN)
  const d = line.s13
  const n = Math.max(1, Math.ceil(d / stepM))
  const out: { lat: number; lon: number; f: number }[] = []
  for (let i = 1; i < n; i++) {
    const p = line.Position((d * i) / n, Geodesic.LATITUDE | Geodesic.LONGITUDE)
    out.push({ lat: p.lat2!, lon: wrapLon(p.lon2!), f: i / n })
  }
  out.push({ lat: b.lat, lon: b.lon, f: 1 })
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

/** The point `metres` along the geodesic leaving lat/lon on `heading`: one tick's move, right at the poles and across
 * the antimeridian (longitude wrapped). */
export const advance = (lat: number, lon: number, heading: number, metres: number) => {
  if (metres === 0) return { lat, lon }
  const p = WGS84.Direct(lat, lon, heading, metres, Geodesic.LATITUDE | Geodesic.LONGITUDE)
  return { lat: p.lat2!, lon: wrapLon(p.lon2!) }
}
