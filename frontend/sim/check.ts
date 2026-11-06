import { create } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { EntitySchema, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { NodeClient } from '../src/lib/nodeClient'
import { zoneToEntity } from '../src/proto/convert'
import { advance } from '../src/data/geo'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { idOf, startMesh, until } from './testMesh'

/**
 * The 4D route check (ROUTE_PLANNING_PLAN step 3.4) on a mesh of its own: an operator node and ALPHA-1's node (ports
 * 7250-7251), no internet: `npm run sim:check`. An order whose direct line crosses an active keep-out is refused on
 * ALPHA-1's node, naming the zone, how soon and how far; the same zone active only from three hours on lets the order
 * through. With the order live, a stub SIGMET for thunderstorms across the route ahead raises a warning on ALPHA-1's
 * problem line on the operator's node, from the `check-` entity its node published; the check says it has no
 * weather, and that the terrain isn't held. Taken away, the warning goes. `KEEP=1` leaves the mesh up with the
 * SIGMET back, to look at (`?node=7250`). `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function main() {
  const mesh = await startMesh([
    { id: 'ops-c', role: 'operator', port: 7250, zenoh: 7672, args: ['--vehicles', '../node/vehicles'] },
    { id: 'asset-c', role: 'asset', port: 7251, zenoh: 7673, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
  ])
  const started = Date.now()
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7250/api', { role: ClientRole.OPERATOR, name: 'check' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET, Template.ROUTE_CHECK, Template.GEO] })
    const alphaId = idOf('ALPHA-1')
    await until('ALPHA-1 on the operator node', 20_000, () => entities.get(alphaId))
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    // 40 km east of it, a keep-out astride the line half way.
    const to = advance(alpha.lat, alpha.lon, 90, 40_000)
    const mid = advance(alpha.lat, alpha.lon, 90, 20_000)
    const order = () =>
      ops.request({ case: 'createTask', value: { assigneeId: alphaId, spec: { spec: { case: 'moveTo', value: { point: { latDeg: to.lat, lonDeg: to.lon } } } } } })
    const zone = (active?: { start: number; end: number }[]) =>
      ops.request({
        case: 'publishEntity',
        value: { entity: zoneToEntity({ id: 'zone-chk', name: 'R-CHK', kind: 'keepOut', shape: { circle: { center: mid, radiusM: 3000 } }, ...(active ? { active } : {}) }) },
      })
    await zone()
    await until('R-CHK on the operator node', 10_000, () => entities.get('zone-chk'))
    // The asset node holds it too before the order is given.
    await new Promise((r) => setTimeout(r, 1500))
    const refused = await order().then(
      () => null,
      (e: unknown) => String(e),
    )
    if (!refused || !/Enters R-CHK · in \d+ min · 1\d km ahead/.test(refused)) throw new Error(`across the keep-out: ${refused ?? 'accepted'}`)
    pass(`an order across an active keep-out is refused by ALPHA-1's node: "${refused.replace(/^.*?(Enters)/, '$1')}"`)

    // In force only from three hours on: crossed before it is, so the order goes.
    const now = (Date.now() - started) / 1000
    await zone([{ start: now + 3 * 3600, end: now + 6 * 3600 }])
    await new Promise((r) => setTimeout(r, 1500))
    const id = await order()
    pass(`the same zone in force only from three hours on lets it through: ${id}`)

    // Its node checks the live order and publishes what it found: no weather held, no terrain held.
    const checkId = `check-${alphaId}`
    const first = await until('the check of the live order', 30_000, () => {
      const c = entities.get(checkId)?.routeCheck
      return c?.orders.some((o) => o.live && o.taskId === id) ? c : undefined
    })
    const live = first.orders.find((o) => o.live)!
    if (first.note !== 'No weather yet' || !live.findings.some((f) => f.id === 'terrain-held' && !f.hard)) {
      throw new Error(`the first check: note "${first.note}", ${JSON.stringify(live.findings.map((f) => f.what))}`)
    }
    pass(`its node checks the live order: "${first.note}", ${live.findings.map((f) => `${f.what} · ${f.detail}`).join('; ')}`)

    // A stub SIGMET for thunderstorms 25 km ahead, valid for two hours, from the ground to 12 km.
    const sigmet = (valid: boolean) => {
      const c = advance(alpha.lat, alpha.lon, 90, 25_000)
      const corner = (b: number) => advance(c.lat, c.lon, b, 4000)
      const area = [45, 135, 225, 315].map((b) => {
        const p = corner(b)
        return { latDeg: p.lat, lonDeg: p.lon }
      })
      return create(EntitySchema, {
        entityId: 'sigmet-chk',
        isLive: true,
        noExpiry: true,
        ontology: { template: Template.FEATURE },
        aliases: { name: 'SIGMET TS' },
        location: { position: { latDeg: c.lat, lonDeg: c.lon, altHaeM: 0 } },
        feature: {
          kind: 'sigmet',
          hazard: {
            kind: 'TS',
            product: 'SIGMET',
            baseM: 0,
            topM: 12_000,
            validFrom: timestampFromMs(Date.now() - 60_000),
            validTo: timestampFromMs(Date.now() + (valid ? 2 : -0.01) * 3_600_000),
            area,
          },
        },
      })
    }
    const wx = new NodeClient('ws://localhost:7251/api', { role: ClientRole.WORKLOAD, name: 'stub-sigmet' })
    await wx.connect()
    await wx.request({ case: 'publishEntity', value: { entity: sigmet(true) } })
    const warned = await until('the warning on ALPHA-1', 30_000, () => {
      const p = entities.get(alphaId)?.problems?.problems.find((x) => x.id.startsWith('route-zone-sigmet'))
      return p ? p : undefined
    })
    if (warned.what !== 'Enters SIGMET TS' || !/in \d+ min · 1\d km ahead/.test(warned.detail)) throw new Error(`the warning: ${warned.what} · ${warned.detail}`)
    pass(`a stub SIGMET across the route ahead is a warning on ALPHA-1's problem line on the operator's node: ${warned.what} · ${warned.detail}`)

    // Expired: the warning goes at the next check.
    await wx.request({ case: 'publishEntity', value: { entity: sigmet(false) } })
    await until('the warning gone', 30_000, () => !entities.get(alphaId)?.problems?.problems.some((x) => x.id.startsWith('route-zone-sigmet')))
    pass('expired, the warning goes')

    if (process.env.KEEP) await wx.request({ case: 'publishEntity', value: { entity: sigmet(true) } })
    console.log(`sim:check: ${step} checks pass${process.env.KEEP ? '; KEEP=1: the mesh stays up on 7250-7251' : ''}`)
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
}

main().then(
  () => !process.env.KEEP && process.exit(0),
  (e) => {
    console.error('FAIL', e instanceof Error ? e.message : e)
    process.exit(1)
  },
)
