/**
 * The schema round trip, run headless: `npm run check:schema`.
 *
 * Runs the simulation for ten minutes with every kind of order in play, and every 30 s converts each
 * asset, track, zone, task and alert to its schema message, encodes it to bytes, decodes it and
 * converts it back. Anything an operator can see that doesn't survive is a schema or converter bug.
 * Fields only the simulator has (ground truth, planner state) are left out on purpose.
 */
import { fromBinary, toBinary } from '@bufbuild/protobuf'
import { EntitySchema } from '../gen/c2/v1alpha/entity_pb'
import { TaskSchema } from '../gen/c2/v1alpha/task_pb'
import { AlertSchema } from '../gen/c2/v1alpha/alert_pb'
import * as C from './convert'
import { assignTask, BASE, initialWorld, stepWorld, stopTask, type World } from '../data/tasks'
import { movingRuntimeS } from '../data/assets'
import { INITIAL_ZONES } from '../data/zones'
import { classify } from '../data/tracks'
import { acknowledge } from '../data/alerts'

/** Fields only the simulator has, which the wire deliberately doesn't carry. */
const SIM_ONLY: Record<string, string[]> = {
  asset: ['status', 'anchor', 'expended'],
  track: ['contactId', 'picture', 'cov', 'wander'],
  task: ['route', 'routeIndex', 'routeLengthM', 'sortie'],
  zone: [],
  alert: [],
}

const normalise = (o: unknown, kind: string): unknown => {
  if (Array.isArray(o)) return o.map((x) => normalise(x, ''))
  if (o && typeof o === 'object') {
    const out: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(o)) {
      if (SIM_ONLY[kind]?.includes(k)) continue
      if (v === undefined || (kind === 'task' && k === 'cancelRequested' && v === false)) continue
      out[k] = normalise(v, '')
    }
    return out
  }
  return o
}

let compared = 0
const diffs: string[] = []
const same = (a: unknown, b: unknown, path: string) => {
  if (typeof a === 'number' && typeof b === 'number') {
    if (Math.abs(a - b) > 1e-6 * Math.max(1, Math.abs(a))) diffs.push(`${path}: ${a} != ${b}`)
    return
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)])
    for (const k of keys) same((a as never)[k], (b as never)[k], `${path}.${k}`)
    return
  }
  if (a !== b) diffs.push(`${path}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`)
}

let bytes = 0
function check(w: World) {
  const round = <T, M>(kind: string, items: T[], to: (x: T) => M, schema: never, from: (m: M) => T, id: (x: T) => string) => {
    for (const x of items) {
      const bin = toBinary(schema, to(x) as never)
      bytes += bin.length
      const back = from(fromBinary(schema, bin) as M)
      same(normalise(x, kind), normalise(back, kind), `t=${w.time} ${kind} ${id(x)}`)
      compared++
    }
  }
  // Cameras that stream, one live and one not.
  w = { ...w, assets: w.assets.map((a, i) => (i < 2 ? { ...a, video: { url: `http://media:8889/${a.callsign}/whep`, live: i === 0 } } : a)) }
  // An asset comes back with what the wire always says of it: the home it returns to and how long it lasts at
  // cruise, worked out from its type when it leaves them unsaid.
  const said = w.assets.map((a) => ({ ...a, home: a.home ?? BASE, movingRuntimeS: a.movingRuntimeS ?? movingRuntimeS(a) }))
  round('asset', said, C.assetToEntity, EntitySchema as never, C.entityToAsset, (a) => a.callsign)
  round('track', w.tracks, (t) => C.trackToEntity(t, w.time), EntitySchema as never, C.entityToTrack, (t) => t.name)
  round('zone', w.zones, C.zoneToEntity, EntitySchema as never, C.entityToZone, (z) => z.name)
  round('task', w.tasks, C.taskToProto, TaskSchema as never, C.protoToTask, (t) => t.name)
  round('alert', w.alerts, C.alertToProto, AlertSchema as never, C.protoToAlert, (a) => a.id)
}

