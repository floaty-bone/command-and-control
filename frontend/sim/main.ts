import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import type { Alert as PbAlert } from '../src/gen/c2/v1alpha/alert_pb'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus as PbTaskStatus, type Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { acknowledge } from '../src/data/alerts'
import { isSilent, type Asset, type Video } from '../src/data/assets'
import { sensorOf } from '../src/data/sensors'
import { classify } from '../src/data/tracks'
import {
  adoptTask,
  initialWorld,
  isActive,
  renameTask,
  stepWorld,
  stopTask,
  withZones,
  type Task,
  type World,
} from '../src/data/tasks'
import type { Zone } from '../src/data/zones'
import { NodeClient } from '../src/lib/nodeClient'
import { flownOf, setpointFor, withFlown, type Flown } from './flown'
import { overGround, readGround } from './terrain'
import { canCapture, capture } from './stills'
import type { Still, Track } from '../src/data/tracks'
import {
  alertToProto,
  assetToEntity,
  simulated,
  entityToTrack,
  entityToZone,
  epoch,
  protoToTask,
  setEpoch,
  signalToEntity,
  pointToEntity,
  entityToPoint,
  taskToProto,
  trackToEntity,
} from '../src/proto/convert'
import { simulateTelemetry, type Previous } from '../src/vehicles'
import { airframeOf, burnTableOf, setAirframe, setBurnTable } from '../src/vehicles/burn'
import { HOME, INITIAL_ASSETS } from '../src/vehicles/fleet'

/**
 * The simulation as a workload on a node: it publishes assets, tracks and alerts, carries out the
 * tasks the node routes to it, and reads zones, classifications, stops and acknowledgements back.
 * The browser never runs it; it only draws what the node holds.
 */

declare const process: { env: Record<string, string | undefined> }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7071/api'
/** The media server the cameras' video is played from (media/mediamtx.yml), as browsers reach it. */
const MEDIA_URL = process.env.C2_MEDIA_URL ?? 'http://localhost:8889'
/** What the owner key must stay across restarts: the node keys ownership on it. */
const NAME = 'sim'

// --- Ids that survive restarts ------------------------------------------------------------------
// Track and alert ids restart at trk-1 and alert-1 every run, and the node keeps corrections and
// alerts across its own restarts. A new trk-1 is a different contact and mustn't inherit the last
// run's classification, so each run publishes its own: `lc3x9-trk-1`. Display names don't change.

const run = Date.now().toString(36)
const wire = (id: string) => `${run}-${id}`
/** The simulation's id for a wire id, or null if it belongs to another run. */
const unwire = (id: string) => (id.startsWith(`${run}-`) ? id.slice(run.length + 1) : null)

/** The node numbers a registered task `<node>-task-N` and names it `TASK-NNN`; this mirrors it. */
const nodeName = (taskId: string) => `TASK-${(/(\d+)$/.exec(taskId)?.[1] ?? '0').padStart(3, '0')}`

// --- State --------------------------------------------------------------------------------------

setEpoch(Date.now())
let world: World = initialWorld([])
const zones = new Map<string, Zone>()
/** The status version of each task as the node last had it. */
const versions = new Map<string, number>()
/** JSON of each task, alert as last sent (or as the node last told us), so only changes go out. */
const sentTasks = new Map<string, string>()
const sentAlerts = new Map<string, string>()
let publishedTracks = new Set<string>()
let publishedAssets = new Set<string>()
let publishedSignals = new Set<string>()
let publishedPoints = new Set<string>()
/** Points marked by others (operators, TAK users), held only so orders can be aimed at them. */
const foreignPoints = new Set<string>()
/** Assets their node flies through a flight controller, as last reported: planned for here, not moved. */
const flown = new Map<string, Flown>()

const client = new NodeClient(URL, { role: ClientRole.WORKLOAD, name: NAME })

/**
 * The other asset nodes, by id: each publishes the assets whose home it is and carries out their orders. The demo's
 * (`npm run dev`) are asset-2 and asset-3; `C2_HOME_URLS` ("asset-2=ws://…,asset-3=ws://…") names others, and a test
 * mesh that sets only `C2_NODE_URL` has none, so every asset is published there.
 */
