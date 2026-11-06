import type { Asset } from './assets'
import type { Contact } from './contacts'
import type { Decided, Track } from './tracks'
import { bearingTo, metresBetween, M_PER_DEG } from './geo'
import { sensorOf } from './sensors'
import { cholesky, ellipseOf, measured, type Ellipse } from './uncertainty'
import { vehicleOf } from '../vehicles'

/** A unit normal, by Box-Muller. */
const normal = () => Math.sqrt(-2 * Math.log(1 - Math.random())) * Math.cos(2 * Math.PI * Math.random())

/**
 * Something seen, not yet a track (Lattice's `TEMPLATE_SENSOR_POINT_OF_INTEREST`): a sensor's glimpse at the edge
 * of its view, a TAK user's marker, or an operator's mark. It can be investigated, made a track, or dismissed.
 */
export interface Point {
  id: string
  /** POI-001 and so on. */
  name: string
  lat: number
  lon: number
  uncertainty?: Ellipse
  uncertaintyAt?: number
  /** What it is thought to be: "Edge of ALPHA-1's view". */
  note: string
  state: PointState
  /** The track made from it, or that opened where it is. */
  trackId?: string
  /** Who marked it: an asset's callsign, a TAK callsign, an operator's node. */
  markedBy: string
  /** Simulation seconds when it was marked. */
  at: number
  /** Kept until dismissed, as an operator's mark is; a sensor's goes after ten minutes. */
  kept: boolean
  /** Who dismissed it, or took it back, and when. */
  decided?: Decided
  /** The simulator's own: the contact a sensor's glimpse was of. */
  contactId?: string
  /** Marked by an operator as somewhere an asset can land: the divert table lists it (ROUTE_PLANNING_PLAN step 3.3). */
  landingSite?: boolean
}

export type PointState = 'open' | 'tracked' | 'dismissed'

/** A sensor's point is forgotten this long after it was marked, unless it became a track. */
export const POINT_LIFE_S = 10 * 60
/** A dismissed point stays in the list, dimmed, this long, so it can be taken back. */
export const DISMISSED_SHOWN_S = 10 * 60
/** A sensor sees something past its range, out to this share further, without making it out. */
const GLIMPSE_REACH = 1.3
/** At most one point a contact this often. */
const GLIMPSE_EVERY_S = 120
/** A glimpse is three times less sure than a look. */
const GLIMPSE_ERROR = 3

/** The next free POI-NNN name, or LS-NNN for a landing site. */
export function nextPointName(points: Point[], prefix = 'POI'): string {
  const used = points.map((p) => new RegExp(`^${prefix}-(\\d+)$`).exec(p.name)?.[1]).map(Number).filter(Number.isFinite)
  return `${prefix}-${String(Math.max(0, ...used) + 1).padStart(3, '0')}`
}

/** An operator's mark: open, kept until dismissed. */
export const markedPoint = (points: Point[], id: string, lat: number, lon: number, by: string, time: number, landingSite = false): Point => ({
  id,
  name: nextPointName(points, landingSite ? 'LS' : 'POI'),
  ...(landingSite ? { landingSite } : {}),
  lat,
  lon,
  note: '',
  state: 'open',
  markedBy: by,
  at: time,
  kept: true,
})

/**
 * The sensors' glimpses: a contact just past an asset's range, in its field of view, that no track of it holds,
 * becomes a point (at most one a contact every two minutes), as sure as three times the sensor's error there. A
 * glimpse a track has since opened on, within its ellipse, is closed as tracked; one ten minutes old is forgotten.
 */
export function glimpse(points: Point[], opened: number, contacts: Contact[], assets: Asset[], tracks: Track[], time: number): { points: Point[]; pointsOpened: number } {
  let count = opened
  const next = points
    .filter((p) => p.kept || p.state === 'tracked' || time - p.at <= POINT_LIFE_S)
    .map((p) => {
      if (p.kept || p.state !== 'open' || !p.contactId) return p
      const t = tracks.find((x) => x.contactId === p.contactId && x.trackedBy.length)
      return t && p.uncertainty && metresBetween(p.lat, p.lon, t.lat, t.lon) <= p.uncertainty.semiMajorM ? { ...p, state: 'tracked' as const, trackId: t.id } : p
    })
  for (const c of contacts) {
    if (c.hidden || tracks.some((t) => t.contactId === c.id && t.trackedBy.length)) continue
    if (next.some((p) => p.contactId === c.id && time - p.at < GLIMPSE_EVERY_S)) continue
    const by = assets.find((a) => {
      const s = sensorOf(a)
      const d = metresBetween(a.lat, a.lon, c.lat, c.lon)
      if (a.source || s.rangeM <= 0 || d <= s.rangeM || d > s.rangeM * GLIMPSE_REACH) return false
      return s.halfAngleDeg >= 180 || Math.abs(((bearingTo(a.lat, a.lon, c.lat, c.lon) - s.heading + 540) % 360) - 180) <= s.halfAngleDeg
    })
    if (!by) continue
    const e = vehicleOf(by).sensor.error
    const blur = { rangeSigmaM: e.rangeSigmaM * GLIMPSE_ERROR, rangeShare: e.rangeShare * GLIMPSE_ERROR, bearingSigmaDeg: e.bearingSigmaDeg * GLIMPSE_ERROR }
    const cov = measured(metresBetween(by.lat, by.lon, c.lat, c.lon), bearingTo(by.lat, by.lon, c.lat, c.lon), blur)
    // Off by an error drawn from that: where the sensor thinks it is, not where it is.
    const l = cholesky(cov)
    const [u, v] = [normal(), normal()]
    count += 1
    next.push({
      id: `poi-${count}`,
      name: `POI-${String(count).padStart(3, '0')}`,
      lat: c.lat + (l.a * u) / M_PER_DEG,
      lon: c.lon + (l.b * u + l.d * v) / (M_PER_DEG * Math.cos((c.lat * Math.PI) / 180)),
      uncertainty: ellipseOf(cov),
      uncertaintyAt: time,
      note: `Edge of ${by.callsign}'s view`,
      state: 'open',
      markedBy: by.callsign,
      at: time,
      kept: false,
      contactId: c.id,
    })
  }
  return { points: next, pointsOpened: count }
}
