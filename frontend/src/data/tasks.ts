import { localTimes } from './when'
import { evaluate, type Alert } from './alerts'
import { CONTINGENCY_ACTIVITY, isSilent, LOW_BATTERY, POWER_LABEL, stepAssets, type Asset } from './assets'
import { vehicleOf } from '../vehicles'
import { INITIAL_ASSETS } from '../vehicles/fleet'
import { INITIAL_CONTACTS, stepContacts, type Contact } from './contacts'
import { bearingTo, KNOT_MS, M_PER_DEG, metresBetween, orbitHeading } from './geo'
import { sense, type Track } from './tracks'
import { contains, outline, zoneCenter, type LatLon, type Zone } from './zones'

/**
 * What an order asks for — Lattice's typed task `specification`, as a tagged union rather than a
 * protobuf `Any`. Each type carries exactly the target it needs, which is what the New Task menu
 * asks the operator for (see TASK_DEFS).
 */
export type TaskSpec =
  | { type: 'moveTo'; point: LatLon }
  | { type: 'hold' }
  | { type: 'returnToBase' }
  // A team member's share keeps its place on the ring: `phaseDeg` round it each `lapS` seconds.
  | { type: 'orbit'; center: LatLon; radiusM: number; phaseDeg?: number; lapS?: number }
  | { type: 'investigate'; trackId: string; trackName: string }
  | { type: 'engage'; trackId: string; trackName: string }
  // A team member's share sweeps strip `lane` (0 at the south) of `lanes` equal ones.
  | { type: 'search'; zoneId: string; zoneName: string; lane?: number; lanes?: number }

export type TaskType = TaskSpec['type']

/**
 * The task definitions: Lattice's schema registry in miniature. `target` is the one thing an order
 * of this type needs from the operator; `continuous` orders run until stopped rather than ending by
 * themselves. Which assets take each is their vehicle type's (`VehicleType.orders`).
 */
export const TASK_DEFS: Record<
  TaskType,
  { label: string; activity: string; target: 'point' | 'track' | 'zone' | null; ask?: string; continuous: boolean }
> = {
  // `ask` finishes the map hint "Click where <callsign> …" for an order that needs a point.
  moveTo: { label: 'Move to', activity: 'En route', target: 'point', ask: 'should go', continuous: false },
  // Standing still: a ground vehicle, or an aircraft that can hover.
  hold: { label: 'Hold', activity: 'Holding', target: null, continuous: true },
  orbit: { label: 'Orbit', activity: 'Orbiting', target: 'point', ask: 'should orbit', continuous: true },
  investigate: { label: 'Investigate', activity: 'Investigating', target: 'track', continuous: true },
  search: { label: 'Search', activity: 'Searching', target: 'zone', continuous: false },
  // Closer in than Investigate, and only against something that isn't ours (the node's `capable::why_not`).
  engage: { label: 'Engage', activity: 'Engaging', target: 'track', continuous: true },
  returnToBase: { label: 'Return to base', activity: 'Returning to base', target: null, continuous: false },
}

const TASK_TYPES = Object.keys(TASK_DEFS) as TaskType[]

/** The asset's task catalog — Lattice's `taskCatalog`: the only orders it can be given. */
export const catalogFor = (asset: Asset) => (asset.source ? [] : TASK_TYPES.filter((t) => vehicleOf(asset).orders.includes(t)))

/** How wide an ordered orbit is: its vehicle type's, with no form; the operator picks only where. */
export const orbitRadiusOf = (asset: Asset) => vehicleOf(asset).orbitRadiusM ?? 800

/**
 * A lawnmower pattern over a zone: east-west legs `spacingM` apart, each clipped to where the zone
 * is, alternating direction so the aircraft sweeps back and forth with no empty transits. Rows are
 * centred in their strip, so the first and last sit half a spacing in from the zone's edge.
 */
