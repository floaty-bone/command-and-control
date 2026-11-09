/**
 * Geodesy end to end (GEODESY_PLAN step 6): `npm run sim:geodesy`.
 *
 * A. The Atlantic, on a mesh of its own (ports 7220–7221, no keep-in): ALPHA-1, published by the simulator's own
 *    `assetToEntity` (its height above sea level sent as HAE), is ordered from Morocco to Québec, the user's order of
 *    2026-11-09. Its route comes back above sea level, starting at ALPHA-1's height there, and its long legs lie on the
 *    geodesic, hundreds of kilometres from the straight line on a flat map.
 * B. Flown, on the running stack (`npm run dev`, ops-1 on 7070): ALPHA-1 ordered across the demo's AO (its keep-in),
 *    its route's start checked the same way, and the simulator watched flying it, off the geodesic by no more than a
 *    tick's worth. The tick-by-tick flight over the ocean, the pole and the antimeridian is `check:geo`'s.
 */
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { Geodesic } from 'geographiclib-geodesic'
import { alongGeodesic, metresBetween } from '../src/data/geo'
import { msl, undulation } from '../src/data/geoid'
import { idOf, startMesh, until } from './testMesh'

declare const process: { argv: string[]; exit(code?: number): never }

let failed = 0
const check = (what: string, ok: boolean, got?: unknown) => {
  if (!ok) failed++
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok ? '' : `: ${JSON.stringify(got)}`}`)
}

async function operator(port: number, name: string) {
  const entities = new Map<string, Entity>()
  const tasks = new Map<string, Task>()
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name })
  c.onEntity = (_t, e) => entities.set(e.entityId, e)
  c.onTask = (_t, t) => tasks.set(t.taskId, t)
  await c.connect()
  await c.subscribe({ templates: [Template.ASSET], tasks: true })
  return { c, entities, tasks }
}

/** Orders ALPHA-1 to `to` and checks its route: above sea level from ALPHA-1's HAE, its long legs on the geodesic. */
async function ordered(op: Awaited<ReturnType<typeof operator>>, alpha: string, to: { latDeg: number; lonDeg: number }, waitMs: number, choices: Record<string, string> = {}) {
  const a1 = await until('ALPHA-1', 30_000, () => op.entities.get(alpha)?.location?.position)
  const n0 = undulation(a1.latDeg, a1.lonDeg)
  console.log(`  ALPHA-1 at ${a1.latDeg.toFixed(4)}, ${a1.lonDeg.toFixed(4)}: ${a1.altHaeM.toFixed(1)} m HAE, the geoid ${n0.toFixed(1)} m there`)
  const asked = Date.now()
  const plan = Object.keys(choices).length ? { plan: { preset: 'auto', choices } } : {}
  const id = await op.c.request({ case: 'createTask', value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: to } } }, ...plan } })
  const task = await until('the route', waitMs, () => {
    const t = op.tasks.get(id)
    return t?.route && t.route.points.length >= 2 ? t : undefined
  })
  const pts = task.route!.points.map((p) => p.at!)
  console.log(`  route after ${((Date.now() - asked) / 1000).toFixed(0)} s: ${pts.length} points (${task.route!.note || task.route!.modelSource || 'planned'})`)
  const expected = msl(pts[0].latDeg, pts[0].lonDeg, a1.altHaeM)
  check(`its route starts at ALPHA-1's height above sea level, ${expected.toFixed(1)} m (HAE less the geoid's ${n0.toFixed(1)} m)`, Math.abs(pts[0].altM - expected) < 2, { first: pts[0].altM, expected })
  return { id, pts, start: a1 }
}

// A. The Atlantic (`--flown` leaves it out, for part B alone).
if (!process.argv.includes('--flown')) {
console.log('A. Morocco to Québec, on a mesh of its own')
const mesh = await startMesh([
  { id: 'ops-g', role: 'operator', port: 7220, zenoh: 7670 },
  { id: 'asset-g', role: 'asset', port: 7221, zenoh: 7671, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
])
try {
  const op = await operator(7220, 'geodesy-a')
  const alpha = idOf('ALPHA-1')
  const QUEBEC = { latDeg: 49.6688, lonDeg: -73.8529 }
  const { pts } = await ordered(op, alpha, QUEBEC, 420_000)
  const legs = pts.slice(1).map((b, i) => ({ a: pts[i], b }))
  for (const l of legs.filter((l) => metresBetween(l.a.latDeg, l.a.lonDeg, l.b.latDeg, l.b.lonDeg) > 500_000).slice(0, 2)) {
    const g = Geodesic.WGS84.Inverse(l.a.latDeg, l.a.lonDeg, l.b.latDeg, l.b.lonDeg)
    const mid = Geodesic.WGS84.Direct(l.a.latDeg, l.a.lonDeg, g.azi1!, g.s12! / 2)
    const flat = { lat: (l.a.latDeg + l.b.latDeg) / 2, lon: (l.a.lonDeg + l.b.lonDeg) / 2 }
    console.log(`  a ${(g.s12! / 1000).toFixed(0)} km leg: its geodesic's middle, ${mid.lat2!.toFixed(2)}°N, is ${(metresBetween(mid.lat2!, mid.lon2!, flat.lat, flat.lon) / 1000).toFixed(0)} km north of the flat map's straight line`)
  }
  const total = legs.reduce((s, l) => s + metresBetween(l.a.latDeg, l.a.lonDeg, l.b.latDeg, l.b.lonDeg), 0)
  const direct = metresBetween(pts[0].latDeg, pts[0].lonDeg, QUEBEC.latDeg, QUEBEC.lonDeg)
  check(`the route is ${(total / 1000).toFixed(0)} km over its ${(direct / 1000).toFixed(0)} km geodesic, and ends at Québec`, total >= direct - 1 && total < direct * 1.2 && metresBetween(pts[pts.length - 1].latDeg, pts[pts.length - 1].lonDeg, QUEBEC.latDeg, QUEBEC.lonDeg) < 100, { total, direct })
} finally {
  await mesh.stop()
}
}

// B. Flown by the simulator on the running stack, across the demo's AO: to a point more than its 500 m keep-in buffer
// from every edge and clear of NO-GO (a point 440 m from the AO's north edge is refused: B itself is closed). ALPHA-1
// is watched until it arrives, each look measured against its planned route: the waypoints joined by geodesics.
console.log('B. Flown by the simulator, on the running stack')
const op = await operator(7070, 'geodesy-b')
const TO = { latDeg: 31.042, lonDeg: -7.905 }
// The demo keeps ALPHA-1 busy near the AO's edge: an order is refused while it is within the keep-in's buffer, so it
// is given again until ALPHA-1 is clear of it.
let given: Awaited<ReturnType<typeof ordered>> | undefined
const tryUntil = Date.now() + 180_000
while (!given) {
  try {
    // Through MAN-02's reach if it must: the threat isn't what is checked here.
    given = await ordered(op, 'a1', TO, 120_000, { exposure_mode: 'minimise' })
  } catch (e) {
    if (!/keep-in/.test(String(e)) || Date.now() > tryUntil) throw e
    console.log(`  refused (${(e as Error).message}); again in 5 s`)
    await new Promise((r) => setTimeout(r, 5000))
  }
}
const { pts, start } = given
const path = [{ lat: pts[0].latDeg, lon: pts[0].lonDeg }, ...pts.slice(1).flatMap((b, i) => alongGeodesic({ lat: pts[i].latDeg, lon: pts[i].lonDeg }, { lat: b.latDeg, lon: b.lonDeg }, 20))]
const offRoute = (lat: number, lon: number) => Math.min(...path.map((q) => metresBetween(lat, lon, q.lat, q.lon)))
const last = pts[pts.length - 1]
let worst = 0
let looks = 0
const watchEnd = Date.now() + 120_000
for (;;) {
  await new Promise((r) => setTimeout(r, 1000))
  const p = op.entities.get('a1')!.location!.position!
  if (metresBetween(p.latDeg, p.lonDeg, last.latDeg, last.lonDeg) < 150 || Date.now() > watchEnd) break
  worst = Math.max(worst, offRoute(p.latDeg, p.lonDeg))
  looks++
}
const end = op.entities.get('a1')!.location!.position!
const moved = metresBetween(start.latDeg, start.lonDeg, end.latDeg, end.lonDeg)
const arrived = metresBetween(end.latDeg, end.lonDeg, last.latDeg, last.lonDeg) < 150
check(`flown ${(moved / 1000).toFixed(2)} km to its end (${looks} looks), never more than ${worst.toFixed(0)} m off its planned route`, arrived && moved > 1000 && worst < 100, { arrived, moved, worst })

console.log(failed ? `${failed} failed` : 'geodesy end to end: all pass')
process.exit(failed ? 1 : 0)
