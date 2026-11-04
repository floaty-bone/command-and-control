import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import type { Alert as PbAlert } from '../src/gen/c2/v1alpha/alert_pb'
import { Disposition, EntitySchema, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskType } from '../src/gen/c2/v1alpha/task_pb'
import { create } from '@bufbuild/protobuf'
import { NodeClient } from '../src/lib/nodeClient'
import { assetToEntity, DISPOSITION_PATH, setEpoch, simulated, trackToEntity } from '../src/proto/convert'
import { startMesh, until, sleep } from './testMesh'
import type { World } from '../src/data/tasks'
import { isAirborne } from '../src/data/contacts'
import { metresBetween } from '../src/data/geo'
import { iffOf } from '../src/data/identity'
import { initialWorld, stepWorld } from '../src/data/tasks'
import { vehicleOf } from '../src/vehicles'

/**
 * Identity and IFF (IDENTITY_PLAN.md): `npm run sim:identity`. First the demo's world runs ten minutes headless and
 * what interrogation puts on the tracks is held against the truth only the simulator knows. Then the same world is
 * published into a node of its own (ports 7200-7201, beside `npm run dev`), and what the node judges of it is
 * checked through its API, as any client would see it. `C2_NODE_BIN` uses another build of the node.
 */

declare const process: { exit(code?: number): never; env: Record<string, string | undefined> }

let failed = 0
let n = 0
const check = (what: string, ok: boolean, detail = '') => {
  n++
  if (!ok) {
    failed++
    console.log(`FAIL ${what}${detail ? `: ${detail}` : ''}`)
  } else console.log(`ok   ${what}`)
}

// --- Step 2: interrogation -------------------------------------------------------------------------

let world = initialWorld([])
/** Per air track of the coalition UAV: when an interrogator first had it in reach, until it answered. */
let reachSince: number | null = null
let answered = false
let slowest = 0
let friendAnswers = 0
let hostileAsked = 0
let hostileWrong = 0
let civil = { asked: 0, modeS: 0, flightId: 0, emergency: 0 }
let groundAsked = 0
for (let s = 1; s <= 900; s++) {
  world = stepWorld(world, 1)
  const time = world.time
  const interrogators = world.assets.filter((a) => vehicleOf(a).iff && a.link !== 'offline')
  for (const t of world.tracks) {
    if (!isAirborne(t.platform)) {
      if (t.transponder) groundAsked++
      continue
    }
    const fresh = t.transponder?.asked && time - t.transponder.asked.at < 1
    if (t.contactId === 'c8' && t.picture === 'air') {
      const reach = t.trackedBy.length > 0 && interrogators.some((a) => metresBetween(a.lat, a.lon, t.lat, t.lon) <= vehicleOf(a).iff!.rangeM)
      if (reach && reachSince === null) (reachSince = time), (answered = false)
      if (!reach) reachSince = null
      // The first valid answer after it came into reach: how long that took.
      if (reachSince !== null && !answered && t.transponder?.mode5?.reply === 'correct' && t.transponder.asked!.at >= reachSince) {
        slowest = Math.max(slowest, t.transponder.asked!.at - reachSince)
        answered = true
        friendAnswers++
      }
    }
    if (t.contactId === 'c3' && fresh) {
      hostileAsked++
      if (t.transponder!.mode5?.reply !== 'none' || t.transponder!.mode3 !== undefined) hostileWrong++
    }
    if (t.contactId === 'c9' && fresh) {
      civil.asked++
      if (t.transponder!.modeS?.address === 0x0201a3) civil.modeS++
      if (t.transponder!.modeS?.flightId === 'CNTKA') civil.flightId++
      if (t.transponder!.mode3 === 7700) civil.emergency++
    }
  }
}
check('the coalition UAV answers a valid Mode 5', friendAnswers > 0)
check('within 10 s of an interrogator having it in reach', slowest <= 10, `took ${slowest} s`)
check('the hostile UAV is asked and answers nothing', hostileAsked > 0 && hostileWrong === 0, `${hostileWrong} of ${hostileAsked} wrong`)
check('the civil aircraft carries its Mode S address and flight id', civil.asked > 0 && civil.modeS === civil.asked && civil.flightId === civil.asked)
check('the civil aircraft is heard squawking 7700', civil.emergency > 0)
check('no ground track is ever asked', groundAsked === 0, `${groundAsked} times`)
const last = world.tracks.find((t) => t.contactId === 'c3')
check('a reply reads in the IFF cell', !!last && iffOf(last.transponder, world.time)?.text === 'None', JSON.stringify(last && iffOf(last.transponder, world.time)))

// --- On a node: what the node judges of it --------------------------------------------------------------

