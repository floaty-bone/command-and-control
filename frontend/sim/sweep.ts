import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { planToProto, sweepFromProto } from '../src/proto/convert'
import { idOf, startMesh, until } from './testMesh'

/**
 * Sweeps (ROUTE_PLANNING_PLAN step 4.4) across a mesh of its own: an operator and ALPHA-1's node (ports 7290-7292,
 * apart from `sim:route`'s): `npm run sim:sweep`. An order is planned with its binding limits; its plan swept over the
 * cost index on the operator's node gives a time–fuel frontier, faster for more fuel; two axes plan every point.
 * `C2_NODE_BIN` uses another build; `KEEP=1` leaves the mesh up afterwards, for a look in the browser (`?node=7290`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function main() {
  const mesh = await startMesh([
    { id: 'ops-s', role: 'operator', port: 7290, zenoh: 7293 },
    { id: 'asset-s', role: 'asset', port: 7291, zenoh: 7294, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const entities = new Map<string, Entity>()
    const tasks = new Map<string, PbTask>()
    const c = new NodeClient('ws://localhost:7290/api', { role: ClientRole.OPERATOR, name: 'sweep-a' })
    c.onEntity = (_type, e) => entities.set(e.entityId, e)
    c.onTask = (_type, t) => tasks.set(t.taskId, t)
    await c.connect()
    await c.subscribe({ templates: [Template.ASSET], tasks: true })
    const alpha = idOf('ALPHA-1')
    await until('ALPHA-1', 20_000, () => entities.get(alpha))
    const to = { latDeg: 31.72, lonDeg: -7.35 }
    const plan = { preset: 'range', settings: {}, choices: {} }
    const id = await c.request({ case: 'createTask', value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: to } } }, plan: planToProto(plan) } })
    const task = await until('the order planned', 60_000, () => {
      const t = tasks.get(id)
      return t?.route?.points.length ? t : undefined
    })
    const r = task.route!
    pass(`an order planned: ${Math.round(r.cost!.timeS / 60)} min, ${r.cost!.fuelUsed.toFixed(2)} kg; binding ${r.binding.map((b) => `${b.setting} ${b.where}`).join('; ') || 'none'}; options ${r.options.map((o) => `${o.label} (${o.binding.length})`).join(', ')}`)

    const ask = (axes: { setting: string; from: number; to: number; steps: number }[]) =>
      c.query({ body: { case: 'planSweep', value: { assetId: alpha, to, plan: planToProto(plan), axes } } }).then((x) => sweepFromProto(x.sweep!))
    const s = await ask([{ setting: 'cost_index', from: 0, to: 5, steps: 6 }])
    const front = [...s.routes].sort((x, y) => x.cost!.timeS - y.cost!.timeS)
    if (s.points !== 6 || s.routes.length < 2) throw new Error(`sweep: ${s.points} points, ${s.routes.length} kept, ${s.note}`)
    if (!front.every((o, i) => i === 0 || o.cost!.fuelUsed < front[i - 1].cost!.fuelUsed)) throw new Error(`not a frontier: ${front.map((o) => [o.cost!.timeS, o.cost!.fuelUsed])}`)
    if (!s.routes.every((o) => o.points.length > 1 && 'cost_index' in o.settings && o.cost!.terms.fuel > 0)) throw new Error('a kept route without its points, settings or terms')
    pass(`the cost index swept 0–5 in 6: ${s.routes.length} routes kept (${s.dominated.length} beaten), ${front.map((o) => `${o.label} ${Math.round(o.cost!.timeS)} s ${o.cost!.fuelUsed.toFixed(2)} kg`).join(' · ')}; ${(s.ms / 1000).toFixed(1)} s`)

    const two = await ask([
      { setting: 'floor', from: 300, to: 900, steps: 3 },
      { setting: 'cost_index', from: 0, to: 2, steps: 3 },
    ])
    if (two.points !== 9 || two.routes.length + two.dominated.length + two.failed !== 9) throw new Error(`two axes: ${JSON.stringify({ ...two, routes: two.routes.length, dominated: two.dominated.length })}`)
    pass(`floor and cost index swept, 9 points: ${two.routes.length} kept, ${two.dominated.length} beaten, ${two.failed} with no route; ${(two.ms / 1000).toFixed(1)} s`)

    const bad = await ask([{ setting: 'cost_index', from: 0, to: 5, steps: 26 }]).then(
      () => null,
      (e: unknown) => String(e),
    )
    if (!bad?.includes('at most 25')) throw new Error(`26 points: ${bad ?? 'accepted'}`)
    pass('26 points are refused: at most 25')
    console.log('sim:sweep passed')
    if (process.env.KEEP) await new Promise(() => {})
  } finally {
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(e)
    process.exit(1)
  },
)
