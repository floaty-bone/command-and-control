import type { Disposition } from './disposition'
import type { Fitted } from './identity'
import { advance, bearingTo, KNOT_MS, metresBetween } from './geo'

/** What a contact physically is — Lattice's `ontology.platformType`, limited to what's out here. */
export type Platform = 'person' | 'animal' | 'car' | 'vehicle' | 'uav' | 'aircraft'

export const PLATFORM_LABEL: Record<Platform, string> = {
  person: 'Person',
  animal: 'Animal',
  car: 'Car',
  vehicle: 'Vehicle',
  uav: 'UAV',
  aircraft: 'Aircraft',
}

/** Airborne contacts fly at their own altitude; everything else rides the terrain. */
export const isAirborne = (p: Platform) => p === 'uav' || p === 'aircraft'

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
  /** A radio it keys on and off, heard by RF receivers as a signal. */
  emitter?: Emitter
  /** Nothing the cameras pick out: only heard, never a track. */
  hidden?: boolean
  /** The transponder it carries, for one that carries one: what it answers an interrogator. */
  transponder?: Fitted
}

/** A transmitter: its frequency and power, keyed on for `onS` and off for `offS` in turn, starting `phaseS` in. */
export interface Emitter {
  freqMHz: number
  powerDbm: number
  onS: number
  offS: number
  phaseS?: number
}

/** Whether an emitter is transmitting at `time`. */
export const keyed = (e: Emitter, time: number) => e.offS <= 0 || (time + (e.phaseS ?? 0)) % (e.onS + e.offS) < e.onS

/** Roughly the valley floor round Imlil, where these routes run. */
const GROUND_ALT_M = 3300

const contact = (
  id: string,
  platform: Platform,
  truth: Disposition,
  speed: number,
  route: Waypoint[],
  alt = GROUND_ALT_M,
  more: Pick<Contact, 'emitter' | 'hidden' | 'transponder'> = {},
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
  ...more,
})

/** A rough circle of waypoints, for a contact that orbits. */
const ring = (lat: number, lon: number, radiusM: number, points: number): Waypoint[] =>
  Array.from({ length: points }, (_, i) => advance(lat, lon, (i * 360) / points, radiusM))

// Routes are laid around the fleet's start, near Imlil, so contacts drift in and out of the
// assets' sensor ranges. Each passes close to DELTA-4, the one asset that stands still, so
// there is always something to pick up even after the moving assets have wandered off.
export const INITIAL_CONTACTS: Contact[] = [
  contact(
    'c1',
    'vehicle',
    'hostile',
    18,
    [
      { lat: 31.062, lon: -7.93 },
      { lat: 31.056, lon: -7.918 },
      { lat: 31.045, lon: -7.915 },
      { lat: 31.04, lon: -7.93 },
    ],
    GROUND_ALT_M,
    { emitter: { freqMHz: 433.9, powerDbm: 37, onS: 20, offS: 40 } },
  ),
  // Its control link is always on.
  contact('c3', 'uav', 'hostile', 45, ring(31.052, -7.914, 2000, 10), 4300, { emitter: { freqMHz: 2437, powerDbm: 20, onS: 1, offS: 0 } }),
  contact('c5', 'car', 'suspicious', 6, ring(31.0545, -7.9175, 250, 6)),
  // Heard, never seen: a transmitter hidden in the hills to the west, and someone on foot with a radio.
  contact('c6', 'vehicle', 'hostile', 0, [{ lat: 31.058, lon: -7.944 }, { lat: 31.058, lon: -7.944 }], 3700, {
    hidden: true,
    emitter: { freqMHz: 868.3, powerDbm: 30, onS: 10, offS: 50, phaseS: 25 },
  }),
  contact('c7', 'person', 'suspicious', 2, [{ lat: 31.036, lon: -7.902 }, { lat: 31.039, lon: -7.896 }], 3100, {
    hidden: true,
    emitter: { freqMHz: 446.1, powerDbm: 27, onS: 30, offS: 90, phaseS: 60 },
  }),
  // Passing through on long air routes, in and out of reach (IDENTITY_PLAN step 2), so IFF has something to answer.
  // A coalition UAV: truly friendly but not in our picture, answering Mode 5 and Mode 3/A.
  contact('c8', 'uav', 'friendly', 80, [{ lat: 31.095, lon: -7.87 }, { lat: 31.005, lon: -7.96 }], 5200, {
    transponder: { mode3: 4610, mode5: 1207 },
  }),
  // A civil light aircraft crossing west to east and back: Mode 3/A 7000, a Mode S address in Morocco's block and an
  // ADS-B flight id. Partway through it squawks 7700 for two minutes.
  contact('c9', 'aircraft', 'neutral', 110, [{ lat: 31.048, lon: -7.8 }, { lat: 31.052, lon: -8.03 }], 5600, {
    transponder: { mode3: 7000, modeS: { address: 0x0201a3, flightId: 'CNTKA' }, squawks: [{ code: 7700, fromS: 540, toS: 660 }] },
  }),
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