/** Runs the world headless to `at`, then publishes it into the node in real time from there, as the demo's sim does. */
async function onNode() {
  const mesh = await startMesh([{ id: 'ops-1', role: 'operator', port: 7200, zenoh: 7201 }])
  const sim = new NodeClient('ws://localhost:7200/api', { role: ClientRole.WORKLOAD, name: 'sim' })
  const op = new NodeClient('ws://localhost:7200/api', { role: ClientRole.OPERATOR, name: 'identity-check' })
  const entities = new Map<string, Entity>()
  const alerts = new Map<string, PbAlert>()
  op.onEntity = (_t, e) => entities.set(e.entityId, e)
  op.onAlert = (_t, a) => alerts.set(a.alertId, a)
  let w: World = initialWorld([])
  let beat: ReturnType<typeof setInterval> | undefined
  try {
    await sim.connect()
    await op.connect()
    await op.subscribe({ templates: [Template.TRACK, Template.ASSET], alerts: true })
    const publish = () => {
      for (const a of w.assets) sim.request({ case: 'publishEntity', value: { entity: simulated(assetToEntity({ ...a, lastHeard: w.time })) } }).catch(() => {})
      for (const t of w.tracks) {
        const entity = trackToEntity({ ...t, disposition: 'unknown', decisions: {}, threat: false, highValue: false, primaryId: null, decorrelatedFrom: null }, w.time)
        sim.request({ case: 'publishEntity', value: { entity: simulated(entity) } }).catch(() => {})
      }
    }
    /** Headless to `at`, then real time: one step and one publish a second. */
    const runTo = (at: number) => {
      clearInterval(beat)
      while (w.time < at) w = stepWorld(w, 1)
      setEpoch(Date.now() - w.time * 1000)
      publish()
      beat = setInterval(() => ((w = stepWorld(w, 1)), publish()), 1000)
    }

    // Step 3: the coalition UAV's track, classified hostile by an operator.
    runTo(100)
    const friend = await until('the coalition UAV answering Mode 5 on the node', 20_000, () => {
      const t = w.tracks.find((x) => x.contactId === 'c8' && x.picture === 'air')
      return t && entities.get(t.id)?.transponderCodes?.mode5 ? t : undefined
    })
    const engage = async () => (await op.whoCan({ taskType: TaskType.ENGAGE, trackId: friend.id })).filter((c) => c.why !== `Can't engage` && c.why !== `Can't reach it`)
    const before = await engage()
    check(`Engage on ${friend.name} is refused "IFF: friend" by every asset that could`, before.length > 0 && before.every((c) => c.why === 'IFF: friend'), JSON.stringify(before.map((c) => [c.callsign, c.why])))
    await op.request({
      case: 'overrideEntity',
      value: { entityId: friend.id, fieldPath: DISPOSITION_PATH, value: create(EntitySchema, { milView: { disposition: Disposition.HOSTILE } }) },
    })
    const warning = await until('the friendly-IFF warning', 10_000, () => [...alerts.values()].find((a) => a.subjectId === friend.id && a.rule === 'Friendly IFF' && !a.clearedTime))
    check(`classified hostile, ${friend.name} raises "${warning.subjectName}: ${warning.detail}"`, warning.detail === 'friendly IFF on a hostile track')
    await sleep(3000)
    check('raised once', [...alerts.values()].filter((a) => a.subjectId === friend.id && a.rule === 'Friendly IFF').length === 1)
    const after = await engage()
    check('and Engage is still refused', after.every((c) => c.why === 'IFF: friend'))
    // Called assumed friendly, as IFF suggests: the warning clears.
    await op.request({
      case: 'overrideEntity',
      value: { entityId: friend.id, fieldPath: DISPOSITION_PATH, value: create(EntitySchema, { milView: { disposition: Disposition.ASSUMED_FRIENDLY } }), reason: 'iff' },
    })
    await until('the warning cleared', 10_000, () => alerts.get(warning.alertId)?.clearedTime)
    check('applied from IFF, the warning clears', true)

    // Step 4: the civil aircraft squawks 7700 from 540 s; an operator stars it.
    runTo(548)
    const civil = await until('the civil aircraft heard squawking 7700 on the node', 20_000, () => {
      const t = w.tracks.find((x) => x.contactId === 'c9' && x.picture === 'air')
      return t && entities.get(t.id)?.transponderCodes?.mode3 === 7700 ? t : undefined
    })
    const emergency = await until('the emergency alert', 10_000, () => [...alerts.values()].find((a) => a.subjectId === civil.id && a.rule === 'Emergency' && !a.clearedTime))
    check(`${civil.name} raises "${emergency.subjectName}: ${emergency.detail}"`, emergency.detail === 'squawking 7700: emergency')
    await op.request({
      case: 'overrideEntity',
      value: { entityId: civil.id, fieldPath: 'indicators.starred', value: create(EntitySchema, { indicators: { starred: true } }) },
    })
    await until('the star', 10_000, () => entities.get(civil.id)?.indicators?.starred)
    check(`starred, ${civil.name} stays starred through the publisher's reports`, true)
    await sleep(2500)
    check('still starred', !!entities.get(civil.id)?.indicators?.starred && !!entities.get(civil.id)?.indicators?.simulated)
    // Ended by an operator while it still squawks: cleared.
    await op.request({
      case: 'overrideEntity',
      value: { entityId: civil.id, fieldPath: 'indicators.emergency', value: create(EntitySchema, { indicators: { emergency: false } }) },
    })
    await until('the emergency ended', 10_000, () => alerts.get(emergency.alertId)?.clearedTime)
    check('ended by an operator, the emergency clears', true)
  } finally {
    clearInterval(beat)
    sim.close()
    op.close()
    await mesh.stop()
  }
}

await onNode().catch((e) => check('on a node', false, String(e)))

console.log(failed ? `${failed} of ${n} failed` : `identity: ${n} checks pass`)
if (failed) process.exit(1)