const HOME_URLS: Record<string, string> = Object.fromEntries(
  (process.env.C2_HOME_URLS ?? (process.env.C2_NODE_URL ? '' : 'asset-2=ws://localhost:7074/api,asset-3=ws://localhost:7075/api'))
    .split(',')
    .filter(Boolean)
    .map((kv) => kv.split('=') as [string, string]),
)
const homeClients = new Map(Object.entries(HOME_URLS).map(([node, url]) => [node, new NodeClient(url, { role: ClientRole.WORKLOAD, name: NAME })]))
/** The client for the node an asset is published from. */
const clientOf = (assetId: string) => homeClients.get(HOME[assetId] ?? '') ?? client

const fail = (what: string) => (e: unknown) => {
  const m = e instanceof Error ? e.message : String(e)
  // Expected after a reconnect, when everything is sent again: the node holds something newer, or
  // the task ended long ago.
  if (m.includes('older than what the node holds') || m.includes('already ended')) return
  console.warn(`sim: ${what} refused: ${m}`)
}

/** Whether a target is the simulation's own (a track it sensed, a point it glimpsed), so goes out under its run's id. */
const ownTarget = (id: string) => world.tracks.some((x) => x.id === id) || world.points.some((p) => p.id === id && !foreignPoints.has(p.id))

/** A task as the node sees it: the simulation's own tracks and points carry the run prefix; anyone else's don't. */
function onWire(t: Task): Task {
  const s = t.spec
  if ((s.type === 'investigate' || s.type === 'engage') && ownTarget(s.trackId)) return { ...t, spec: { ...s, trackId: wire(s.trackId) } }
  return t
}

function fromWire(t: Task): Task {
  const s = t.spec
  if (s.type === 'investigate' || s.type === 'engage') {
    return { ...t, spec: { ...s, trackId: unwire(s.trackId) ?? s.trackId } }
  }
  return t
}

// --- Inputs from the node -----------------------------------------------------------------------

client.onEntity = (type, e) => {
  const template = e.ontology?.template
  if (template === Template.ASSET) {
    const f = type === EventType.DELETED ? null : flownOf(e)
    if (f && world.assets.some((a) => a.id === e.entityId)) {
      if (!flown.has(e.entityId)) console.log(`sim: ${e.aliases?.name ?? e.entityId} is flown by a flight controller; planning for it`)
      flown.set(e.entityId, f)
    }
    return
  }
  if (template === Template.GEO) {
    if (type === EventType.DELETED) zones.delete(e.entityId)
    else zones.set(e.entityId, entityToZone(e))
    world = withZones(world, [...zones.values()])
    return
  }
  if (template === Template.POINT) {
    const own = unwire(e.entityId)
    if (type === EventType.DELETED) {
      if (own === null) world = { ...world, points: world.points.filter((p) => p.id !== e.entityId) }
      return
    }
    const p = entityToPoint(e)
    // One of ours: only what operators decided of it (dismissed, or a track made) comes back. Anyone else's (an
    // operator's mark, a TAK user's) is somewhere an order may send an asset.
    if (own !== null) {
      world = { ...world, points: world.points.map((x) => (x.id === own ? { ...x, state: p.state, trackId: p.trackId ?? x.trackId } : x)) }
    } else {
      foreignPoints.add(e.entityId)
      world = { ...world, points: [...world.points.filter((x) => x.id !== e.entityId), p] }
    }
    return
  }
  if (template === Template.TRACK && type !== EventType.DELETED) {
    const id = unwire(e.entityId)
    if (id === null) return
    // An operator's classification is the node's override layer. The sim keeps publishing what it
    // senses (unknown) and takes the operator's word for its own picture.
    if (!e.overrides?.overrides.some((o) => o.fieldPath === 'mil_view.disposition')) return
    const disposition = entityToTrack(e).disposition
    const held = world.tracks.find((t) => t.id === id)
    if (held && held.disposition !== disposition) world = { ...world, tracks: classify(world.tracks, id, disposition, world.time) }
  }
}

