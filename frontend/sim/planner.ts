import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToHeld } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { tmpdir } from './scratch'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:planner` (PLANNER_PROCESS_PLAN.md): the route planner in its own process, on a mesh of its own
 * (7340-7342, 7344-7345): a terrain store `store-p`, ALPHA-1's node, and three operator nodes alike but for how they
 * plan: `ops-p` in a planner process (the default), `ops-i` in its own (`--planner inline`), `ops-m` in a planner
 * process held to 48 MB. A route asked of ops-p and of ops-i is the same route. ALPHA-1's order is planned by its
 * node's planner process. ops-p's planner killed mid-plan: the answer says so, the node keeps answering, and the next
 * route comes from a new planner. ops-m's planner runs out of memory: said, and ops-m keeps answering. `KEEP=1` leaves
 * the mesh running.
 */

declare const process: { env: Record<string, string | undefined>; platform: string; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)
const east = (lat: number, lon: number, m: number) => ({ latDeg: lat, lonDeg: lon + m / (111_320 * Math.cos((lat * Math.PI) / 180)) })

/** The planner processes a node started, found by its database's name in their command lines; killed when `kill`. */
function planners(node: string, kill: boolean): number {
  // Its path may hold spaces ("D:\Command and Control\..."), and Windows quotes it.
  const pattern = `planner --db .*${node}\\.db`
  if (process.platform !== 'win32') {
    const r = spawnSync(kill ? 'pkill' : 'pgrep', [...(kill ? ['-9'] : []), '-f', pattern], { encoding: 'utf8' })
    return r.status === 0 ? 1 : 0
  }
  const act = kill ? '$p | % { Stop-Process -Id $_.ProcessId -Force }; ' : ''
  const r = spawnSync('powershell', ['-NoProfile', '-Command', `$p = @(Get-CimInstance Win32_Process | ? { $_.CommandLine -match '${pattern}' }); ${act}$p.Count`], { encoding: 'utf8' })
  return Number(r.stdout.trim()) || 0
}

async function main() {
  const sources = mkdtempSync(join(tmpdir(), 'c2-planner-src-'))
  const toml = readFileSync('../node/sources/terrain.toml', 'utf8').replace(/^held = .*$/m, 'held = [{ name = "Haouz", south = 30.75, north = 32.75, west = -9.25, east = -6.75 }]')
  writeFileSync(join(sources, 'terrain.toml'), toml)
  const vehicles = ['--vehicles', '../node/vehicles']
  const mesh = await startMesh([
    { id: 'store-p', role: 'gateway', port: 7340, zenoh: 7710, args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'] },
    { id: 'asset-p', role: 'asset', port: 7341, zenoh: 7711, assets: ['ALPHA-1'], args: vehicles },
    { id: 'ops-p', role: 'operator', port: 7342, zenoh: 7712, args: vehicles },
    { id: 'ops-i', role: 'operator', port: 7344, zenoh: 7714, args: [...vehicles, '--planner', 'inline'] },
    { id: 'ops-m', role: 'operator', port: 7345, zenoh: 7715, args: [...vehicles, '--planner-mb', '48'] },
  ])
  try {
    const client = async (port: number) => {
      const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'planner' })
      await c.connect()
      return c
    }
    const ops = await client(7342)
    const entities = new Map<string, Entity>()
    const tasks = new Map<string, Task>()
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    ops.onTask = (_t, t) => tasks.set(t.taskId, t)
    await ops.subscribe({ templates: [Template.ASSET, Template.NODE], tasks: true })
    const inline = await client(7344)
    const small = await client(7345)
    const alphaId = idOf('ALPHA-1')
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    const terrain = (node: string) => entityToHeld(entities.get(`node-${node}`) ?? ({} as Entity))?.sources.find((s) => s.sourceId === 'src-terrain')
    const whole = (node: string) => {
      const s = terrain(node)
      return s && s.wanted > 0 && s.held === s.wanted && !s.nextEdition ? s : undefined
    }
    const route = (c: NodeClient, m: number) => c.query({ body: { case: 'planRoute', value: { assetId: alphaId, to: east(alpha.lat, alpha.lon, m) } } }).then((r) => r.route!)

    // 1. Both operator nodes holding the same terrain: the same route, from a planner process and in place.
    await until('ALPHA-1 on the operator node', 30_000, () => entities.get(alphaId))
    await until('ops-p and ops-i on the same terrain, whole', 600_000, () => {
      const p = whole('ops-p')
      const i = whole('ops-i')
      return p && i && p.edition === i.edition && p.held === i.held ? p : undefined
    })
    const [viaProcess, inPlace] = await Promise.all([route(ops, -30_000), route(inline, -30_000)])
    const same =
      viaProcess.points.length > 1 &&
      viaProcess.points.length === inPlace.points.length &&
      Math.abs((viaProcess.cost?.total ?? 0) - (inPlace.cost?.total ?? 0)) < 1e-9 &&
      // The safe altitude under each point is read from the terrain: a planner without it would differ here.
      viaProcess.points.every(
        (p, k) =>
          Math.abs(p.at!.latDeg - inPlace.points[k].at!.latDeg) < 1e-9 &&
          Math.abs(p.at!.lonDeg - inPlace.points[k].at!.lonDeg) < 1e-9 &&
          Math.abs(p.at!.altM - inPlace.points[k].at!.altM) < 1e-6 &&
          Math.abs(p.minSafeAltM - inPlace.points[k].minSafeAltM) < 1e-6,
      )
    const safe = (r: typeof viaProcess) => r.points.map((p) => p.minSafeAltM.toFixed(0)).join('/')
    if (!same) throw new Error(`the routes differ: process ${viaProcess.points.length} points, cost ${viaProcess.cost?.total}, safe ${safe(viaProcess)} m; in place ${inPlace.points.length}, ${inPlace.cost?.total}, ${safe(inPlace)} m`)
    pass(`a route 30 km west from ops-p's planner process and from ops-i in place: the same, ${viaProcess.points.length} points, cost ${viaProcess.cost!.total.toFixed(1)}, safe altitudes ${safe(viaProcess)} m`)

    // 2. ALPHA-1's order, planned by its own node's planner process.
    const id = String(await ops.request({ case: 'createTask', value: { assigneeId: alphaId, spec: { spec: { case: 'moveTo', value: { point: east(alpha.lat, alpha.lon, -8_000) } } }, confirmNotReady: true } }))
    const planned = await until("ALPHA-1's order with its route", 120_000, () => {
      const t = tasks.get(id)
      return t?.route && t.route.points.length > 1 ? t.route : undefined
    })
    if (!planners('asset-p', false)) throw new Error("no planner process found for ALPHA-1's node")
    pass(`ALPHA-1's order planned on its node, by its planner process: ${planned.points.length} points${process.env.C2_EDGE_BIN ? ' (its node on the edge build)' : ''}`)
    await ops.request({ case: 'cancelTask', value: { taskId: id } }).catch(() => {})

    // 3. ops-p's planner killed mid-plan: said in the answer; the node answers on, and the next route comes from a
    // new planner.
    const long = route(ops, -150_000).then(
      (r) => ({ ok: true as const, r }),
      (e: Error) => ({ ok: false as const, why: e.message }),
    )
    await new Promise((r) => setTimeout(r, 1_500))
    if (!planners('ops-p', true)) throw new Error('no planner process found for ops-p')
    const got = await long
    const why = got.ok ? got.r.note : got.why
    if (!/planner stopped/.test(why)) throw new Error(`killed mid-plan, the answer: ${got.ok ? `a route, ${got.r.points.length} points, "${got.r.note}"` : why}`)
    const again = await route(ops, -30_000)
    if (again.points.length < 2) throw new Error(`no route after the restart: ${again.note}`)
    pass(`ops-p's planner killed mid-plan: "${why}"; ops-p answers on, and a new planner gives the next route (${again.points.length} points)`)

    // 4. ops-m's planner held to 48 MB runs out: said, and ops-m keeps answering.
    const out = await route(small, -150_000).then(
      (r) => r.note,
      (e: Error) => e.message,
    )
    if (!/planner stopped/.test(out)) throw new Error(`ops-m at 48 MB: "${out}"`)
    // Answering: a query for no asset is refused at once, by the node itself.
    const answer = small.query({ body: { case: 'planRoute', value: { assetId: 'nobody', to: east(alpha.lat, alpha.lon, -1_000) } } }).then(
      () => 'a route',
      (e: Error) => e.message,
    )
    const said = await Promise.race([answer, new Promise<string>((r) => setTimeout(() => r(''), 10_000))])
    if (!said) throw new Error('ops-m stopped answering')
    pass(`ops-m's planner held to 48 MB: "${out}"; ops-m keeps answering`)
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
}

main().then(
  () => {
    console.log('sim:planner passed')
    if (!process.env.KEEP) process.exit(0)
  },
  (e: Error) => {
    console.error(`sim:planner FAILED: ${e.message}`)
    process.exit(1)
  },
)
