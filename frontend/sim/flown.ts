import type { MessageInitShape } from '@bufbuild/protobuf'
import type { SendSetpointSchema } from '../src/gen/c2/v1alpha/api_pb'
import { SetpointMode, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Asset } from '../src/data/assets'
import { advance, KNOT_MS, metresBetween } from '../src/data/geo'
import { destination, isActive, type World } from '../src/data/tasks'
import { entityToAsset } from '../src/proto/convert'
import { hae } from '../src/data/geoid'

/**
 * Planning for an asset its node flies through a flight controller (HARDWARE_PLAN.md step 5). The simulation
 * still decides where such an asset should go — the same heading and speed its tasks give any other asset — but
 * doesn't move it. Instead it sends the flight controller a setpoint a few seconds ahead along that heading, from
 * where the flight controller says the vehicle is, and takes the vehicle's position, speed and battery back from
 * what the node reports.
 */

/** Never asked of a flight controller: the vehicle's own envelope is 20 m/s, and this leaves it headroom. */
const MAX_SPEED_MS = 15
/** How far ahead the setpoint sits: far enough that the MPC flies through it rather than braking for it. */
const LOOKAHEAD_S = 5
/** A setpoint stands this long; a planner that stops sending leaves the vehicle holding where it is. */
const VALID_MS = 1500

/** What the node reports of a flown asset. */
export interface Flown {
  lat: number
  lon: number
  alt: number
  heading: number
  speed: number // knots
  battery: number
  /** Flying a contingency: it takes no setpoints until an operator resumes. */
  contingency: boolean
  connected: boolean
}

/** A flown asset's report, or null if the entity isn't flown by a flight controller. */
export function flownOf(e: Entity): Flown | null {
  if (!e.autopilot) return null
  const a = entityToAsset(e)
  return {
    lat: a.lat,
    lon: a.lon,
    alt: a.alt,
    heading: a.heading,
    speed: a.speed,
    battery: a.battery,
    contingency: a.autopilot?.contingency != null,
    connected: e.autopilot.connected,
  }
}

/** The world with each flown asset where its flight controller says it is, not where the simulation moved it. */
export function withFlown(world: World, flown: Map<string, Flown>): World {
  if (flown.size === 0) return world
  const assets = world.assets.map((a): Asset => {
    const f = flown.get(a.id)
    // Its heading and speed stay the planner's: they are what it was ordered, and what the next setpoint follows.
    return f ? { ...a, lat: f.lat, lon: f.lon, alt: f.alt, battery: f.battery } : a
  })
  return { ...world, assets }
}

/** The setpoint for a flown asset now, from where it is towards what its task wants; null if it gets none. */
export function setpointFor(
  world: World,
  id: string,
  at: Flown,
  cruiseAlt: number,
): MessageInitShape<typeof SendSetpointSchema> | null {
  const asset = world.assets.find((a) => a.id === id)
  if (!asset || at.contingency || !at.connected) return null
  // The setpoint's height above the ellipsoid, as a position's is; the cruise is above sea level.
  const position = (lat: number, lon: number) => ({ latDeg: lat, lonDeg: lon, altHaeM: hae(lat, lon, cruiseAlt) })
  if (asset.speed === 0) {
    return { entityId: id, mode: SetpointMode.HOLD, speedLimitMps: MAX_SPEED_MS, validForMs: VALID_MS }
  }
  const speed = Math.min(asset.speed * KNOT_MS, MAX_SPEED_MS)
  let target = advance(at.lat, at.lon, asset.heading, speed * LOOKAHEAD_S)
  // Going straight to a point: stop at it rather than fly through it.
  const task = world.tasks.find((t) => t.assetId === id && isActive(t) && t.status === 'executing')
  const to =
    task?.spec.type === 'moveTo' || task?.spec.type === 'returnToBase'
      ? destination(task.spec, world.tracks)
      : task?.spec.type === 'search'
        ? (task.route?.[task.routeIndex ?? 0] ?? null)
        : null
  if (to && metresBetween(at.lat, at.lon, to.lat, to.lon) <= speed * LOOKAHEAD_S) target = to
  return {
    entityId: id,
    mode: SetpointMode.POSITION,
    position: position(target.lat, target.lon),
    headingDeg: asset.heading,
    speedLimitMps: speed,
    validForMs: VALID_MS,
  }
}