/** An order as one node told it: taken only from the asset's home, where it is the asset's own. */
const onTask = (from: NodeClient) => (type: EventType, pb: PbTask) => {
  if (type === EventType.PREEXISTING) return
  if (clientOf(pb.assigneeId) !== from) return
  // A job is for the asset's agent, which gives the orders the vehicle flies (NODE_AGENT_PLAN step 4).
  if (pb.spec?.spec.case === 'job') return
  const t = fromWire(protoToTask(pb))
  const held = world.tasks.find((x) => x.id === t.id)

  if (!held) {
    // A new order for one of ours, once it has reached the asset: at once if it was in contact,
    // or when the node delivers it after the asset is heard again.
    const ours = world.assets.some((a) => a.id === t.assetId)
    if (pb.status === PbTaskStatus.CREATED && !t.pending && ours) {
      world = adoptTask(world, t)
      versions.set(t.id, Number(pb.statusVersion))
      // The node's view of it is "created"; if the asset refused, that differs and goes out.
      const adopted = world.tasks.find((x) => x.id === t.id)
      if (adopted) sentTasks.set(t.id, JSON.stringify({ ...adopted, status: 'created', error: undefined, remainingM: adopted.remainingM }))
    }
    return
  }

  versions.set(t.id, Math.max(versions.get(t.id) ?? 0, Number(pb.statusVersion)))
  if (!isActive(held)) return
  if (!isActive(t)) {
    // Ended on the node's side: replaced by a newer order, or cancelled before it was sent.
    const ended: Task = { ...held, status: t.status, error: t.error, remainingM: null, cancelRequested: false }
    world = { ...world, tasks: world.tasks.map((x) => (x.id === t.id ? ended : x)) }
    sentTasks.set(t.id, JSON.stringify(ended))
    return
  }
  if (pb.cancelRequested && !held.cancelRequested) world = stopTask(world, held.assetId)
  // Its route changed in flight (ROUTE_PLANNING_PLAN step 6.1): re-planned by its node, or a proposal used. Flown from
  // the new route's first leg, which starts where the asset was.
  if (t.flight && t.flight.plannedAt !== held.flight?.plannedAt) {
    const flight = t.flight
    world = { ...world, tasks: world.tasks.map((x) => (x.id === t.id ? { ...x, flight, flightIndex: 1 } : x)) }
  }
}
client.onTask = onTask(client)
for (const [node, c] of homeClients) {
  c.onTask = onTask(c)
  c.onStatus = (up) => {
    console.log(up ? `sim: ${node} link up` : `sim: ${node} link down`)
    if (up) sentTasks.clear()
  }
}

/** Alerts that were active when this run started and belong to an earlier one. */
const orphaned: PbAlert[] = []
let starting = true

client.onAlert = (type, pb) => {
  if (type === EventType.PREEXISTING && starting && !pb.clearedTime && unwire(pb.alertId) === null) orphaned.push(pb)
  if (type === EventType.PREEXISTING || !pb.acknowledged) return
  const id = unwire(pb.alertId)
  if (id === null) return
  const held = world.alerts.find((a) => a.id === id)
  if (held && !held.acknowledged) world = { ...world, alerts: acknowledge(world.alerts, id) }
}

client.onStatus = (up) => {
  console.log(up ? 'sim: node link up' : 'sim: node link down')
  if (!up) return
  // Updates in flight when the link dropped may never have arrived, and were marked sent. Send
  // everything current again; `versions` stays, so resending at a higher version is accepted.
  sentTasks.clear()
  sentAlerts.clear()
}

// --- What each vehicle burns ---------------------------------------------------------------------

/**
 * How each airframe burns against its type's model, as its performance factor (ROUTE_PLANNING_PLAN step 2.3): no two
 * are alike, and finding out by how much is what its node's refit is for. `C2_SIM_AIRFRAMES` ("a1=1.4,h7=1") sets any.
 */
const AIRFRAMES: Record<string, number> = {
  a1: 1.05,
  a2: 0.97,
  h7: 1.04,
  q8: 1.03,
  ...Object.fromEntries(
    (process.env.C2_SIM_AIRFRAMES ?? '')
      .split(',')
      .filter(Boolean)
      .map((kv) => kv.split('='))
      .map(([id, f]) => [id, Number(f)]),
  ),
}
for (const [id, f] of Object.entries(AIRFRAMES)) if (Number.isFinite(f) && f > 0) setAirframe(id, f)

