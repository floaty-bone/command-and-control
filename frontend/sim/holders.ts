import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, LinkClass } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { ReadyState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToHeld, heldText, nodeDetail } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:holders` (MESH_DATA_PLAN.md step 4): the nearest holder asked, on a mesh of its own (7346-7348): a
 * store making GLO-30 terrain (from node/terrain-store, needs geodesy/egm2008-1.pgm), an operator node and ALPHA-1's
 * node. Both hold ALPHA-1's reach; the popover's detail lines say each node's disk and the store's sheets whole.
 * ALPHA-1's node on radio, an order 60 km west given anyway: the operator node loads toward it. The operator node
 * then behind a slow link and ALPHA-1's back on a cable: it loads from the store, the operator node serving at most a
 * few pieces. The store cut off mid-load, no store heard: it loads the rest from the operator node and turns ready.
 * `KEEP=1` leaves the mesh running (`?node=7348`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

/** The operator node behind a slow link, and ALPHA-1's node while it loads: a 4 MB square in some 8 s. */
const SLOW = 16 * 1024
const ASSET = 512 * 1024

const east = (lat: number, lon: number, m: number) => ({ latDeg: lat, lonDeg: lon + m / (111_320 * Math.cos((lat * Math.PI) / 180)) })

async function main() {
  const sources = mkdtempSync(join(tmpdir(), 'c2-holders-src-'))
  process.env.C2_MESH_LOG_DIR ??= mkdtempSync(join(tmpdir(), 'c2-holders-logs-'))
  const assetLog = () => readFileSync(join(process.env.C2_MESH_LOG_DIR!, 'asset-h.log'), 'utf8').replace(/\x1b\[[0-9;]*m/g, '')
  // The store holds a region just round the test, not all of Morocco: it makes squares in rounds, signing a revision
  // after each, and a store still making its region when cut off leaves the group on an older revision (ISSUES.md,
  // step 6). This one is done in a couple of minutes.
  const toml = readFileSync('../node/sources/terrain.toml', 'utf8').replace(/^held = .*$/m, 'held = [{ name = "Haouz", south = 30.75, north = 32.75, west = -9.25, east = -6.75 }]')
  if (!toml.includes('"Haouz"')) throw new Error("terrain.toml has no held line to replace")
  writeFileSync(join(sources, 'terrain.toml'), toml)
  const mesh = await startMesh([
    { id: 'store-h', role: 'gateway', port: 7346, zenoh: 7716, args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'] },
    { id: 'asset-h', role: 'asset', port: 7347, zenoh: 7717, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
    // Linked to ALPHA-1's node directly, as a laptop at its ground station.
    { id: 'ops-h', role: 'operator', port: 7348, zenoh: 7718, connect: 7717, args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7348/api', { role: ClientRole.OPERATOR, name: 'holders' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    const peers = new Map<string, boolean>()
    ops.onPeer = (p) => peers.set(p.nodeId, p.up)
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET, Template.NODE, Template.ROUTE_CHECK], tasks: true })
    const alphaId = idOf('ALPHA-1')
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    const heldOn = (node: string) => entityToHeld(entities.get(`node-${node}`) ?? ({} as Entity))
    const terrain = (node: string) => heldOn(node)?.sources.find((s) => s.sourceId === 'src-terrain')
    const whole = (node: string) => {
      const s = terrain(node)
      return s && s.wanted > 0 && s.held === s.wanted ? s : undefined
    }
    const link = (node: string, impairment: { rateBytesPerS?: number; cut?: boolean; linkClass?: LinkClass }) =>
      ops.request({
        case: 'setLinkImpairment',
        value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED, ...impairment }, node },
      })

    // 1. Both hold ALPHA-1's reach; each node says what it is and holds.
    await until('ALPHA-1 on the operator node', 30_000, () => entities.get(alphaId))
    const a = await until("ALPHA-1's node holding its reach", 300_000, () => whole('asset-h'))
    const o = await until('the operator node holding the same', 300_000, () => whole('ops-h'))
    pass(`ALPHA-1's node holds ${a.held} terrain squares over its reach, the operator node ${o.held}`)
    const opsLine = nodeDetail(heldOn('ops-h')!)
    if (!/ free of /.test(opsLine)) throw new Error(`the operator node's detail reads "${opsLine}"`)
    const storeLine = await until("the store's detail naming its sheets whole", 60_000, () => {
      const h = heldOn('store-h')
      const line = h ? nodeDetail(h) : ''
      return /Terrain [\d,]+ squares, \d+ sheets? whole/.test(line) ? line : undefined
    })
    pass(`the operator node's detail: "${opsLine}"; the store's: "${storeLine}"`)

    // 2. ALPHA-1's node on radio; an order 60 km west given anyway: the operator node loads toward it from the store.
    await link('asset-h', { linkClass: LinkClass.RADIO })
    const far = east(alpha.lat, alpha.lon, -60_000)
    const id = String(await ops.request({ case: 'createTask', value: { assigneeId: alphaId, spec: { spec: { case: 'moveTo', value: { point: far } } }, confirmNotReady: true } }))
    await until("ALPHA-1's node waiting for a cable", 60_000, () => (terrain('asset-h')?.waitsBytes ?? 0) > 0)
    // Until the store has made every square toward it and signed its last revision, held whole here: a store cut off
    // between two revisions leaves the group on the older one (ISSUES.md; step 6's union of editions).
    const grown = await until('the operator node holding toward the order, the store done', 300_000, () => {
      const s = whole('ops-h')
      return s && s.wanted > o.wanted && !s.nextEdition ? s : undefined
    })
    pass(`ALPHA-1's node on radio waits for a cable; the operator node holds toward the order: ${grown.held} squares, ${grown.edition}`)

    // 3. The operator node behind a slow link; ALPHA-1's node on a cable: it loads from the store, the operator node
    // serving at most a few pieces while it is measured.
    await link('ops-h', { rateBytesPerS: SLOW })
    const mark = assetLog().length
    await link('asset-h', { rateBytesPerS: ASSET, linkClass: LinkClass.CABLE })
    const fromStore = await until('a loading line saying it comes from the store', 120_000, () => {
      const s = terrain('asset-h')
      return s && s.fromNode === 'store-h' && s.loadingBytes > 0 ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrain('asset-h') ?? null)}`)
    })
    const said = heldText(fromStore, 0)
    if (!/ loaded from store-h$/.test(said.title ?? '')) throw new Error(`its line's title reads "${said.title}"`)
    // Two squares in, mid-load on a third (a megabyte of its pieces held).
    await until('two squares loaded and a third part-way', 180_000, () => {
      const loaded = [...assetLog().slice(mark).matchAll(/object loaded in pieces/g)].length
      return loaded >= 2 && (terrain('asset-h')?.loadingBytes ?? 0) >= 1_000_000
    })
    const tally = (text: string) => {
      const by = new Map<string, number>()
      for (const m of text.matchAll(/object loaded in pieces id="[0-9a-f]+" pieces=\d+ resumed=\d+ from="([^"]*)"/g))
        for (const part of m[1].split(',').filter(Boolean)) {
          const [h, n] = part.split(':')
          by.set(h, (by.get(h) ?? 0) + Number(n))
        }
      return by
    }
    const before = tally(assetLog().slice(mark))
    const fromOps = before.get('ops-h') ?? 0
    const fromStoreN = before.get('store-h') ?? 0
    if (fromStoreN === 0 || fromOps > 8) throw new Error(`pieces by holder: ${JSON.stringify([...before])}`)
    pass(`behind a slow link the operator node served ${fromOps} pieces, the store ${fromStoreN}; the line's title reads "${said.title}"`)

    // 4. The store cut off from everyone mid-load: no store heard, ALPHA-1's node loads the rest from the operator
    // node, its slow link lifted, and the order turns ready.
    await link('ops-h', {})
    // Cut only once the operator node holds the store's newest revision whole: the store makes squares in rounds,
    // signing a revision after each, and one cut off between two leaves the group on the older (ISSUES.md).
    const settled = await until('the operator node holding the newest revision whole', 600_000, () => {
      const s = whole('ops-h')
      const a = terrain('asset-h')
      return s && !s.nextEdition && a && s.edition === (a.nextEdition || a.edition) ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; operator node: ${terrain('ops-h')?.edition} next ${terrain('ops-h')?.nextEdition}; asset: ${terrain('asset-h')?.edition} next ${terrain('asset-h')?.nextEdition}`)
    })
    const midLoad = (terrain('asset-h')?.held ?? 0) < (terrain('asset-h')?.wanted ?? 0)
    const cutAt = assetLog().length
    await link('store-h', { cut: true })
    // Its own cap off too: it was there to catch it mid-load, and the rest is some 200 MB.
    await link('asset-h', {})
    await until('the store unheard on the operator node', 60_000, () => peers.get('store-h') === false)
    const fromLaptop = await until('a loading line saying it comes from the operator node', 120_000, () => {
      const s = terrain('asset-h')
      return s && s.fromNode === 'ops-h' ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrain('asset-h') ?? null)}`)
    })
    const ready = await until('the order ready with no store heard', 300_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o && o.ready.some((l) => l.critical && l.state === ReadyState.OK) ? o : undefined
    }).catch((e: Error) => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      const json = (v: unknown) => JSON.stringify(v, (_k, x) => (typeof x === 'bigint' ? Number(x) : x))
      const ready = o?.ready.map((l) => ({ name: l.name, state: l.state, held: l.held, wanted: l.wanted })) ?? null
      throw new Error(`${e.message}; its readiness: ${json(ready)}; findings: ${json(o?.findings.map((f) => f.what + ' · ' + f.detail) ?? null)}; terrain: ${json(terrain('asset-h') ?? null)}; operator node: ${json(terrain('ops-h') ?? null)}`)
    })
    const line = ready.ready.find((l) => l.critical)!
    // The square in flight at the cut may hold pieces from the store, taken before it; the rest of that square and
    // every square after come from the operator node.
    const loads = [...assetLog().slice(cutAt).matchAll(/object loaded in pieces [^\n]*from="([^"]*)"/g)].map((m) => m[1])
    const straddling = loads[0]?.includes('store-h') && loads[0].includes('ops-h') ? loads[0] : ''
    const tail = assetLog().slice(cutAt)
    const after = tally(straddling ? tail.replace(`from="${straddling}"`, 'from=""') : tail)
    if (!after.get('ops-h') || after.get('store-h')) throw new Error(`after the cut, pieces by holder: ${JSON.stringify([...after])}, loads: ${loads.join(' | ')}`)
    pass(
      `the store cut off ${midLoad ? 'mid-load' : 'after the load'} with ${settled.edition} held whole by the operator node, and unheard: ALPHA-1's node loads from the operator node ("${heldText(fromLaptop, 0).title}", ${after.get('ops-h')} pieces${straddling ? `; the square in flight finished from it: ${straddling}` : ''}) and its order turns ready, ${line.held} of ${line.wanted} squares along the route`,
    )
    if (!process.env.KEEP) await ops.request({ case: 'cancelTask', value: { taskId: id } }).catch(() => {})
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
}

main().then(
  () => {
    console.log('sim:holders passed')
    if (!process.env.KEEP) process.exit(0)
  },
  (e: Error) => {
    console.error(`sim:holders FAILED: ${e.message}`)
    process.exit(1)
  },
)
