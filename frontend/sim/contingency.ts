import { spawn, type ChildProcess } from 'node:child_process'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import type { Alert } from '../src/gen/c2/v1alpha/alert_pb'
import { ContingencyAction, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { planToProto, zoneToEntity } from '../src/proto/convert'
import { idOf, sleep, startMesh, until, type Mesh } from './testMesh'

/**
 * The contingency drill, on a mesh of its own (ports 7280-7284): an operator's node, BRAVO-2's node, and BRAVO-2's
 * flight controller (`mcu-sitl-quadcopter`, its firmware on this PC) under it. `npm run sim:contingency`.
 *
 * Phase 7 (HARDWARE_PLAN step 6), as it was: with no route held, BRAVO-2 sent away, its node killed: the flight
 * controller flies the armed Return on its own, is still in it when its node is back, orders wait for a resume.
 *
 * Step 7.2 (ROUTE_PLANNING_PLAN): an order past a keep-out's edge, the route and its guard data held ("Guarding:
 * route, fences, terrain, fuel to site"). Pushed straight at the keep-out by its planner, the flight controller's
 * fence monitor trips and turns away, an alert says so, and the node plans again from where it is; pushed again,
 * "Planner and monitor disagree". Then flown along the route and its node killed: the flight controller flies the
 * rest of the route past the fence's edge without a trip, then its way out, and lands, never inside the keep-out
 * (its own log, once a second, is the witness).
 *
 * `C2_NODE_BIN` and `C2_MCU_BIN` use other builds (the firmware's from `firmware\build.cmd`); `KEEP=1` leaves it all up.
 */

declare const process: { env: Record<string, string | undefined>; platform: string; exit(code?: number): never }

const EXE = process.platform === 'win32' ? '.exe' : ''
const MCU_BIN = process.env.C2_MCU_BIN ?? `../firmware/build/host/mcu-sitl-quadcopter${EXE}`
const MCU_PORT = 7284
// BRAVO-2's home, where the demo has it but lower: a test mesh holds no terrain, so the planner flies at its own
// levels over sea-level ground (2,500 m); a home at 2,430 m puts them inside the quadcopter's 400 m envelope. The
// flight controller's frame is metres east, north and up from here.
const HOME = { lat: 31.0536, lon: -7.9018, hae: 2430 }
const M_LAT = 111_132.92
const M_LON = 111_412.84 * Math.cos((HOME.lat * Math.PI) / 180)
const geo = (e: number, n: number) => ({ latDeg: HOME.lat + n / M_LAT, lonDeg: HOME.lon + e / M_LON })
const enu = (lat: number, lon: number) => ({ e: (lon - HOME.lon) * M_LON, n: (lat - HOME.lat) * M_LAT })
// The keep-out, in the flight controller's frame.
const BOX = { e0: 300, n0: 100, e1: 700, n1: 400 }
const inBox = (p: { e: number; n: number }) => p.e > BOX.e0 && p.e < BOX.e1 && p.n > BOX.n0 && p.n < BOX.n1
const CRUISE_U = 120

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

/** What the flight controller says of itself once a second. */
interface Line {
  t: number
  e: number
  n: number
  u: number
  contingency: string
  recovery: string
}
function startMcu(): { child: ChildProcess; lines: Line[]; trips: string[] } {
  const lines: Line[] = []
  const trips: string[] = []
  const child = spawn(MCU_BIN, ['--port', String(MCU_PORT), '--battery', '64', '--start-alt', String(CRUISE_U)])
  let rest = ''
  child.stdout!.on('data', (d: Buffer) => {
    rest += d.toString()
    const parts = rest.split('\n')
    rest = parts.pop()!
    for (const l of parts) {
      if (l.includes('TRIP')) {
        trips.push(l.trim())
        continue
      }
      const m = /e\s+(-?[\d.]+)\s+n\s+(-?[\d.]+)\s+u\s+(-?[\d.]+)/.exec(l)
      if (!m) continue
      lines.push({
        t: Date.now(),
        e: +m[1],
        n: +m[2],
        u: +m[3],
        contingency: /CONTINGENCY (\w+)/.exec(l)?.[1] ?? 'none',
        recovery: /recovery (\S+)/.exec(l)?.[1] ?? 'none',
      })
    }
  })
  return { child, lines, trips }
}

async function main() {
  const mcu = startMcu()
  let mesh: Mesh | null = null
  try {
    mesh = await startMesh([
      { id: 'ops-c', role: 'operator', port: 7280, zenoh: 7281 },
      {
        id: 'asset-c',
        role: 'asset',
        port: 7282,
        zenoh: 7283,
        assets: ['BRAVO-2'],
        args: ['--vehicles', '../node/vehicles', '--mcu', `tcp:127.0.0.1:${MCU_PORT}`, '--mcu-asset', 'a2', '--mcu-home', `${HOME.lat},${HOME.lon},${HOME.hae}`, '--mcu-vehicle', 'quadcopter'],
      },
    ])
    await drill(mesh, mcu)
    console.log('contingency drill passed')
  } finally {
    // KEEP=1 leaves the mesh and the flight controller up afterwards, for a look in the browser (?node=7280).
    if (process.env.KEEP) await new Promise(() => {})
    await mesh?.stop()
    mcu.child.kill()
  }
}

async function drill(mesh: Mesh, mcu: ReturnType<typeof startMcu>) {
  const id = idOf('BRAVO-2')
  const entities = new Map<string, Entity>()
  const tasks = new Map<string, PbTask>()
  const alerts = new Map<string, Alert>()
  const ops = new NodeClient('ws://localhost:7280/api', { role: ClientRole.OPERATOR, name: 'contingency' })
  ops.onEntity = (type, e) => (type === EventType.DELETED ? entities.delete(e.entityId) : entities.set(e.entityId, e))
  ops.onTask = (_type, t) => tasks.set(t.taskId, t)
  ops.onAlert = (_type, a) => alerts.set(a.alertId, a)
  await ops.connect()
  await ops.subscribe({ templates: [Template.ASSET, Template.GEO], tasks: true, alerts: true })
  const bravo = () => entities.get(id)
  const here = () => mcu.lines[mcu.lines.length - 1]
  const fromHome = () => Math.hypot(here()?.e ?? 1e9, here()?.n ?? 1e9)

  // The planner's stand-in on BRAVO-2's own node: setpoints, as the simulation sends them.
  let planner: NodeClient | null = null
  const plannerUp = async () => {
    planner = new NodeClient('ws://localhost:7282/api', { role: ClientRole.WORKLOAD, name: 'drill-planner' })
    await planner.connect()
  }
  const goTo = (e: number, n: number, speed = 15) =>
    planner
      ?.request({ case: 'sendSetpoint', value: { entityId: id, mode: 2, position: { ...geo(e, n), altHaeM: HOME.hae + CRUISE_U }, speedLimitMps: speed, validForMs: 1500 } })
      .catch(() => {})
  const killNode = async () => {
    planner?.close()
    planner = null
    mesh.kill('asset-c')
    await sleep(500)
  }
  const restartNode = async () => {
    const since = Date.now()
    await mesh.start('asset-c')
    await plannerUp()
    await until('BRAVO-2 heard again', 60_000, () => bravo()?.autopilot?.connected && Number(bravo()!.provenance?.sourceUpdateTime?.physicalMs ?? 0n) > since)
  }

  await plannerUp()
  await until('BRAVO-2 flown and connected', 60_000, () => bravo()?.autopilot?.connected && mcu.lines.length > 0)
  pass(`BRAVO-2 is flown by its flight controller on a mesh of its own, ${Math.round(here().u)} m over home`)

  // --- Phase 7: no route held, the armed Return. ---
  // Once its firmware has said which it is, the node passes the arming on.
  const armBy = Date.now() + 20_000
  while (bravo()?.autopilot?.armed !== ContingencyAction.RETURN) {
    if (Date.now() > armBy) throw new Error("Return not armed")
    await ops.request({ case: 'setContingency', value: { entityId: id, action: ContingencyAction.RETURN } }).catch(() => {})
    await sleep(1000)
  }
  if (bravo()?.autopilot?.guarding.includes('route')) throw new Error(`a route held with no order: "${bravo()?.autopilot?.guarding}"`)
  let beat = setInterval(() => void goTo(-420, 420), 400)
  await until('BRAVO-2 400 m out', 90_000, () => fromHome() > 400)
  clearInterval(beat)
  await killNode()
  await until('the flight controller in Return', 5_000, () => here().contingency === 'return')
  pass(`no route held, its node killed ${Math.round(fromHome())} m out: the flight controller flies the armed Return`)
  await restartNode()
  await until('Return reported', 10_000, () => bravo()?.autopilot?.contingency === ContingencyAction.RETURN)
  await until('home', 120_000, () => fromHome() < 30)
  const refused = await ops
    .request({ case: 'createTask', value: { assigneeId: id, spec: { spec: { case: 'moveTo', value: { point: geo(500, 0) } } } } })
    .then(
      () => 'taken',
      (e: unknown) => (e instanceof Error ? e.message : String(e)),
    )
  if (refused !== 'Contingency active: resume first') throw new Error(`an order during the contingency: ${refused}`)
  await ops.request({ case: 'resumeMission', value: { entityId: id } })
  await until('resumed', 10_000, () => bravo()?.autopilot?.contingency === ContingencyAction.UNSPECIFIED)
  pass('its node back, it is home and still in Return; an order waits for a resume; resumed')

  // --- Step 7.2: a route past a keep-out's edge. ---
  const corners = [
    [BOX.e0, BOX.n0],
    [BOX.e1, BOX.n0],
    [BOX.e1, BOX.n1],
    [BOX.e0, BOX.n1],
  ].map(([e, n]) => {
    const g = geo(e, n)
    return { lat: g.latDeg, lon: g.lonDeg }
  })
  await ops.request({ case: 'publishEntity', value: { entity: zoneToEntity({ id: 'zone-drill-72', name: 'NO-FLY', kind: 'keepOut', shape: { polygon: corners } }) } })
  await until('NO-FLY on the asset node', 10_000, () => entities.get('zone-drill-72'))
  await sleep(2000)
  const B = { e: 1000, n: 250 }
  // Its buffer round keep-outs brought in to 30 m, to pass close by the edge (Range keeps 500 m).
  const plan = planToProto({ preset: 'range', settings: { zone_buffer: 30, zone_soft_band: 50 }, choices: {} })
  const taskId = String(await ops.request({ case: 'createTask', value: { assigneeId: id, spec: { spec: { case: 'moveTo', value: { point: geo(B.e, B.n) } } }, plan } }))
  const routeOf = () => tasks.get(taskId)?.route
  const planned = await until('the order planned', 60_000, () => ((routeOf()?.points.length ?? 0) >= 2 ? routeOf() : undefined))
  const pts = planned.points.map((p) => enu(p.at!.latDeg, p.at!.lonDeg))
  for (let i = 1; i < pts.length; i++) {
    for (let k = 0; k <= 20; k++) {
      const x = { e: pts[i - 1].e + ((pts[i].e - pts[i - 1].e) * k) / 20, n: pts[i - 1].n + ((pts[i].n - pts[i - 1].n) * k) / 20 }
      if (inBox(x)) throw new Error(`the route goes through NO-FLY at ${Math.round(x.e)}, ${Math.round(x.n)}`)
    }
  }
  const guarding = await until('the guard data held', 30_000, () => {
    const g = bravo()?.autopilot?.guarding ?? ''
    return g.startsWith('route, fences, terrain') ? g : undefined
  })
  const way = planned.stored.find((s) => s.kind === 'lost_link') ?? planned.stored.find((s) => s.kind === 'back')
  pass(
    `an order past NO-FLY's edge: ${pts.length} points round it (${pts.map((p) => `${Math.round(p.e)},${Math.round(p.n)}`).join(' ')}), ${way ? `${way.kind} stored` : 'no way out stored'}; the firmware line "Guarding: ${guarding}"`,
  )

  // Pushed straight at the keep-out: the fence monitor turns it away, says so, and the node plans again.
  const tripAlert = (n: number) =>
    [...alerts.values()].filter((a) => a.subjectId === id && a.alertId.startsWith('guard-')).sort((a, b) => a.alertId.localeCompare(b.alertId))[n - 1]
  // The recovery ends when the node's new route is held: the trip's alert clears.
  const replanned = (n: number) =>
    until(`trip ${n} over, re-planned`, 90_000, () => tripAlert(n)?.clearedTime).catch((e: unknown) => {
      throw new Error(`${e instanceof Error ? e.message : e}; the order says "${tasks.get(taskId)?.note}"; the flight controller: ${JSON.stringify(here())} ${mcu.trips.join(' | ')}`)
    })
  beat = setInterval(() => void goTo(500, 250), 400)
  const first = await until('a trip alert', 90_000, () => tripAlert(1))
  clearInterval(beat)
  if (first.rule !== 'Approaching NO-FLY · turning away') throw new Error(`the alert says "${first.rule}"`)
  await replanned(1)
  if (mcu.lines.some(inBox)) throw new Error('inside NO-FLY')
  pass(`pushed at NO-FLY: "${first.rule}", turned back short of it; the node planned again ("${tasks.get(taskId)?.note}") and the alert cleared`)
  beat = setInterval(() => void goTo(500, 250), 400)
  await until('a second trip', 90_000, () => tripAlert(2))
  clearInterval(beat)
  const disagree = await until('the disagreement', 10_000, () => alerts.get(`disagree-${id}`))
  if (disagree.rule !== 'Planner and monitor disagree' || mcu.lines.some(inBox)) throw new Error(`"${disagree.rule}"`)
  pass(`pushed again: a second trip, and "${disagree.rule}" (${disagree.detail})`)
  await replanned(2)

  // Flown along the route, then its node killed: the flight controller carries on alone.
  const route = () => (routeOf()?.points ?? []).map((p) => enu(p.at!.latDeg, p.at!.lonDeg))
  let next = 1
  beat = setInterval(() => {
    const r = route()
    while (next < r.length - 1 && Math.hypot(r[next].e - here().e, r[next].n - here().n) < 30) next++
    if (r[next]) void goTo(r[next].e, r[next].n)
  }, 400)
  const tripsBefore = mcu.trips.length
  await sleep(12_000)
  clearInterval(beat)
  const at = here()
  await killNode()
  await until('flying the route alone', 5_000, () => here().contingency === 'route')
  pass(`flown along the route, its node killed at ${Math.round(at.e)}, ${Math.round(at.n)}: the flight controller flies the route alone`)
  const nearB = await until('at B', 240_000, () => (Math.hypot(here().e - B.e, here().n - B.n) < 40 ? here() : undefined)).catch((e: unknown) => {
    const r = (routeOf()?.points ?? []).map((p) => ({ ...enu(p.at!.latDeg, p.at!.lonDeg), msl: p.at!.altM }))
    throw new Error(`${e instanceof Error ? e.message : e}; route ${JSON.stringify(r.map((p) => [Math.round(p.e), Math.round(p.n), Math.round(p.msl)]))}; last ${JSON.stringify(mcu.lines.slice(-3))}; ${mcu.trips.join(' | ')}`)
  })
  pass(`past NO-FLY's edge to B (${Math.round(nearB.e)}, ${Math.round(nearB.n)}) on its own`)
  await until('down at the end of its way out', 400_000, () => here().contingency === 'land' && here().u < 1)
  const end = here()
  const flown = mcu.lines.filter((l) => l.t >= at.t)
  if (flown.some(inBox)) throw new Error('inside NO-FLY on its own')
  if (mcu.trips.length !== tripsBefore) throw new Error(`tripped on its own: ${mcu.trips.slice(tripsBefore).join('; ')}`)
  pass(`then its way out, and down at its end (${Math.round(end.e)}, ${Math.round(end.n)}); ${flown.length} positions alone, none inside NO-FLY, no trip`)

  await restartNode()
  const ap = await until('the operator sees it', 20_000, () => (bravo()?.autopilot?.contingency === ContingencyAction.LAND ? bravo()!.autopilot : undefined))
  pass(`its node back: the operator sees it down and still in its contingency (Land), guarding "${ap.guarding}"`)
  ops.close()
}

main()
  .then(() => process.exit(0))
  .catch((e) => {
    console.error(`contingency drill FAILED at step ${step + 1}: ${e instanceof Error ? e.message : e}`)
    process.exit(1)
  })
