import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { ReadyState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { dataMark, entityToHeld } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:ready` (MESH_DATA_PLAN.md step 1): ready for the order, on a mesh of its own (7340-7342). A store
 * makes GLO-30 terrain (from node/terrain-store, needs geodesy/egm2008-1.pgm); ALPHA-1's node holds all of it over
 * its reach, and its Data column reads ✓. An order close by is taken at once. One 60 km off, beyond its reach, asks
 * to be confirmed, saying how many squares along its route are held; the operator gives it anyway, and the order
 * says "Data short" on its route check, with the shortfall in its readiness lines, until ALPHA-1's node has loaded
 * toward it, when the finding clears. `KEEP=1` leaves the mesh running (`?node=7342`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

/** A point `m` metres east of (lat, lon). */
const east = (lat: number, lon: number, m: number) => ({ latDeg: lat, lonDeg: lon + m / (111_320 * Math.cos((lat * Math.PI) / 180)) })

async function main() {
  const sources = mkdtempSync(join(tmpdir(), 'c2-ready-src-'))
  writeFileSync(join(sources, 'terrain.toml'), readFileSync('../node/sources/terrain.toml'))
  const mesh = await startMesh([
    { id: 'store-r', role: 'gateway', port: 7340, zenoh: 7710, args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'] },
    { id: 'asset-r', role: 'asset', port: 7341, zenoh: 7711, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
    { id: 'ops-r', role: 'operator', port: 7342, zenoh: 7712, args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7342/api', { role: ClientRole.OPERATOR, name: 'ready' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET, Template.NODE, Template.ROUTE_CHECK] })
    const alphaId = idOf('ALPHA-1')
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    await until('ALPHA-1 on the operator node', 30_000, () => entities.get(alphaId))
    const terrainHeld = () => entityToHeld(entities.get('node-asset-r') ?? ({} as Entity))?.sources.find((s) => s.sourceId === 'src-terrain')
    // Its whole reach.
    const held = await until("ALPHA-1's node holding the terrain over its reach", 300_000, () => {
      const s = terrainHeld()
      return s && s.critical && s.wanted > 0 && s.held === s.wanted ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrainHeld() ?? null)}; nodes: ${[...entities.keys()].filter((k) => k.startsWith('node-')).join(', ')}`)
    })
    pass(`ALPHA-1's node holds all ${held.wanted} terrain objects over its reach`)
    const mark = dataMark(entityToHeld(entities.get('node-asset-r')!))
    if (mark.warn || mark.text !== '✓') throw new Error(`the Data column reads "${mark.text}"`)
    pass(`its Data column reads ${mark.text}`)

    const move = (to: { latDeg: number; lonDeg: number }, confirmNotReady = false, client = ops) =>
      client.request({ case: 'createTask', value: { assigneeId: alphaId, spec: { spec: { case: 'moveTo', value: { point: to } } }, confirmNotReady } })

    // Close by: its corridor is in what it holds.
    const near = String(
      await move(east(alpha.lat, alpha.lon, 3_000)).catch((e: Error) => {
        throw new Error(`an order 3 km off was refused: ${e.message}`)
      }),
    )
    pass(`an order 3 km off is taken at once (${near})`)
    await ops.request({ case: 'cancelTask', value: { taskId: near } }).catch(() => {})

    // 60 km off, beyond its reach: short, said with the count, for the operator to confirm.
    const far = east(alpha.lat, alpha.lon, 60_000)
    const why = await move(far).then(
      () => null,
      (e: Error) => e.message,
    )
    if (!why?.startsWith('Not ready: ALPHA-1 · Terrain heights') || !/\d+ of [\d,]+ squares along the route \(\d+%\)/.test(why)) throw new Error(`refused as "${why}"`)
    pass(`an order 60 km off asks to be confirmed: "${why}"`)

    // The operator gives it anyway: taken, and its route check says what it is short of.
    const id = String(await move(far, true))
    const check = await until('the order saying Data short', 60_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o?.findings.some((f) => f.id === 'data') ? o : undefined
    })
    const data = check.findings.find((f) => f.id === 'data')!
    const line = check.ready.find((l) => l.critical)
    if (!line || line.state !== ReadyState.SHORT || line.held >= line.wanted) throw new Error(`its readiness: ${JSON.stringify(check.ready)}`)
    pass(`given anyway: its route check says "${data.what} · ${data.detail}"`)
    // Its node now holds toward the order's target too: once loaded, the finding clears.
    const cleared = await until('the finding cleared once loaded', 300_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o && !o.findings.some((f) => f.id === 'data') && o.ready.some((l) => l.critical && l.state === ReadyState.OK) ? o : undefined
    })
    const ok = cleared.ready.find((l) => l.critical)!
    pass(`loaded toward it, the finding clears: ${ok.held} of ${ok.wanted} squares along the route held`)
    // Kept, the order stays live to look at in the browser.
    if (!process.env.KEEP) await ops.request({ case: 'cancelTask', value: { taskId: id } }).catch(() => {})
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
}

main().then(
  () => {
    console.log('sim:ready passed')
    // Kept: running on, so ALPHA-1 is still heard, until stopped.
    if (!process.env.KEEP) process.exit(0)
  },
  (e: Error) => {
    console.error(`sim:ready FAILED: ${e.message}`)
    process.exit(1)
  },
)
