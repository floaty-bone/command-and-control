import { create } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskSpecSchema, type Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { bearingTo } from '../src/data/geo'
import { isActive, type TaskSpec } from '../src/data/tasks'
import { rollUp } from '../src/data/teamOrders'
import { outline, type Zone } from '../src/data/zones'
import { entityToAsset, entityToZone, protoToTask, specToProto, teamToEntity } from '../src/proto/convert'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Orders to a team (MISSIONS_PLAN step 4). With the demo running, `npm run sim:team` makes a team of
 * BRAVO-2 and GOLF-7, has it search AO split between them, and checks each flies its own strip of the
 * zone and the team's order completes when both shares have. Then it has the team orbit AO's centre
 * and checks the two keep roughly half a lap apart. It disbands the team at the end.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const MEMBERS = ['a2', 'h7']
const TEAM = 'team-check'

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(500)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

const entities = new Map<string, Entity>()
const tasks = new Map<string, PbTask>()

async function main() {
  const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'team-check' })
  client.onEntity = (_type, e) => entities.set(e.entityId, e)
  client.onTask = (_type, t) => tasks.set(t.taskId, t)
  await client.connect()
  await client.subscribe({ templates: [Template.ASSET, Template.GEO], tasks: true })

  const zone = await until('zone AO', 30_000, () => {
    const e = [...entities.values()].find((x) => x.ontology?.template === Template.GEO && x.aliases?.name === 'AO')
    return e && entityToZone(e)
  })
  const members = () => MEMBERS.map((id) => entities.get(id)).filter((e): e is Entity => !!e).map(entityToAsset)
  await until('BRAVO-2 and GOLF-7', 30_000, () => members().length === MEMBERS.length)
  await client.request({ case: 'publishEntity', value: { entity: teamToEntity({ id: TEAM, name: 'CHECK', memberIds: MEMBERS }) } })
  pass('team CHECK made of BRAVO-2 and GOLF-7')

  // One order to the team: the node splits it between the members and answers with the team order's id.
  const give = async (spec: TaskSpec) => {
    const { id: parentTaskId, leftOut } = await client.accepted({
      case: 'createTask',
      value: { assigneeId: TEAM, spec: create(TaskSpecSchema, { spec: specToProto(spec) }) },
    })
    if (leftOut.length) throw new Error(`left out: ${leftOut.map((l) => `${l.assetId} (${l.why})`).join(', ')}`)
    await until('a share each on the node', 10_000, () => sharesOf(parentTaskId).length === MEMBERS.length)
    return { parentTaskId, shares: sharesOf(parentTaskId).map((t) => ({ assetId: t.assetId, spec: t.spec })) }
  }
  const sharesOf = (parent: string) => [...tasks.values()].filter((t) => t.parentTaskId === parent).map(protoToTask)

  // --- Search, split into strips ---------------------------------------------------------------
  const search = await give({ type: 'search', zoneId: zone.id, zoneName: zone.name })
  await until('both shares on the node', 10_000, () => sharesOf(search.parentTaskId).length === 2)
  const band = strips(zone, 2)
  for (const s of search.shares) {
    const spec = s.spec as Extract<TaskSpec, { type: 'search' }>
    console.log(`     ${s.assetId}: strip ${spec.lane! + 1} of ${spec.lanes}, ${band[spec.lane!].map((x) => x.toFixed(4)).join('° to ')}°`)
  }
  pass('the search is split into one strip each, carrying the team order')

  // Once each has reached its strip, it should stay there: count where each is, every 2 s.
  const inside = new Map<string, number>()
  const seen = new Map<string, number>()
  const reached = new Set<string>()
  const MARGIN = 0.004 // about 450 m: a turn at the end of a leg swings a little wide
  const done = (async () => {
    for (;;) {
      const status = rollUp(sharesOf(search.parentTaskId), (id) => id).status
      if (status !== 'executing' && status !== 'created' && status !== 'sent' && status !== 'wilco') return status
      for (const s of search.shares) {
        const a = entities.get(s.assetId)
        const lat = a?.location?.position?.latDeg ?? 0
        const [south, north] = band[(s.spec as { lane?: number }).lane ?? 0]
        const ok = lat >= south - MARGIN && lat <= north + MARGIN
        if (ok) reached.add(s.assetId)
        if (!reached.has(s.assetId)) continue
        seen.set(s.assetId, (seen.get(s.assetId) ?? 0) + 1)
        if (ok) inside.set(s.assetId, (inside.get(s.assetId) ?? 0) + 1)
      }
      await sleep(2000)
    }
  })()
  const ended = await Promise.race([done, sleep(15 * 60_000).then(() => 'timeout')])
  for (const id of MEMBERS) {
    const share = (inside.get(id) ?? 0) / Math.max(1, seen.get(id) ?? 0)
    console.log(`     ${id}: in its own strip ${Math.round(share * 100)}% of ${seen.get(id) ?? 0} looks`)
    if (share < 0.9) throw new Error(`${id} strayed out of its strip`)
  }
  pass('each member flew its own strip')
  if (ended !== 'complete') throw new Error(`the team's search ended ${ended}`)
  pass("the team's search completed when both shares had")

  // --- Orbit, spaced round the ring ---------------------------------------------------------------
  const center = zoneMiddle(zone)
  const orbit = await give({ type: 'orbit', center, radiusM: 600 })
  const lapS = (orbit.shares[0].spec as { lapS?: number }).lapS ?? 0
  console.log(`     orbit: ${lapS} s a lap, members ${orbit.shares.map((s) => (s.spec as { phaseDeg?: number }).phaseDeg).join('° and ')}° apart at the start`)
  // Long enough to reach the ring and settle into place, then look for a lap.
  await sleep(Math.max(120, lapS) * 1000)
  const gaps: number[] = []
  for (let i = 0; i < 20; i++) {
    const [a, b] = MEMBERS.map((id) => entities.get(id)?.location?.position)
    const at = (p: typeof a) => bearingTo(center.lat, center.lon, p?.latDeg ?? 0, p?.lonDeg ?? 0)
    gaps.push(Math.abs(((at(a) - at(b) + 540) % 360) - 180))
    await sleep(Math.max(1000, (lapS * 1000) / 20))
  }
  const mean = gaps.reduce((s, g) => s + g, 0) / gaps.length
  console.log(`     apart round the ring: ${gaps.map((g) => Math.round(g)).join(' ')}° (mean ${Math.round(mean)}°)`)
  if (mean < 140) throw new Error('the members did not spread round the ring')
  pass('the orbit keeps the members about half a lap apart')

  for (const t of sharesOf(orbit.parentTaskId).filter(isActive)) await client.request({ case: 'cancelTask', value: { taskId: t.id } })
  await client.request({ case: 'deleteEntity', value: { entityId: TEAM } })
  pass('orbit stopped and team disbanded')
  client.close()
}

/** The zone's equal north-south strips, south first, as [south, north] latitudes. */
function strips(zone: Zone, n: number): [number, number][] {
  const lats = outline(zone, 200).map((p) => p.lat)
  const [south, north] = [Math.min(...lats), Math.max(...lats)]
  const band = (north - south) / n
  return Array.from({ length: n }, (_, i) => [south + band * i, south + band * (i + 1)])
}

function zoneMiddle(zone: Zone) {
  const pts = outline(zone, 200)
  return { lat: pts.reduce((s, p) => s + p.lat, 0) / pts.length, lon: pts.reduce((s, p) => s + p.lon, 0) / pts.length }
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
    process.exit(1)
  },
)