export function searchRoute(zone: Zone, spacingM: number, lane = 0, lanes = 1): LatLon[] {
  const edge = outline(zone, 200)
  const lats = edge.map((p) => p.lat)
  const lons = edge.map((p) => p.lon)
  // One strip of the zone for a team member's share: equal bands, south to north.
  const n = Math.max(1, lanes)
  const band = (Math.max(...lats) - Math.min(...lats)) / n
  const south = Math.min(...lats) + band * lane
  const north = south + band
  const [west, east] = [Math.min(...lons), Math.max(...lons)]
  const mid = (south + north) / 2
  const dLon = 40 / (M_PER_DEG * Math.cos((mid * Math.PI) / 180))
  const route: LatLon[] = []
  let eastward = true
  for (let lat = south + spacingM / 2 / M_PER_DEG; lat < north; lat += spacingM / M_PER_DEG) {
    let first: number | null = null
    let last: number | null = null
    for (let lon = west; lon <= east; lon += dLon) {
      if (!contains(zone, lat, lon)) continue
      first ??= lon
      last = lon
    }
    if (first === null || last === null) continue
    const [a, b] = [{ lat, lon: first }, { lat, lon: last }]
    route.push(...(eastward ? [a, b] : [b, a]))
    eastward = !eastward
  }
  // A zone too small for a single row still gets looked at.
  return route.length ? route : [zoneCenter(zone)]
}

const routeLength = (from: LatLon, route: LatLon[]) => {
  let m = 0
  let at = from
  for (const p of route) {
    m += metresBetween(at.lat, at.lon, p.lat, p.lon)
    at = p
  }
  return m
}

/** How close a ground vehicle closes on a track it investigates, inside its sensor range so it keeps it. */
const STANDOFF_M = 250

/** Why an asset won't take this order, or null if it will. Judged by the asset, not the planner. */
export function refusal(asset: Asset, spec: TaskSpec): string | null {
  // An asset out of contact isn't refused here: its node holds the order until it is heard again.
  if (asset.battery < LOW_BATTERY && spec.type !== 'returnToBase') {
    return `${POWER_LABEL[asset.power]} ${Math.round(asset.battery)}%: returning to base only`
  }
  return null
}

/** What an order's state reads as: "Pending" while it waits to reach the asset, "Cancelling" while a stop awaits its answer. */
export const statusLabel = (t: Task) =>
  t.pending ? 'Pending' : t.cancelRequested && isActive(t) ? 'Cancelling' : TASK_STATUS_LABEL[t.status]

/** Where the fleet returns to: one shared point inside AO, near the bottom of the valley. */
export const BASE: LatLon = { lat: 31.04, lon: -7.93 }

/**
 * Lattice models a task as an order with an explicit acknowledgement handshake, so the operator
 * can see an agent receive an order and agree to it before it starts moving — rather than issuing
 * an order into silence and inferring from the map whether it landed. These are the stages of
 * that handshake an operator actually reads; "wilco" is the agent answering "will comply". An order
 * ends complete, or replaced when a newer one for the same asset supersedes it.
 */
export type TaskStatus = 'scheduled' | 'created' | 'sent' | 'wilco' | 'executing' | 'complete' | 'failed' | 'rejected' | 'cancelled' | 'replaced'

export const TASK_STATUS_LABEL: Record<TaskStatus, string> = {
  scheduled: 'Scheduled',
  created: 'Created',
  sent: 'Sent',
  wilco: 'Wilco',
  executing: 'Executing',
  complete: 'Complete',
  failed: 'Failed',
  rejected: 'Rejected',
  cancelled: 'Cancelled',
  replaced: 'Replaced',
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
  spec: TaskSpec
  status: TaskStatus
  /** Metres from the assignee to where it's going, refreshed each tick; null for an order with no destination. */
  remainingM: number | null
  /** Why it ended unsuccessfully: Lattice's `TaskError`. Set on a failed task. */
  error?: { code: 'failed' | 'rejected' | 'cancelled'; message: string }
  /** The operator has asked it to stop and the asset has not answered yet. */
  cancelRequested?: boolean
  /** Something the operator should know about a live order, such as a refused cancel. */
  note?: string
  /** Waiting to reach the asset, which is out of contact or whose node is out of reach. */
  pending?: boolean
  /** Who gave it, as "<node>/<client>"; see `whoOf`. */
  by?: string
  /** What happened to it and who did it, oldest first, as the node that owns it recorded it. */
  history?: TaskLogEntry[]
  /** A search's legs, in order, and which one the asset is flying to. */
  route?: LatLon[]
  routeIndex?: number
  /** How far through a search it is, 0 to 1. */
  progress?: number
  /** Total metres of the search, from where the asset started, for working out progress. */
  routeLengthM?: number
  /** For a member's share of an order to a team: that order's id, and the team. */
  parentId?: string
  teamId?: string
  /** An order for later: when it starts, in seconds on the node's clock. It waits as Scheduled until then. */
  startAt?: number
  /** When it ends if it hasn't by itself. */
  endAt?: number
}