/** Each airframe's burn, from the node's model of its type with its own factor; asked again until every one has come. */
async function loadBurnTables() {
  const missing: string[] = []
  for (const a of INITIAL_ASSETS.filter((a) => a.type && a.type !== 'ground-robot' && !burnTableOf(a.id))) {
    try {
      const r = await client.query({ body: { case: 'burnTable', value: { vehicle: a.type, performanceFactor: airframeOf(a.id) } } })
      if (!r.burnTable) throw new Error('no table')
      setBurnTable(a.id, r.burnTable)
      console.log(`sim: ${a.callsign} burns by its node's ${a.type} model, factor ${airframeOf(a.id)}`)
    } catch (e) {
      missing.push(`${a.callsign} (${e instanceof Error ? e.message : e})`)
    }
  }
  if (missing.length) {
    console.warn(`sim: no burn table yet for ${missing.join(', ')}; burning at the flat rate, asking again in 10 s`)
    setTimeout(() => void loadBurnTables(), 10_000)
  }
}

// --- Startup ------------------------------------------------------------------------------------

async function start() {
  await client.connect()
  await loadBurnTables()
  // Simulation second 0 is now, not when the process started: waiting for the node (a cargo build
  // takes a minute) would otherwise leave the simulation that far behind the node's clock for good,
  // and every track would read as stale.
  setEpoch(Date.now() - world.time * 1000)
  console.log(`sim: connected to ${URL} as "${NAME}" (run ${run})`)
  // Tracks are subscribed to only to read operators' overrides back.
  // Assets only for those a flight controller flies: where they really are.
  await client.subscribe({ templates: [Template.GEO, Template.TRACK, Template.ASSET, Template.POINT], tasks: true, alerts: true })
  console.log(`sim: ${zones.size} zones from the node`)
  // Each other home is connected to as it comes; until then its assets wait, as a vehicle's node that is down.
  for (const [node, c] of homeClients) {
    c.connect()
      // Its orders only: an empty template list would bring every entity.
      .then(() => c.subscribe({ templates: [Template.ASSET], components: ['aliases'], tasks: true }))
      .then(() => console.log(`sim: publishing ${Object.keys(HOME).filter((id) => HOME[id] === node).join(', ')} from ${node}`))
      .catch((e) => console.warn(`sim: ${node}: ${e instanceof Error ? e.message : e}`))
  }

  // An alert from a run that died is active forever otherwise: nothing else would clear it.
  starting = false
  for (const a of orphaned) {
    const cleared = { ...a, clearedTime: timestampFromMs(Date.now()), detail: `${a.detail} (simulation restarted)` }
    client.request({ case: 'publishAlert', value: { alert: cleared } }).catch(fail(`clearing ${a.alertId}`))
  }
  if (orphaned.length) console.log(`sim: cleared ${orphaned.length} alert(s) from an earlier run`)

  // The opening orders were already under way. Registering them lets the node name them and keeps
  // its numbering continuous across restarts; they replace the last run's live orders.
  for (const task of [...world.tasks]) {
    const pb = taskToProto(onWire(task))
    // Under an id of this run's own: `task-1` is the node's namespace, and it may already hold one.
    pb.taskId = wire(task.id)
    pb.statusVersion = 1n
    const id = await clientOf(task.assetId).request({ case: 'updateTask', value: { task: pb } })
    world = renameTask(world, task.id, id, nodeName(id))
    versions.set(id, 1)
    const renamed = world.tasks.find((t) => t.id === id)
    if (renamed) sentTasks.set(id, JSON.stringify(renamed))
  }
  setInterval(tick, 1000)
  setInterval(plan, 200)
}

// --- Flown assets -------------------------------------------------------------------------------

/** What each flown asset's last setpoint was refused for, so a refusal is logged once, not 5 times a second. */
const refused = new Map<string, string>()

/** Sends each flown asset its next setpoint, 5 times a second. */
function plan() {
  if (!client.connected) return
  for (const [id, at] of flown) {
    const initial = INITIAL_ASSETS.find((a) => a.id === id)
    const sp = setpointFor(world, id, at, initial?.alt ?? at.alt)
    if (!sp) continue
    client
      .request({ case: 'sendSetpoint', value: sp })
      .then(() => refused.delete(id))
      .catch((e) => {
        const m = e instanceof Error ? e.message : String(e)
        if (refused.get(id) !== m) console.warn(`sim: setpoint for ${id} refused: ${m}`)
        refused.set(id, m)
      })
  }
}

// --- Video --------------------------------------------------------------------------------------

