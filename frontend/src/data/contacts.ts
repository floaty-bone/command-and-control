import type { Disposition } from './disposition'
import { advance, bearingTo, KNOT_MS, metresBetween } from './geo'

/** What a contact physically is — Lattice's `ontology.platformType`, limited to what's out here. */
export type Platform = 'person' | 'animal' | 'car' | 'vehicle' | 'uav'

export const PLATFORM_LABEL: Record<Platform, string> = {
  person: 'Person',
  animal: 'Animal',
  car: 'Car',
  vehicle: 'Vehicle',
  uav: 'UAV',
}

/** Airborne contacts fly at their own altitude; everything else rides the terrain. */
export const isAirborne = (p: Platform) => p === 'uav'

interface Waypoint {
  lat: number
  lon: number
}

/**
 * Something real moving through the area, which the fleet may or may not be able to see. This is
 * ground truth for the simulation: the operator only ever learns about a contact through a track,
 * and never learns its true disposition from sensing alone.
 */
export interface Contact {
  id: string
  platform: Platform
  /** Who it really belongs to. Hidden from the operator. */
  truth: Disposition
  lat: number
  lon: number
  /** Metres above the ellipsoid. Ground contacts ride the terrain once it has streamed in; until
   * then the map draws them at this, so it is set to roughly the local ground height. */
  alt: number
  heading: number
  speed: number // knots
  /** A closed loop the contact drives round forever. */
  route: Waypoint[]
  /** Index into `route` of the waypoint it is heading for. */
  leg: number
}

/** Roughly the valley floor round Imlil, where these routes run. */
const GROUND_ALT_M = 3300

const contact = (
  id: string,
  platform: Platform,
  truth: Disposition,
  speed: number,
  route: Waypoint[],
  alt = GROUND_ALT_M,
): Contact => ({
  id,
  platform,
  truth,
  ...route[0],
  alt,
  heading: bearingTo(route[0].lat, route[0].lon, route[1].lat, route[1].lon),
  speed,
  route,
  leg: 1,
})

/** A rough circle of waypoints, for a contact that orbits. */
const ring = (lat: number, lon: number, radiusM: number, points: number): Waypoint[] =>
  Array.from({ length: points }, (_, i) => advance(lat, lon, (i * 360) / points, radiusM))

// Routes are laid around the fleet's start, near Imlil, so contacts drift in and out of the
// assets' sensor ranges. Each passes close to DELTA-4, the one asset that stands still, so
// there is always something to pick up even after the moving assets have wandered off.
export const INITIAL_CONTACTS: Contact[] = [
  contact('c1', 'vehicle', 'hostile', 18, [
    { lat: 31.062, lon: -7.93 },
    { lat: 31.056, lon: -7.918 },
    { lat: 31.045, lon: -7.915 },
    { lat: 31.04, lon: -7.93 },
  ]),
  contact('c2', 'person', 'neutral', 2, [
    { lat: 31.0585, lon: -7.912 },
    { lat: 31.0615, lon: -7.904 },
  ]),
  contact('c3', 'uav', 'hostile', 45, ring(31.052, -7.914, 2000, 10), 4300),
  contact('c4', 'animal', 'neutral', 1.5, [
    { lat: 31.044, lon: -7.926 },
    { lat: 31.048, lon: -7.92 },
  ]),
  contact('c5', 'car', 'suspicious', 6, ring(31.0545, -7.9175, 250, 6)),
]

/** Moves each contact `dt` seconds along its route, turning at each waypoint. */
export function stepContacts(contacts: Contact[], dt: number): Contact[] {
  return contacts.map((c) => {
    let { lat, lon, leg, heading } = c
    let travel = c.speed * KNOT_MS * dt
    // Loop rather than step once, so a fast contact that passes a waypoint mid-tick carries the
    // rest of its distance onto the next leg instead of stalling on the corner.
    while (travel > 0) {
      const target = c.route[leg]
      const remaining = metresBetween(lat, lon, target.lat, target.lon)
      heading = bearingTo(lat, lon, target.lat, target.lon)
      if (remaining > travel) {
        ;({ lat, lon } = advance(lat, lon, heading, travel))
        break
      }
      ;({ lat, lon } = target)
      travel -= remaining
      leg = (leg + 1) % c.route.length
    }
    return { ...c, lat, lon, heading, leg }
  })
}