/** One entry in an order's history. */
export interface TaskLogEntry {
  kind: 'created' | 'held' | 'delivered' | 'status' | 'cancelRequested' | 'rescheduled'
  /** "<node>/<client>" for an operator or agent, a node id for a node acting itself. */
  by: string
  /** Simulation seconds. */
  at: number
  /** The status it moved to, for a status entry. */
  status?: TaskStatus
  /** Why: a refusal's or failure's reason, or what replaced it. */
  detail?: string
}

/** Who someone is, for people: a TAK user by the name after the colon, a rule as Rule, anyone else by their node. */
export const whoOf = (by: string | undefined) =>
  !by ? '—' : by.includes('/rule:') ? 'Rule' : by.includes(' for ') ? 'Agent' : by.split(':')[1] || by.split('/')[0]

/**
 * Who someone is, in full, for an order's history: "ops-1 · browser", "ops-1 · agent for browser",
 * "rule NO-GO", "VIPER" for a TAK user, or a node acting itself by its id. `ruleZone` names a rule by its zone.
 */
export function whoFull(by: string | undefined, ruleZone: (ruleId: string) => string | undefined = () => undefined): string {
  if (!by) return '—'
  const rule = by.match(/\/rule:(.+)$/)
  if (rule) return `rule ${ruleZone(rule[1]) ?? rule[1]}`
  const agent = by.match(/^([^/]+)\/[^ ]+ for (?:[^/]+\/)?(.+)$/)
  if (agent) return `${agent[1]} · agent for ${agent[2]}`
  const [node, client] = by.split('/')
  if (client?.includes(':')) return client.split(':')[1]
  return client ? `${node} · ${client}` : node
}

/** What happened, in a word or two, for an order's history: "Given", "Delivered", "Executing", "Stop asked", "Moved". */
export function logWhat(e: TaskLogEntry): string {
  if (e.kind === 'created') return 'Given'
  if (e.kind === 'held') return 'Held'
  if (e.kind === 'delivered') return 'Delivered'
  if (e.kind === 'cancelRequested') return 'Stop asked'
  if (e.kind === 'rescheduled') return 'Moved'
  // How it ended badly says it all: "Cancelled before it started", "Refused: link down".
  if (endedBadly(e) && e.detail) return e.detail
  return TASK_STATUS_LABEL[e.status ?? 'created']
}

/** The rest of an entry, if it says more: why, what replaced it, from when to when. */
export function logDetail(e: TaskLogEntry): string {
  if (e.kind === 'held') return 'its node out of reach'
  if (endedBadly(e)) return ''
  return localTimes(e.detail ?? '')
}

const endedBadly = (e: TaskLogEntry) => e.status === 'failed' || e.status === 'rejected' || e.status === 'cancelled'

/** What a history entry says happened, in a few words: "Given", "Executing", "Stop asked". */
export function logText(e: TaskLogEntry): string {
  if (e.kind === 'created') return 'Given'
  if (e.kind === 'held') return 'Held: its node out of reach'
  if (e.kind === 'delivered') return 'Delivered'
  if (e.kind === 'cancelRequested') return 'Stop asked'
  // Its times, written in UTC by the node, read in the display's zone.
  if (e.kind === 'rescheduled') return `Moved · ${localTimes(e.detail ?? '')}`
  const status = e.status ?? 'created'
  // An ended order's reason says more than "Failed"; a live one's note says why it carries on.
  if (e.detail && (status === 'failed' || status === 'rejected' || status === 'cancelled')) return e.detail
  return e.detail && status !== 'replaced' ? `${TASK_STATUS_LABEL[status]} · ${e.detail}` : TASK_STATUS_LABEL[status]
}

