import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToPreset, planToProto, presetToEntity, routeTableFromProto } from '../src/proto/convert'
import { idOf, startMesh, until } from './testMesh'

/**
 * Settings, presets and routes on the wire (ROUTE_PLANNING_PLAN step 1.2), across a mesh of its own: two operators and
 * ALPHA-1's node (ports 7210-7212): `npm run sim:route`. The settings table is served; a preset saved on one operator
 * is seen on the other, and an order given there naming it reaches the asset's node with its plan and a route planned
 * from the preset's settings under the order's own; a typo is refused across the mesh; an order with no plan, as from an
 * older client, is Auto. `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

/** A value as JSON with its keys in order, so two objects with the same fields compare equal. */
const canon = (v: unknown): string =>
  JSON.stringify(v, (_k, x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([p], [q]) => p.localeCompare(q))) : x))

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function operator(port: number, name: string) {
  const entities = new Map<string, Entity>()
  const tasks = new Map<string, PbTask>()
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name })
  c.onEntity = (_type, e) => entities.set(e.entityId, e)
  c.onTask = (_type, t) => tasks.set(t.taskId, t)
  await c.connect()
  await c.subscribe({ templates: [Template.PRESET, Template.ASSET], tasks: true })
  return { c, entities, tasks }
}

async function main() {
  const mesh = await startMesh([
    { id: 'ops-a', role: 'operator', port: 7210, zenoh: 7660 },
    { id: 'ops-b', role: 'operator', port: 7211, zenoh: 7661 },
    { id: 'asset-r', role: 'asset', port: 7212, zenoh: 7662, assets: ['ALPHA-1'] },
  ])
  try {
    const a = await operator(7210, 'route-a')
    const b = await operator(7211, 'route-b')
    const alpha = idOf('ALPHA-1')
    await until('ALPHA-1 on B', 20_000, () => b.entities.get(alpha))

    const reply = await a.c.query({ body: { case: 'routeSettings', value: {} } })
    const table = routeTableFromProto(reply.routeSettings!)
    const floor = table.settings.find((s) => s.key === 'floor')
    if (table.presets.length !== 4 || floor?.numbers.contested !== 60 || table.settings.length < 60) throw new Error(`table: ${table.settings.length} settings`)
    pass(`the node serves the settings table: ${table.settings.length} settings, ${table.presets.map((p) => p.name).join(', ')}`)

    const night = { id: 'preset-night-check', name: 'Night low', base: 'contested', settings: { floor: 45, cost_index: 0.2 }, choices: { models: 'ecmwf' } }
    await a.c.request({ case: 'publishEntity', value: { entity: presetToEntity(night) } })
    const seen = await until('the preset on B', 20_000, () => {
      const e = b.entities.get(night.id)
      return e ? entityToPreset(e) : undefined
    })
    if (canon(seen) !== canon(night)) throw new Error(`preset read back as ${JSON.stringify(seen)}`)
    pass('a preset saved on one operator is seen on the other, as saved')

    const order = (plan?: Parameters<typeof planToProto>[0]) =>
      b.c.request({
        case: 'createTask',
        value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: { latDeg: 31.07, lonDeg: -7.93 } } } }, ...(plan ? { plan: planToProto(plan) } : {}) },
      })
    const id = await order({ preset: night.id, settings: { reserve_at_b: 20 }, choices: {} })
    const task = await until('the order on A, from the asset node', 20_000, () => {
      const t = a.tasks.get(id)
      return t?.route?.points.length ? t : undefined
    })
    const used = task.route!.settingsUsed
    if (task.plan?.preset !== night.id || used.floor !== 45 || used.cost_index !== 0.2 || used.reserve_at_b !== 20 || used.threat_buffer !== 1000) {
      throw new Error(`plan ${JSON.stringify(task.plan)} used ${JSON.stringify(used)}`)
    }
    const [from, to] = task.route!.points
    if (to.at?.latDeg !== 31.07 || to.at.altM !== from.at?.altM || !(to.airspeedMps > 50)) throw new Error(`route ${JSON.stringify(task.route!.points)}`)
    pass(`an order naming it reaches ALPHA-1's node with its plan, routed direct at ${Math.round(to.at.altM)} m and ${to.airspeedMps.toFixed(1)} m/s; floor 45, reserve 20, threat buffer 1000 from Contested`)

    const typo = await order({ preset: 'range', settings: { flor: 100 }, choices: {} }).then(
      () => null,
      (e: unknown) => String(e),
    )
    if (!typo?.includes('Unknown setting: flor')) throw new Error(`typo: ${typo ?? 'accepted'}`)
    pass('a typo in a setting is refused, by name')

    const old = await order()
    const auto = await until('the older order', 20_000, () => {
      const t = a.tasks.get(old)
      return t?.route ? t : undefined
    })
    if (auto.plan?.preset !== 'auto' || auto.route?.preset !== 'range') throw new Error(`older order: ${JSON.stringify(auto.plan)} ${auto.route?.preset}`)
    pass('an order with no plan, as from an older client, is Auto, and planned as Range with nothing in the way')

    console.log(`sim:route: ${step} checks pass`)
  } finally {
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e) => {
    console.error('FAIL', e instanceof Error ? e.message : e)
    process.exit(1)
  },
)
