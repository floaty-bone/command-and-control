import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Environment, PlatformType, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskType } from '../src/gen/c2/v1alpha/task_pb'
import type { Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { advance, metresBetween } from '../src/data/geo'
import { protoToTask, ruleToEntity, zoneToEntity } from '../src/proto/convert'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Rules (MISSIONS_PLAN step 6). With the demo running, `npm run sim:rule` puts a small watch zone
 * just ahead of the hostile UAV's track with an air-only rule on it, and checks that when the track
 * flies in, the asset the rule names (the second nearest aircraft that can investigate, so it isn't
 * the nearest by chance) is sent to investigate it without anyone clicking, once, with the rule as the
 * order's author; or, if that one can't go then, the nearest, its order saying why. It removes the rule, the zone and the order at the end, unless KEEP is set.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const ZONE = `z-rule-check-${Date.now()}`
const RULE = `r-rule-check-${Date.now()}`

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
  const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'rule-check' })
  client.onEntity = (_type, e) => entities.set(e.entityId, e)
  client.onTask = (_type, t) => tasks.set(t.taskId, t)
  await client.connect()
  await client.subscribe({ templates: [Template.TRACK, Template.ASSET], tasks: true })

  const uav = await until('a UAV track', 60_000, () =>
    [...entities.values()].find((e) => e.ontology?.template === Template.TRACK && e.ontology.platformType === PlatformType.UAV && e.location),
  )
  const p = uav.location!.position!
  // About 40 s ahead of it at its speed, wide enough that its turn along the ring still crosses.
  const ahead = Math.max(600, (uav.location!.speedMps || 20) * 40)
  const center = advance(p.latDeg, p.lonDeg, uav.location!.headingDeg, ahead)
  await client.request({
    case: 'publishEntity',
    value: { entity: zoneToEntity({ id: ZONE, name: 'RULE CHECK', kind: 'watch', shape: { circle: { center, radiusM: 500 } } }) },
  })
  // The rule names the second nearest aircraft that can investigate.
  const aircraft = [...entities.values()]
    .filter((e) => e.ontology?.template === Template.ASSET && e.milView?.environment === Environment.AIR)
    .filter((e) => e.taskCatalog?.taskTypes.includes(TaskType.INVESTIGATE) && e.location?.position)
    .sort((a, b) => metresBetween(center.lat, center.lon, a.location!.position!.latDeg, a.location!.position!.lonDeg) - metresBetween(center.lat, center.lon, b.location!.position!.latDeg, b.location!.position!.lonDeg))
  const named = aircraft[1] ?? aircraft[0]
  if (!named) throw new Error('no aircraft that can investigate')
  await client.request({
    case: 'publishEntity',
    value: { entity: ruleToEntity({ id: RULE, zoneId: ZONE, hostileOnly: false, airOnly: true, enabled: true, responderId: named.entityId }) },
  })
  pass(`a 500 m watch zone ${Math.round(ahead)} m ahead of ${uav.aliases?.name}, with an air-only rule sending ${named.aliases?.name}`)

  const byRule = () => [...tasks.values()].filter((t) => protoToTask(t).by?.endsWith(`/rule:${RULE}`))
  const sent = await until('an order from the rule', 4 * 60_000, () => byRule()[0])
  const task = protoToTask(sent)
  const asset = entities.get(task.assetId)?.aliases?.name ?? task.assetId
  if (task.spec.type !== 'investigate' || task.spec.trackId !== uav.entityId) throw new Error(`the rule sent ${JSON.stringify(task.spec)}`)
  const why = task.history?.[0]?.detail ?? ''
  if (task.assetId !== named.entityId && !why.startsWith(`${named.aliases?.name} `)) throw new Error(`${asset} was sent, not ${named.aliases?.name}, and no reason given`)
  pass(`${uav.aliases?.name} flew in and ${asset} was sent to investigate it, given by ${task.by}${why ? ` (${why})` : ', as the rule named'}`)

  // It stays a while inside: no second order for the same visit.
  await sleep(15_000)
  if (byRule().length !== 1) throw new Error(`the rule fired ${byRule().length} times for one visit`)
  pass('once for the visit')

  // KEEP=1 leaves them, to look at in the app.
  if (process.env.KEEP) return client.close()
  await client.request({ case: 'deleteEntity', value: { entityId: RULE } })
  await client.request({ case: 'deleteEntity', value: { entityId: ZONE } })
  await client.request({ case: 'cancelTask', value: { taskId: task.id } }).catch(() => {})
  pass('rule, zone and order removed')
  client.close()
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
    process.exit(1)
  },
)