/** Whether an entry is someone deciding: given, held, stopped or overruled by an operator, as against the asset's own steps. */
export const isDecision = (e: TaskLogEntry) =>
  e.kind === 'created' || e.kind === 'held' || e.kind === 'cancelRequested' || e.kind === 'rescheduled' || e.status === 'replaced'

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

/**
 * Not started yet: waiting for its start time on the asset's node, or held by an operator's node for an
 * asset node out of reach while its start is still ahead. Either can be moved or stopped before it starts.
 */
export const isScheduled = (t: Task, now = Date.now() / 1000) => t.status === 'scheduled' || (!!t.pending && (t.startAt ?? 0) > now)

/** Time to go, as a countdown: "4:05", "1:02:30". */
export function countdown(s: number): string {
  const t = Math.max(0, Math.round(s))
  const [h, m, sec] = [Math.floor(t / 3600), Math.floor((t % 3600) / 60), t % 60]
  const pad = (n: number) => String(n).padStart(2, '0')
  return h ? `${h}:${pad(m)}:${pad(sec)}` : `${m}:${pad(sec)}`
}

/** Time to go, for a column: "4:05", "1:02:30", and past a day "2 d 3 h". */
export function leftText(s: number): string {
  if (s < 86400) return countdown(s)
  const h = Math.floor(s / 3600)
  return h % 24 ? `${Math.floor(h / 24)} d ${h % 24} h` : `${h / 24} d`
}

export const isActive = (t: Task) => t.status === 'created' || t.status === 'sent' || t.status === 'wilco' || t.status === 'executing'

/** Where an order sends its asset, or null if it doesn't send it anywhere (an orbit is a ring, not a place). */
export function destination(spec: TaskSpec, tracks: Track[] = []): LatLon | null {
  if (spec.type === 'moveTo') return spec.point
  // Aimed at a track since merged into another, it follows the merged track.
  if (spec.type === 'investigate' || spec.type === 'engage')
    return tracks.find((t) => t.id === spec.trackId || t.members?.some((m) => m.id === spec.trackId)) ?? null
  if (spec.type === 'returnToBase') return BASE
  return null
}

/** Close enough to count as arrived — about one map pixel at the overview camera height. */
const ARRIVAL_M = 200

/** How wide an untasked aircraft circles: tight enough to stay where it was left. */
const IDLE_ORBIT_M = 500

/**
 * Orders `assetId` to carry out `spec`, replacing whatever it was doing. One active task per asset:
 * a queue would mean the operator has to reason about ordering to know where a vehicle is headed,
 * and the map can only ever show it going one place at a time anyway.
 *
 * The task number comes off the world rather than a module counter so this stays a pure function
 * of its argument — React calls a state updater more than once, and a counter outside would skip
 * a number every time it did.
 */
export function assignTask(world: World, assetId: string, spec: TaskSpec): World {
  const issued = world.issued + 1
  const task: Task = {
    id: `task-${issued}`,
    name: `TASK-${String(issued).padStart(3, '0')}`,
    assetId,
    spec,
    status: 'created',
    remainingM: null,
  }
  return { ...adoptTask(world, task), issued }
}

/**
 * Takes an order that has already been named, such as one the node routed to this simulation, and
 * does what assigning does: refuses it if the asset can't, replaces the asset's live order, and
 * starts the handshake. `assignTask` numbers a task itself and comes through here.
 */
