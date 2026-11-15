import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, LinkClass } from '../src/gen/c2/v1alpha/api_pb'
import type { Alert } from '../src/gen/c2/v1alpha/alert_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { ReadyState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToHeld } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:copies` (MESH_DATA_PLAN.md step 5): two copies of critical data, on a mesh of its own (7349-7351): the
 * maker `store-c` (GLO-30 from node/terrain-store, needs geodesy/egm2008-1.pgm; its region a box round the test, so it
 * is done in a couple of minutes), ALPHA-1's node, and an operator laptop `ops-c` started with `--store`. The laptop
 * fills from the maker and counts two copies. ALPHA-1's node on radio, an order 60 km west given anyway. The maker
 * stopped: one copy left, a Caution alert on the source; ALPHA-1's node loads toward the order from the laptop and
 * turns ready. The maker back: two copies, the alert cleared. `KEEP=1` leaves the mesh running (`?node=7351`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

const east = (lat: number, lon: number, m: number) => ({ latDeg: lat, lonDeg: lon + m / (111_320 * Math.cos((lat * Math.PI) / 180)) })

async function main() {
  const sources = mkdtempSync(join(tmpdir(), 'c2-copies-src-'))
  // The maker's region: a box round the test (as sim:holders), so its revisions settle in minutes.
  const toml = readFileSync('../node/sources/terrain.toml', 'utf8').replace(/^held = .*$/m, 'held = [{ name = "Haouz", south = 30.75, north = 32.75, west = -9.25, east = -6.75 }]')
  if (!toml.includes('"Haouz"')) throw new Error('terrain.toml has no held line to replace')
  writeFileSync(join(sources, 'terrain.toml'), toml)
  const mesh = await startMesh([
    { id: 'store-c', role: 'gateway', port: 7349, zenoh: 7719, args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'] },
    { id: 'asset-c', role: 'asset', port: 7350, zenoh: 7720, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
    // A laptop carried to the site as a second store, linked to ALPHA-1's node.
    { id: 'ops-c', role: 'operator', port: 7351, zenoh: 7721, connect: 7720, args: ['--vehicles', '../node/vehicles', '--store'] },
  ])
  try {
    const entities = new Map<string, Entity>()
    const alerts = new Map<string, Alert>()
    const ops = new NodeClient('ws://localhost:7351/api', { role: ClientRole.OPERATOR, name: 'copies' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    ops.onAlert = (_t, a) => alerts.set(a.alertId, a)
    const peers = new Map<string, boolean>()
    ops.onPeer = (p) => peers.set(p.nodeId, p.up)
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET, Template.NODE, Template.ROUTE_CHECK], tasks: true, alerts: true })
    const alphaId = idOf('ALPHA-1')
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    const terrain = (node: string) => entityToHeld(entities.get(`node-${node}`) ?? ({} as Entity))?.sources.find((s) => s.sourceId === 'src-terrain')
    const fewer = () => {
      const a = alerts.get('copies-src-terrain')
      return a && !a.clearedTime ? a : undefined
    }
    const link = (node: string, impairment: { cut?: boolean; linkClass?: LinkClass }) =>
      ops.request({
        case: 'setLinkImpairment',
        value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED, ...impairment }, node },
      })
    const copies = (want: string[], ms: number, label: string) =>
      until(label, ms, () => {
        const s = terrain('ops-c')
        return s && s.copies.join(',') === want.join(',') ? s : undefined
      }).catch((e: Error) => {
        const s = terrain('ops-c')
        throw new Error(`${e.message}; ops-c: ${s?.held}/${s?.wanted} ${s?.edition} next ${s?.nextEdition} copies [${s?.copies}]; store-c: ${terrain('store-c')?.edition} whole ${terrain('store-c')?.wholeSheets.length}`)
      })

    // 1. The laptop fills from the maker, holding the whole edition: two copies, no alert.
    await until('ALPHA-1 on the operator node', 30_000, () => entities.get(alphaId))
    const two = await copies(['ops-c', 'store-c'], 600_000, 'the laptop holding the edition whole, two copies')
    // The maker done making: the laptop holds its newest whole.
    await until('the laptop on the newest revision', 300_000, () => {
      const s = terrain('ops-c')
      return s && !s.nextEdition && s.held === s.wanted && s.copies.length === 2 ? s : undefined
    })
    if (fewer()) throw new Error(`an alert with two copies: ${fewer()!.detail}`)
    pass(`the laptop holds ${two.held} squares, ${two.wholeSheets.length} sheet(s) whole; its count: ${two.copies.length} · ${two.copies.join(', ')}; no alert`)

    // 2. ALPHA-1's node on radio; an order 60 km west given anyway.
    await link('asset-c', { linkClass: LinkClass.RADIO })
    const far = east(alpha.lat, alpha.lon, -60_000)
    // The maker plans each round of squares when it starts it: the round in progress at the order was planned
    // before it, so the squares toward the order are whole only in the revision after that one.
    const rev = (e?: string) => Number(/ r(\d+)$/.exec(e ?? '')?.[1] ?? 0)
    const toward = rev(terrain('store-c')?.edition) + 2
    const id = String(await ops.request({ case: 'createTask', value: { assigneeId: alphaId, spec: { spec: { case: 'moveTo', value: { point: far } } }, confirmNotReady: true } }))
    await until("ALPHA-1's node waiting for a cable", 60_000, () => (terrain('asset-c')?.waitsBytes ?? 0) > 0)
    // The order has the maker make the squares toward it, as a new revision: the laptop copies that too. Stopped
    // before, the group would stay on the older revision (ISSUES.md, step 6).
    const grown = await until('the laptop holding the new revision whole', 300_000, () => {
      const s = terrain('ops-c')
      return s && rev(s.edition) >= toward && !s.nextEdition && s.held === s.wanted && s.copies.length === 2 ? s : undefined
    }).catch((e: Error) => {
      const s = terrain('ops-c')
      throw new Error(`${e.message}; ops-c: ${s?.held}/${s?.wanted} ${s?.edition} next ${s?.nextEdition} copies [${s?.copies}]`)
    })
    pass(`ALPHA-1's node on radio, an order 60 km west given anyway: it waits for a cable; the laptop copies the squares made toward it, ${grown.held} squares, ${grown.edition}`)

    // 3. The maker stopped: one copy left, and the alert says so.
    mesh.kill('store-c')
    await until('the maker unheard', 60_000, () => peers.get('store-c') === false)
    const one = await copies(['ops-c'], 60_000, 'one copy counted')
    const alert = await until('the too-few-copies alert', 60_000, fewer)
    if (alert.detail !== 'Terrain heights: one copy left (ops-c)' || alert.subjectId !== 'src-terrain') throw new Error(`the alert: ${alert.rule} · ${alert.detail} on ${alert.subjectId}`)
    pass(`the maker stopped: the laptop counts ${one.copies.length} · ${one.copies.join(', ')}, and raises "${alert.rule} · ${alert.detail}"`)

    // 4. ALPHA-1's node on a cable loads toward the order from the laptop, the group's one copy, and turns ready.
    await link('asset-c', {})
    const ready = await until('the order ready from the one copy', 300_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o && o.ready.some((l) => l.critical && l.state === ReadyState.OK) ? o : undefined
    }).catch((e: Error) => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      const s = terrain('asset-c')
      throw new Error(`${e.message}; readiness ${JSON.stringify(o?.ready.map((l) => [l.name, l.state, l.held, l.wanted]) ?? null)}; asset-c: ${s?.held}/${s?.wanted} ${s?.edition} next ${s?.nextEdition} from ${s?.fromNode}`)
    })
    const line = ready.ready.find((l) => l.critical)!
    pass(`ALPHA-1's node loads toward the order from the laptop and its order turns ready: ${line.held} of ${line.wanted} squares along the route`)

    // 5. The maker back: two copies, the alert cleared.
    await mesh.start('store-c')
    await copies(['ops-c', 'store-c'], 120_000, 'two copies again')
    await until('the alert cleared', 60_000, () => (fewer() ? undefined : true))
    pass('the maker back: two copies again, the alert cleared')
    if (!process.env.KEEP) await ops.request({ case: 'cancelTask', value: { taskId: id } }).catch(() => {})
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
}

main().then(
  () => {
    console.log('sim:copies passed')
    if (!process.env.KEEP) process.exit(0)
  },
  (e: Error) => {
    console.error(`sim:copies FAILED: ${e.message}`)
    process.exit(1)
  },
)
