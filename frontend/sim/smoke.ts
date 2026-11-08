import { create } from '@bufbuild/protobuf'
import type { Alert } from '../src/gen/c2/v1alpha/alert_pb'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import {
  ConnectionStatus,
  Disposition,
  EntitySchema,
  Template,
  type Entity,
} from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { INITIAL_ZONES } from '../src/data/zones'
import { NodeClient } from '../src/lib/nodeClient'
import { zoneToEntity } from '../src/proto/convert'

/**
 * Checks a running node and simulation from the outside, as an operator would: with `c2-node` and
 * `npm run sim` running, `npm run sim:smoke` connects, gives orders, classifies and acknowledges,
 * and checks the picture answers, and a gateway's history when one is up. `--long` adds the
 * offline check, which takes up to four minutes.
 */

declare const process: { env: Record<string, string | undefined>; argv: string[]; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const LONG = process.argv.includes('--long')

const assets = new Map<string, Entity>()
const tracks = new Map<string, Entity>()
const alerts = new Map<string, Alert>()
/** Every status a task has been seen with, in order. */
const taskLog = new Map<string, TaskStatus[]>()
/** Entity updates seen after we last asked, by id, newest last. */
const updates: Entity[] = []

const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'smoke' })
client.onEntity = (type, e) => {
  if (type === EventType.DELETED) {
    assets.delete(e.entityId)
    tracks.delete(e.entityId)
    return
  }
  const t = e.ontology?.template
  if (t === Template.ASSET) assets.set(e.entityId, e)
  if (t === Template.TRACK) tracks.set(e.entityId, e)
  if (type !== EventType.PREEXISTING) updates.push(e)
}
client.onAlert = (type, a) => {
  if (type === EventType.DELETED) alerts.delete(a.alertId)
  else alerts.set(a.alertId, a)
}
client.onTask = (_type, t: Task) => {
  const log = taskLog.get(t.taskId) ?? []
  if (log[log.length - 1] !== t.status) log.push(t.status)
  taskLog.set(t.taskId, log)
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(100)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}

const name = (e: Entity) => e.aliases?.name ?? ''
const byName = (m: Map<string, Entity>, callsign: string) => [...m.values()].find((e) => name(e) === callsign)
const connection = (e: Entity | undefined) => e?.health?.connectionStatus

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)
const skip = (why: string) => console.log(`skip ${++step}  ${why}`)