/**
 * Each camera's stream, named by callsign on the media server. Live while the camera works and the asset is in
 * touch; a vessel's radar has no picture.
 */
const videoOf = (a: Asset): Video | undefined =>
  a.kind === 'sea' ? undefined : { url: `${MEDIA_URL}/${encodeURIComponent(a.callsign)}/whep`, live: sensorOf(a).state !== 'off' }

// --- Stills -------------------------------------------------------------------------------------

/** A track is pictured once it is held this well… */
const STILL_QUALITY = 10
/** …and again this often while it stays held, keeping the last few. */
const STILL_EVERY_S = 60
const STILLS_KEPT = 3
/** ffmpeg runs at most this many at once, so a crowd of new tracks doesn't stall the tick. */
const STILLS_AT_ONCE = 2

const stills = new Map<string, { items: Still[]; last: number }>()
const capturing = new Set<string>()
if (!canCapture) console.warn('sim: no ffmpeg, so no stills of tracks')

/** Pictures the tracks that are due one, through the stand-in camera of an asset that holds each. */
function takeStills() {
  if (!canCapture) return
  for (const t of world.tracks) {
    if (capturing.size >= STILLS_AT_ONCE) return
    const held = stills.get(t.id)
    const due = !held || world.time - held.last >= STILL_EVERY_S
    if (!due || capturing.has(t.id) || t.quality < STILL_QUALITY || !t.trackedBy.length) continue
    void takeStill(t)
  }
  // A dropped track's pictures stay in the store; the sim stops remembering them.
  for (const id of stills.keys()) if (!world.tracks.some((t) => t.id === id)) stills.delete(id)
}

async function takeStill(t: Track) {
  capturing.add(t.id)
  const by = world.assets.find((a) => a.id === t.trackedBy[0])?.callsign ?? t.trackedBy[0]
  const at = world.time
  // Due again in a minute whether or not this one works, so a failing camera isn't asked every tick.
  stills.set(t.id, { items: stills.get(t.id)?.items ?? [], last: at })
  try {
    const time = new Date().toISOString().slice(11, 19)
    const jpeg = await capture(`${t.name} · ${t.platform[0].toUpperCase()}${t.platform.slice(1)}`, `From ${by} · ${time}Z`)
    if (!jpeg || !client.connected) return
    const objectId = await client.request({ case: 'putObject', value: { data: jpeg, contentType: 'image/jpeg' } })
    const items = [...(stills.get(t.id)?.items ?? []), { objectId, contentType: 'image/jpeg', at, caption: `From ${by}` }]
    stills.set(t.id, { items: items.slice(-STILLS_KEPT), last: at })
  } catch (e) {
    console.warn(`sim: couldn't keep a still of ${t.name}: ${e instanceof Error ? e.message : e}`)
  } finally {
    capturing.delete(t.id)
  }
}

// --- The tick -----------------------------------------------------------------------------------

/** Each asset's heading and altitude as last published, for the turn and climb its attitude follows from. */
const previous = new Map<string, Previous>()

