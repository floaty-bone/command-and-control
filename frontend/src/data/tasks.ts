import { evaluate, type Alert } from './alerts'
import { CRUISE_KNOTS, stepAssets, type Asset } from './assets'
import { stepContacts, type Contact } from './contacts'
import { bearingTo, metresBetween } from './geo'
import { sense, type Track } from './tracks'
import type { Zone } from './zones'

/**
 * Lattice models a task as an order with an explicit acknowledgement handshake, so the operator
 * can see an agent receive an order and agree to it before it starts moving — rather than issuing
 * an order into silence and inferring from the map whether it landed. These are the stages of
 * that handshake an operator actually reads; "wilco" is the agent answering "will comply".
 */
export type TaskStatus = 'created' | 'sent' | 'wilco' | 'executing' | 'complete'

export const TASK_STATUS_LABEL: Record<TaskStatus, string> = {
  created: 'Created',
  sent: 'Sent',
  wilco: 'Wilco',
  executing: 'Executing',
  complete: 'Complete',
}

/** Each handshake stage holds for one tick, so the sequence reads as a sequence rather than a flash. */
const NEXT: Partial<Record<TaskStatus, TaskStatus>> = {
  created: 'sent',
  sent: 'wilco',
  wilco: 'executing',
}

export interface Task {
  id: string
  /** TASK-001 and so on: what the operator calls it. */
  name: string
  /** Callsign of the assignee, denormalised so a task reads on its own. */
  assetId: string
  lat: number
  lon: number
  status: TaskStatus
  /** Metres from the assignee to the objective, refreshed each tick while executing. */
  remainingM: number
}

export interface World {
  /** Simulation clock, in seconds since start. */
  time: number
  assets: Asset[]
  tasks: Task[]
  /** Orders issued so far, so task numbers keep counting up as superseded ones drop out. */
  issued: number
  /** Ground truth: everything else out there. The operator never sees this, only the tracks. */
  contacts: Contact[]
  /** What the fleet's sensors have picked up of the contacts. */
  tracks: Track[]
  /** Tracks opened so far, for TRK-001 numbering, on the same pattern as `issued`. */
  tracksOpened: number
  /** Operator-drawn areas: keep-in, keep-out, watch and loiter. */
  zones: Zone[]
  /** Zone rules being broken now, then recently cleared ones. */
  alerts: Alert[]
  /** Alerts raised so far, for unique ids, on the same pattern as `issued`. */
  alertsRaised: number
}

export const isActive = (t: Task) => t.status !== 'complete'

/** Close enough to count as arrived — about one map pixel at the overview camera height. */
const ARRIVAL_M = 200


/**
 * Orders `assetId` to an objective, replacing whatever it was doing. One active task per asset:
 * a queue would mean the operator has to reason about ordering to know where a vehicle is headed,
 * and the map can only ever show it going one place at a time anyway.
 *
 * The task number comes off the world rather than a module counter so this stays a pure function
 * of its argument — React calls a state updater more than once, and a counter outside would skip
 * a number every time it did.
 */
export function assignTask(world: World, assetId: string, lat: number, lon: number): World {
  const issued = world.issued + 1
  const asset = world.assets.find((a) => a.id === assetId)
  const task: Task = {
    id: `task-${issued}`,
    name: `TASK-${String(issued).padStart(3, '0')}`,
    assetId,
    lat,
    lon,
    status: 'created',
    // Known from the moment the order is given, so the distance never reads as zero while the
    // handshake runs and the asset has not started moving.
    remainingM: asset ? metresBetween(asset.lat, asset.lon, lat, lon) : 0,
  }
  // Completed tasks stay as history; the superseded one drops out, since two live orders for one
  // asset is exactly the ambiguity this avoids.
  const kept = world.tasks.filter((t) => t.assetId !== assetId || !isActive(t))
  return { ...world, tasks: [...kept, task], issued }
}

/** The active task for an asset, if it has one. */
export const taskFor = (tasks: Task[], assetId: string | null) =>
  tasks.find((t) => t.assetId === assetId && isActive(t)) ?? null

/**
 * Advances tasks and then the fleet, in that order and in one step: an executing task steers its
 * assignee, so the heading has to be set before the asset moves along it, or every vehicle would
 * track one tick behind its order.
 */
export function stepWorld(world: World, dt: number): World {
  const { assets, tasks } = world
  const byId = new Map(assets.map((a) => [a.id, a]))
  const steering = new Map<string, number>()
  const arrived = new Set<string>()

  const stepped = tasks.map((task): Task => {
    if (task.status === 'complete') return task
    const asset = byId.get(task.assetId)
    if (!asset) return task
    const remainingM = metresBetween(asset.lat, asset.lon, task.lat, task.lon)
    // The handshake stages keep the distance current without steering anything: the agent has the
    // order but has not started on it.
    const handshake = NEXT[task.status]
    if (handshake) return { ...task, status: handshake, remainingM }
    if (remainingM <= ARRIVAL_M) {
      arrived.add(asset.id)
      return { ...task, status: 'complete', remainingM: 0 }
    }
    steering.set(asset.id, bearingTo(asset.lat, asset.lon, task.lat, task.lon))
    return { ...task, remainingM }
  })

  const ordered = assets.map((asset): Asset => {
    if (arrived.has(asset.id)) {
      return { ...asset, speed: 0, status: 'idle', task: 'Holding at objective' }
    }
    const heading = steering.get(asset.id)
    if (heading === undefined) return asset
    return {
      ...asset,
      heading,
      // A standing asset has to be given a speed to go anywhere.
      speed: asset.speed || CRUISE_KNOTS[asset.kind],
      status: 'active',
      task: 'En route to objective',
    }
  })

  // Everything moves first, then the sensors look: a track reports where a contact is now, from
  // where the asset holding it is now.
  const time = world.time + dt
  const moved = stepAssets(ordered, dt)
  const contacts = stepContacts(world.contacts, dt)
  const sensed = sense(world.tracks, world.tracksOpened, contacts, moved, time)
  // Then the rules, against where everything is after this tick's move and sweep.
  const alerted = evaluate(world.alerts, world.alertsRaised, world.zones, moved, sensed.tracks, time)
  return { ...world, time, assets: moved, tasks: stepped, contacts, ...sensed, ...alerted }
}

/**
 * Replaces the zones and re-runs the alert rules at once, rather than waiting for the next tick:
 * re-typing or deleting a zone should change its alerts the moment the operator does it.
 */
export function withZones(world: World, zones: Zone[]): World {
  const alerted = evaluate(world.alerts, world.alertsRaised, zones, world.assets, world.tracks, world.time)
  return { ...world, zones, ...alerted }
}