async function main() {
  await client.connect()
  await client.subscribe({ tasks: true, alerts: true })

  // 1. The picture arrives.
  await until('six assets', 20_000, () => assets.size >= 6)
  await until('a track', 60_000, () => tracks.size >= 1)
  pass(`${assets.size} assets and ${tracks.size} track(s)`)

  // 2. Zones are the operator's: publish them, and the sim raises zone alerts for them.
  for (const z of INITIAL_ZONES) {
    await client.request({ case: 'publishEntity', value: { entity: zoneToEntity(z) } })
  }
  const zoneAlert = await until('a zone alert', 180_000, () => [...alerts.values()].find((a) => a.zoneId && a.subjectName))
  pass(`zones accepted; ${zoneAlert.subjectName} raised a zone alert`)

  // 3. An order walks the handshake.
  const delta = byName(assets, 'DELTA-4')
  if (!delta) throw new Error('no DELTA-4 asset')
  const taskId = await client.request({
    case: 'createTask',
    value: { assigneeId: delta.entityId, spec: { spec: { case: 'hold', value: {} } } },
  })
  await until('Hold reaching EXECUTING', 20_000, () => taskLog.get(taskId)?.includes(TaskStatus.EXECUTING))
  const seen = taskLog.get(taskId) ?? []
  const want = [TaskStatus.CREATED, TaskStatus.SENT, TaskStatus.WILCO, TaskStatus.EXECUTING]
  const walked = want.every((s, i) => seen.indexOf(s) >= (i === 0 ? 0 : seen.indexOf(want[i - 1])) && seen.includes(s))
  if (!walked) throw new Error(`Hold went ${seen.map((s) => TaskStatus[s]).join(' → ')}`)
  pass(`Hold for DELTA-4 walked ${seen.map((s) => TaskStatus[s]).join(' → ')}`)

  // 4. A classification stands over the sim's next update of the track.
  // A track the sim is updating right now, not one left over from an earlier run.
  updates.length = 0
  const live = await until('a track update', 20_000, () => updates.find((e) => e.ontology?.template === Template.TRACK))
  const track = tracks.get(live.entityId) ?? live
  await client.request({
    case: 'overrideEntity',
    value: {
      entityId: track.entityId,
      fieldPath: 'mil_view.disposition',
      value: create(EntitySchema, { milView: { disposition: Disposition.HOSTILE } }),
    },
  })
  updates.length = 0
  const next = await until('another update of the track', 20_000, () => updates.find((e) => e.entityId === track.entityId))
  if (next.milView?.disposition !== Disposition.HOSTILE) throw new Error('the track went back to its sensed classification')
  pass(`${name(track)} still hostile on its next update`)

  // 5. An acknowledgement sticks over the sim's republishing.
  // The newest open one belongs to the sim that is running now, which republishes it every change.
  const open = [...alerts.values()]
    .filter((a) => !a.acknowledged && !a.clearedTime)
    .sort((x, y) => Number(y.raisedTime?.seconds ?? 0n) - Number(x.raisedTime?.seconds ?? 0n))[0]
  if (open) {
    await client.request({ case: 'acknowledgeAlert', value: { alertId: open.alertId } })
    await sleep(3_500)
    if (!alerts.get(open.alertId)?.acknowledged) throw new Error(`alert ${open.alertId} lost its acknowledgement`)
    pass(`alert ${open.alertId} stayed acknowledged`)
  } else {
    skip('no active unacknowledged alert to acknowledge right now')
  }

  // 6. A quiet asset goes offline and comes back.
  if (LONG) {
    const f = byName(assets, 'FOXTROT-6')
    if (!f) throw new Error('no FOXTROT-6 asset')
    await until('FOXTROT-6 offline', 240_000, () => connection(assets.get(f.entityId)) === ConnectionStatus.OFFLINE)
    await until('FOXTROT-6 online again', 240_000, () => connection(assets.get(f.entityId)) === ConnectionStatus.ONLINE)
    pass('FOXTROT-6 went offline and came back')
  } else {
    skip('run with --long to check the offline path')
  }

  // 7. The group's gateway has kept where an asset has been: a second at a time, oldest first.
  // Asked of this node, which passes the question on when it keeps no history itself.
  const mover = [...assets.values()][0]
  try {
    const trail = await client.history(mover.entityId, Date.now() - 60_000)
    if (trail.length < 5) throw new Error(`only ${trail.length} point(s) of ${name(mover)}'s trail`)
    if (trail.some((p, i) => i > 0 && p.t <= trail[i - 1].t)) throw new Error('trail points out of order')
    pass(`${trail.length} points of ${name(mover)}'s trail from the gateway`)
  } catch (e) {
    if (!(e instanceof Error) || e.message !== 'History unavailable') throw e
    skip('no gateway reachable for history')
  }

  // 8. An asset flown by a flight controller flies its orders: BRAVO-2, sent 500 m north-east, gets there
  // within the speed its planner asks, and its task completes.
  const bravo = byName(assets, 'BRAVO-2')
  if (bravo?.autopilot?.connected && !bravo.autopilot.contingency) {
    const p = bravo.location?.position
    if (!p) throw new Error('BRAVO-2 has no position')
    const point = { latDeg: p.latDeg + 0.0032, lonDeg: p.lonDeg + 0.0037 }
    const moveId = await client.request({
      case: 'createTask',
      value: { assigneeId: bravo.entityId, spec: { spec: { case: 'moveTo', value: { point } } } },
    })
    let fastest = 0
    await until('BRAVO-2 arriving', 120_000, () => {
      fastest = Math.max(fastest, assets.get(bravo.entityId)?.location?.speedMps ?? 0)
      return taskLog.get(moveId)?.includes(TaskStatus.DONE_OK)
    })
    const at = assets.get(bravo.entityId)?.location?.position
    const off = at ? Math.hypot((at.latDeg - point.latDeg) * 111_320, (at.lonDeg - point.lonDeg) * 111_320 * Math.cos((point.latDeg * Math.PI) / 180)) : Infinity
    if (off > 250) throw new Error(`BRAVO-2 completed ${Math.round(off)} m from its point`)
    if (fastest > 16) throw new Error(`BRAVO-2 flew at ${fastest.toFixed(1)} m/s, above its planner's 15`)
    pass(`BRAVO-2, flown by its flight controller, arrived ${Math.round(off)} m from its point at up to ${fastest.toFixed(1)} m/s`)
  } else {
    skip('BRAVO-2 is not flown by a flight controller right now')
  }
}

main()
  .then(() => {
    console.log('smoke test passed')
    client.close()
    process.exit(0)
  })
  .catch((e) => {
    console.error(`smoke test FAILED at step ${step + 1}: ${e instanceof Error ? e.message : e}`)
    client.close()
    process.exit(1)
  })