function tick() {
  // Flown assets are where their flight controllers say, before and after the step: the step decides where
  // they should head, and the planner turns that into setpoints.
  // Stepped by the time that has really passed, not a nominal second: an interval is never exactly
  // 1000 ms, and a clock that counted ticks would drift behind the node's and make every asset read
  // as stale. After a stall it catches up a few seconds a tick rather than jumping.
  const dt = Math.max(0.25, Math.min(5, (Date.now() - epoch()) / 1000 - world.time))
  world = withFlown(stepWorld(withFlown(world, flown), dt), flown)
  // Aircraft over the ground: a heading flown without a route holds its height, whatever rises ahead.
  world = { ...world, assets: overGround(world.assets, dt) }
  readGround(client, world.assets, (id) => flown.has(id))
  if (!client.connected) return
  const sends: Promise<unknown>[] = []
  const publish = (what: string, body: Parameters<NodeClient['request']>[0], via = client) => {
    sends.push(via.request(body).catch(fail(what)))
  }

  // Assets. One that is silent sends nothing: the node marks it offline once it has gone quiet. One spent on a
  // one-way attack sends its last report and is then deleted.
  for (const id of publishedAssets) {
    if (!world.assets.some((a) => a.id === id)) publish(`delete ${id}`, { case: 'deleteEntity', value: { entityId: id } }, clientOf(id))
  }
  publishedAssets = new Set(world.assets.map((a) => a.id))
  for (const a of world.assets) {
    // Silent, or its home node isn't up: nothing is heard from it.
    if (isSilent(a.id, world.time) || !clientOf(a.id).connected) continue
    const telemetry = simulateTelemetry(a, previous.get(a.id), world.time)
    previous.set(a.id, { heading: a.heading, alt: a.alt, time: world.time })
    publish(`asset ${a.callsign}`, { case: 'publishEntity', value: { entity: simulated(assetToEntity({ ...a, video: videoOf(a), telemetry })) } }, clientOf(a.id))
  }

  // Tracks. What is published is what the sensors saw: a classification lives in the node's
  // override layer, not in what the sim sends.
  const now = new Set<string>()
  for (const t of world.tracks) {
    now.add(t.id)
    const media = stills.get(t.id)?.items
    const entity = trackToEntity({ ...t, disposition: 'unknown', decisions: {}, threat: false, highValue: false, primaryId: null, decorrelatedFrom: null, media }, world.time)
    entity.entityId = wire(t.id)
    simulated(entity)
    publish(`track ${t.name}`, { case: 'publishEntity', value: { entity } })
  }
  for (const id of publishedTracks) {
    if (!now.has(id)) publish(`delete ${id}`, { case: 'deleteEntity', value: { entityId: wire(id) } })
  }
  publishedTracks = now
  takeStills()

  // Signals: what the receivers hear, under this run's ids like tracks; a dropped one is deleted.
  const heardNow = new Set<string>()
  for (const s of world.signals) {
    heardNow.add(s.id)
    const entity = signalToEntity(s, world.time)
    entity.entityId = wire(s.id)
    simulated(entity)
    publish(`signal ${s.name}`, { case: 'publishEntity', value: { entity } })
  }
  for (const id of publishedSignals) {
    if (!heardNow.has(id)) publish(`delete ${id}`, { case: 'deleteEntity', value: { entityId: wire(id) } })
  }
  publishedSignals = heardNow

  // Points: the sensors' glimpses, under this run's ids; others' marks are theirs to publish.
  const markedNow = new Set<string>()
  for (const p of world.points) {
    if (foreignPoints.has(p.id)) continue
    markedNow.add(p.id)
    const entity = pointToEntity(p, world.time)
    entity.entityId = wire(p.id)
    simulated(entity)
    publish(`point ${p.name}`, { case: 'publishEntity', value: { entity } })
  }
  for (const id of publishedPoints) {
    if (!markedNow.has(id)) publish(`delete ${id}`, { case: 'deleteEntity', value: { entityId: wire(id) } })
  }
  publishedPoints = markedNow

  // Alerts, when they have changed.
  for (const a of world.alerts) {
    const json = JSON.stringify(a)
    if (sentAlerts.get(a.id) === json) continue
    sentAlerts.set(a.id, json)
    const pb = alertToProto(a)
    pb.alertId = wire(a.id)
    if (world.tracks.some((t) => t.id === a.subjectId)) pb.subjectId = wire(a.subjectId)
    publish(`alert ${a.id}`, { case: 'publishAlert', value: { alert: pb } })
  }

  // Tasks, when they have changed, each with a status version one higher than the last.
  for (const t of world.tasks) {
    const json = JSON.stringify(t)
    if (sentTasks.get(t.id) === json || !clientOf(t.assetId).connected) continue
    const version = (versions.get(t.id) ?? 0) + 1
    const pb = taskToProto(onWire(t))
    pb.statusVersion = BigInt(version)
    versions.set(t.id, version)
    sentTasks.set(t.id, json)
    sends.push(
      clientOf(t.assetId).request({ case: 'updateTask', value: { task: pb } }).catch((e) => {
        // The node holds a newer version than we thought: take its number and send again next tick.
        const held = /not newer than (\d+)/.exec(e instanceof Error ? e.message : '')
        if (held) {
          versions.set(t.id, Number(held[1]))
          sentTasks.delete(t.id)
          return
        }
        fail(`task ${t.name}`)(e)
      }),
    )
  }
  void Promise.allSettled(sends)
}

start().catch((e) => {
  console.error('sim: could not start:', e)
})