let w = initialWorld(INITIAL_ZONES)
const seen = new Set<string>()
for (let t = 1; t <= 600; t++) {
  w = stepWorld(w, 1)
  if (t === 20) {
    const zone = w.zones[0]
    const track = w.tracks[0]
    w = assignTask(w, 'a1', { type: 'orbit', center: { lat: 31.05, lon: -7.91 }, radiusM: 800 })
    w = assignTask(w, 'a2', { type: 'search', zoneId: zone.id, zoneName: zone.name })
    if (track) w = assignTask(w, 'h7', { type: 'investigate', trackId: track.id, trackName: track.name })
    if (track) w = assignTask(w, 'g4', { type: 'engage', trackId: track.id, trackName: track.name })
    if (track) w = { ...w, tracks: classify(w.tracks, track.id, 'hostile', w.time) }
    if (track) w = { ...w, tracks: w.tracks.map((t) => (t.id === track.id ? { ...t, threat: true, highValue: true, decisions: { ...t.decisions, threat: { by: 'ops-2', at: w.time } } } : t)) }
    // Two stills on the first track.
    if (track) w = { ...w, tracks: w.tracks.map((t) => (t.id === track.id ? { ...t, media: [1, 2].map((n) => ({ objectId: String(n).repeat(64), contentType: 'image/jpeg', at: w.time - n, caption: 'From ALPHA-1' })) } : t)) }
    // Who the first track is (IDENTITY_PLAN): an interrogator's reply, the names it goes by, its flags; and flags on
    // an asset, whose transponder and serial come with the fleet.
    if (track)
      w = {
        ...w,
        tracks: w.tracks.map((t) =>
          t.id === track.id
            ? {
                ...t,
                transponder: { mode3: 7700, mode5: { platformId: 712, reply: 'correct' }, modeS: { address: 0xa1b2c3, flightId: 'CNM482' }, asked: { at: w.time - 3, by: 'h7' } },
                altIds: [{ type: 'icao', id: 'A1B2C3' }, { type: 'latticeId', id: 'lat-9' }],
                flags: { exercise: true, starred: true },
                decisions: { ...t.decisions, exercise: { by: 'ops-1', at: w.time - 1 }, starred: { by: 'ops-2', at: w.time - 1 } },
              }
            : t,
        ),
      }
    w = { ...w, assets: w.assets.map((a) => (a.id === 'a1' ? { ...a, flags: { simulated: true, emergency: true, starred: true }, decisions: { starred: { by: 'ops-1', at: w.time - 4 }, emergency: { by: 'ops-2', at: w.time - 2 } } } : a)) }
    // A merge, and a split: the second and third tracks name the first as primary, and were split from it.
    const [, merged, split] = w.tracks
    if (track && merged && split)
      w = {
        ...w,
        tracks: w.tracks.map((t) =>
          t === merged ? { ...t, primaryId: track.id } : t === split ? { ...t, decorrelatedFrom: track.id } : t,
        ),
      }
  }
  if (t === 100) w = stopTask(w, 'h7')
  if (t === 120) w = assignTask(w, 'g6', { type: 'hold' }) // refused: link down
  if (t === 130 && w.alerts[0]) w = { ...w, alerts: acknowledge(w.alerts, w.alerts[0].id) }
  for (const task of w.tasks) seen.add(`${task.spec.type}:${task.status}`)
  if (t % 30 === 0) check(w)
}
console.log('compared', compared, 'objects,', bytes, 'bytes encoded')
console.log('task type:status seen', [...seen].sort().join(' '))
if (diffs.length) throw new Error(`Round trip lost data:\n${diffs.slice(0, 30).join('\n')}`)
console.log('Round trip: no differences')

// Every status, including the three that unfold into DONE_NOT_OK with an error code.
const statuses = ['created', 'sent', 'wilco', 'executing', 'complete', 'failed', 'rejected', 'cancelled', 'replaced'] as const
let statusDiffs = 0
for (const status of statuses) {
  const error = status === 'failed' || status === 'rejected' || status === 'cancelled' ? { code: status, message: `why ${status}` } : undefined
  const task = { id: 'x', name: 'TASK-X', assetId: 'a1', spec: { type: 'hold' as const }, status, remainingM: null, ...(error ? { error } : {}) }
  const back = C.protoToTask(fromBinary(TaskSchema, toBinary(TaskSchema, C.taskToProto(task as never))) as never)
  if (JSON.stringify(back) !== JSON.stringify(task)) {
    statusDiffs++
    console.log('status mismatch', status, JSON.stringify(back))
  }
}
if (statusDiffs) throw new Error(`${statusDiffs} task statuses did not round-trip`)
console.log(`All ${statuses.length} task statuses round-trip`)