export function adoptTask(world: World, given: Task): World {
  const { assetId, spec } = given
  const asset = world.assets.find((a) => a.id === assetId)
  const to = destination(spec, world.tracks)
  const task: Task = {
    ...given,
    // Known from the moment the order is given, so the distance never reads as zero while the
    // handshake runs and the asset has not started moving.
    remainingM: asset && to ? metresBetween(asset.lat, asset.lon, to.lat, to.lon) : null,
  }
  if (asset && spec.type === 'search') {
    const zone = world.zones.find((z) => z.id === spec.zoneId)
    // Spaced by the asset's own sensor range, so a wide-looking asset makes fewer passes.
    task.route = zone ? searchRoute(zone, asset.sensorRange, spec.lane, spec.lanes) : []
    task.routeIndex = 0
    task.progress = 0
    task.routeLengthM = routeLength(asset, task.route)
    task.remainingM = task.routeLengthM
  }
  const why = asset && refusal(asset, spec)
  if (why) {
    // Refused: it never starts, and what the asset was already doing carries on.
    return {
      ...world,
      tasks: [...world.tasks, { ...task, status: 'rejected', remainingM: null, error: { code: 'rejected', message: why } }],
    }
  }
  // The order it supersedes stays in history as replaced, so the operator can see it was overruled
  // rather than finding it gone.
  const tasks = world.tasks.map((t): Task => (t.assetId === assetId && isActive(t) ? { ...t, status: 'replaced' } : t))
  return { ...world, tasks: [...tasks, task] }
}

/** Gives a task another id and name, as when the node names an order the simulation brought. */
export const renameTask = (world: World, oldId: string, newId: string, newName: string): World => ({
  ...world,
  tasks: world.tasks.map((t) => (t.id === oldId ? { ...t, id: newId, name: newName } : t)),
})

/**
 * The operator stops whatever `assetId` is doing. A continuous order has no end of its own, so
 * stopping it is the operator saying "done": it ends Complete (Lattice's CompleteRequest). A finite
 * one is cancelled: at once if it hasn't gone out yet, otherwise as a request the asset answers on
 * its next tick, accepting or refusing.
 */
export function stopTask(world: World, assetId: string): World {
  const task = world.tasks.find((t) => t.assetId === assetId && isActive(t))
  if (!task || task.cancelRequested) return world
  const next = (): Task => {
    if (TASK_DEFS[task.spec.type].continuous) return { ...task, status: 'complete', remainingM: task.remainingM }
    if (task.status === 'created') {
      return { ...task, status: 'cancelled', remainingM: null, error: { code: 'cancelled', message: 'Cancelled by operator' } }
    }
    return { ...task, cancelRequested: true, note: undefined }
  }
  const stopped = next()
  return { ...world, tasks: world.tasks.map((t) => (t.id === task.id ? stopped : t)) }
}

/** The most recent order for an asset that ended without succeeding, so its reason can be read. */
export const lastFailure = (tasks: Task[], assetId: string | null) =>
  [...tasks].reverse().find((t) => t.assetId === assetId && t.error) ?? null

/** The active task for an asset, if it has one. */
export const taskFor = (tasks: Task[], assetId: string | null) =>
  tasks.find((t) => t.assetId === assetId && isActive(t) && !isScheduled(t)) ?? null

/** What an order is aimed at, for reading in a panel: a place, "Base", or null for one with no target. */
export function targetLabel(spec: TaskSpec): string | null {
  if (spec.type === 'returnToBase') return 'Base'
  if (spec.type === 'search') return spec.zoneName
  if (spec.type === 'investigate' || spec.type === 'engage') return spec.trackName
  if (spec.type === 'orbit') return `${spec.center.lat.toFixed(4)}°, ${spec.center.lon.toFixed(4)}°`
  if (spec.type === 'moveTo') return `${spec.point.lat.toFixed(4)}°, ${spec.point.lon.toFixed(4)}°`
  return null
}

/** What an asset is doing, in a few words: its order's activity, or what it does without one. */
export function activity(asset: Asset, task: Task | null): string {
  // Its flight controller has taken over: that is what it is doing, whatever it was ordered.
  const contingency = asset.autopilot?.contingency
  if (contingency) return CONTINGENCY_ACTIVITY[contingency]
  // An order that hasn't reached it yet says nothing about what it is doing.
  if (task?.pending) return 'Order pending'
  if (task) return TASK_DEFS[task.spec.type].activity
  return asset.kind === 'air' ? 'Circling' : 'Standing by'
}

/**
 * Advances tasks and then the fleet, in that order and in one step: an executing task steers its
 * assignee, so the heading has to be set before the asset moves along it, or every vehicle would
 * track one tick behind its order.
 */
export function stepWorld(world: World, dt: number): World {
  const { assets, tasks } = world
  const time = world.time + dt
  const byId = new Map(assets.map((a) => [a.id, a]))
  // Assets sending nothing this tick. Everything downstream leaves them alone: their order does not
  // advance, they are not steered, they do not move, and their sensors report nothing — none of
  // which we would know about from the ground anyway.
  const silent = new Set(assets.filter((a) => isSilent(a.id, time)).map((a) => a.id))
  /** Heading for each asset an executing order is steering this tick, or null for one it holds still. */
  const steering = new Map<string, number | null>()
  /** Speed in knots for an asset keeping its place on a team's orbit; others fly at their own. */
  const pace = new Map<string, number>()

  const stepped = tasks.map((task): Task => {
    if (!isActive(task)) return task
    const asset = byId.get(task.assetId)
    if (!asset) return task
    // Out of contact: the order stays exactly as it was, including an unanswered stop. It is not
    // failed — as far as anyone knows the asset is still carrying it out.
    if (silent.has(asset.id)) return task
    if (task.cancelRequested) {
      // The asset's answer to a stop: a low battery has to be brought home, so it declines to
      // drop that order; anything else it accepts.
      if (asset.battery < LOW_BATTERY && task.spec.type === 'returnToBase') {
        return { ...task, cancelRequested: false, note: `Cancel refused: battery ${Math.round(asset.battery)}%, returning to base` }
      }
      return { ...task, status: 'cancelled', cancelRequested: false, error: { code: 'cancelled', message: 'Cancelled by operator' } }
    }
    const to = destination(task.spec, world.tracks)
    const remainingM = to ? metresBetween(asset.lat, asset.lon, to.lat, to.lon) : null
    // The handshake stages keep the distance current without steering anything: the agent has the
    // order but has not started on it.
    const handshake = NEXT[task.status]
    if (handshake) return { ...task, status: handshake, remainingM }
    if (task.spec.type === 'search') {
      const route = task.route ?? []
      let index = task.routeIndex ?? 0
      // Arriving at a leg's end turns it onto the next; the last one completes the search.
      if (route[index] && metresBetween(asset.lat, asset.lon, route[index].lat, route[index].lon) <= ARRIVAL_M) index += 1
      const next = route[index]
      if (!next) return { ...task, status: 'complete', routeIndex: index, remainingM: 0, progress: 1 }
      const remainingM = routeLength(asset, route.slice(index))
      steering.set(asset.id, bearingTo(asset.lat, asset.lon, next.lat, next.lon))
      const total = task.routeLengthM || remainingM || 1
      return { ...task, routeIndex: index, remainingM, progress: Math.max(0, Math.min(1, 1 - remainingM / total)) }
    }
    if (task.spec.type === 'investigate' || task.spec.type === 'engage') {
      // No destination means the track is gone: dropped for going unseen too long.
      if (!to || remainingM === null) {
        return { ...task, status: 'failed', remainingM: null, error: { code: 'failed', message: `Lost ${task.spec.trackName}` } }
      }
      // Aircraft circle it as it moves; vehicles close to stand-off and stop, keeping it in sensor.
      // Engaging stands in closer than investigating.
      const closer = task.spec.type === 'engage'
      if (asset.kind === 'air') steering.set(asset.id, orbitHeading(asset.lat, asset.lon, to, closer ? 400 : orbitRadiusOf(asset)))
      else steering.set(asset.id, remainingM > (closer ? 120 : STANDOFF_M) ? bearingTo(asset.lat, asset.lon, to.lat, to.lon) : null)
      return { ...task, remainingM }
    }
    if (task.spec.type === 'orbit') {
      // Flies the ring round its centre, closing on it from wherever it was and then holding it.
      const { center, radiusM, phaseDeg, lapS } = task.spec
      steering.set(asset.id, orbitHeading(asset.lat, asset.lon, center, radiusM))
      // A team's members keep evenly round the ring: each speeds up when behind its place, slows when ahead.
      if (lapS && metresBetween(asset.lat, asset.lon, center.lat, center.lon) < radiusM * 1.5) {
        const at = bearingTo(center.lat, center.lon, asset.lat, asset.lon)
        const place = ((phaseDeg ?? 0) + (360 * time) / lapS) % 360
        const behind = ((place - at + 540) % 360) - 180
        const lapKn = (2 * Math.PI * radiusM) / lapS / KNOT_MS
        pace.set(asset.id, lapKn * (1 + Math.max(-0.4, Math.min(0.4, behind / 60))))
      }
      return task
    }
    if (!to) {
      steering.set(asset.id, null)
      return task
    }
    if (remainingM !== null && remainingM <= ARRIVAL_M) return { ...task, status: 'complete', remainingM: 0 }
    steering.set(asset.id, bearingTo(asset.lat, asset.lon, to.lat, to.lon))
    return { ...task, remainingM }
  })

  const ordered = assets.map((asset): Asset => {
    if (silent.has(asset.id)) return asset
    const heading = steering.get(asset.id)
    if (heading === null) return { ...asset, speed: 0, status: 'active', anchor: undefined }
    if (heading !== undefined) {
      return {
        ...asset,
        heading,
        // A standing asset has to be given a speed to go anywhere.
        speed: pace.get(asset.id) ?? (asset.speed || vehicleOf(asset).cruiseKnots),
        status: 'active',
        anchor: undefined,
      }
    }
    // No order steering it: vehicles stop where they are, and aircraft circle where they were left.
    if (asset.kind !== 'air') return asset.speed === 0 && asset.status === 'idle' ? asset : { ...asset, speed: 0, status: 'idle' }
    const anchor = asset.anchor ?? { lat: asset.lat, lon: asset.lon }
    return {
      ...asset,
      anchor,
      heading: orbitHeading(asset.lat, asset.lon, anchor, IDLE_ORBIT_M),
      speed: asset.speed || vehicleOf(asset).cruiseKnots,
      status: 'idle',
    }
  })

  // Everything moves first, then the sensors look: a track reports where a contact is now, from
  // where the asset holding it is now. A sensor we aren't hearing from holds nothing — its last
  // report is already in the track, which now ages and goes stale like any other.
  const moved = stepAssets(ordered, dt, time)
  const contacts = stepContacts(world.contacts, dt)
  const sensed = sense(world.tracks, world.tracksOpened, contacts, moved.filter((a) => !silent.has(a.id)), time)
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

// The orders the fleet is already carrying out when the demo opens, so the picture starts as a
// picture of work rather than of vehicles wandering. Every destination is inside AO, and CHARLIE-3's
// route runs through NO-GO, so a keep-out Warning is raised and then clears in the first few minutes.
const OPENING_ORDERS: [string, TaskSpec][] = [
  ['a1', { type: 'moveTo', point: { lat: 31.058, lon: -7.918 } }],
  ['a2', { type: 'moveTo', point: { lat: 31.044, lon: -7.912 } }],
  ['g3', { type: 'moveTo', point: { lat: 31.049, lon: -7.892 } }],
  ['g4', { type: 'hold' }],
  ['g5', { type: 'returnToBase' }],
  ['g6', { type: 'moveTo', point: { lat: 31.045, lon: -7.925 } }],
]

/** The world as the demo opens: the seeded fleet and contacts, already under orders, with these zones. */
export function initialWorld(zones: Zone[]): World {
  const empty: World = {
    time: 0,
    assets: INITIAL_ASSETS,
    tasks: [],
    issued: 0,
    contacts: INITIAL_CONTACTS,
    tracks: [],
    tracksOpened: 0,
    zones,
    alerts: [],
    alertsRaised: 0,
  }
  const ordered = OPENING_ORDERS.reduce((w, [assetId, spec]) => assignTask(w, assetId, spec), empty)
  // Already acknowledged and under way: the handshake happened before the operator sat down.
  return { ...ordered, tasks: ordered.tasks.map((t) => ({ ...t, status: 'executing' })) }
}
