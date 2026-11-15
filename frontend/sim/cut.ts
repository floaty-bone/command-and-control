import { readFileSync, writeFileSync, mkdtempSync } from 'node:fs'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { ClientRole, LinkClass } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToHeld } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { tmpdir } from './scratch'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:cut` (MESH_DATA_PLAN.md step 6a): no centre for perishable data, on a mesh of its own (7343-7345): the
 * store `store-k` (a gateway) fetching GFS from a stub server on this machine, the operator laptop `ops-k` given the
 * same file and standing by, and ALPHA-1's node behind it. The store cut off, a new run out: the laptop takes the
 * lease and fetches it, and ALPHA-1's node holds it with no store heard. The store back: it takes the lease again and
 * the laptop stands by. The store stopped and the internet gone: no fetcher, the source cut off from newer data since
 * the store was last heard, and an order is still taken. `KEEP=1` leaves the mesh running (`?node=7344`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

// Leases of 6 s and passes every 3 s, so a takeover is seen in seconds.
process.env.C2_LEASE_S = '6'
process.env.C2_ONBOARD_S = '3'
process.env.C2_WEATHER_CHECK_S = '3'

const STUB = 7352
const GFS = readFileSync('../node/c2-node/tests/fixtures/weather/gfs-f006.grib2')
const HOUR = 3_600_000
// The runs every hour, each out an hour after; moved on by an hour once the store is cut, so the laptop fetches a run
// the store never had.
let newest = Math.floor((Date.now() - HOUR) / HOUR) * HOUR
const runOf = (day: string, hh: string) => Date.UTC(+day.slice(0, 4), +day.slice(4, 6) - 1, +day.slice(6, 8), +hh)
const stub = createServer((req, res) => {
  const url = new URL(req.url ?? '/', `http://127.0.0.1:${STUB}`)
  if (url.pathname !== '/gfs' && url.pathname !== '/gfs1') return res.writeHead(404).end()
  const [, day, hh] = /gfs\.(\d{8})\/(\d{2})/.exec(url.searchParams.get('dir') ?? '') ?? []
  if (runOf(day, hh) >= newest) return res.writeHead(404).end('<html>no such file</html>')
  return res.writeHead(200, { 'content-type': 'application/octet-stream' }).end(GFS)
})

const GFS_FILE = `id = "wx-gfs"
name = "GFS stub"
group = "Weather"
shape = "grid"
tier = "perishable"
format = "gfs-filter"
model = "GFS"
url = "http://127.0.0.1:${STUB}/gfs"
overview_url = "http://127.0.0.1:${STUB}/gfs1"
runs = [${[...Array(24).keys()].join(', ')}]
available_after = "1h"
steps = "0-3"
overview_steps = "0-1"
levels = [850, 700, 500]
max_tiles = 4
onboard = ["asset", "operator"]
licence = "Public domain"
attribution = "Stub NOMADS"
`

async function main() {
  await new Promise<void>((r) => stub.listen(STUB, '127.0.0.1', r))
  const sources = mkdtempSync(join(tmpdir(), 'c2-cut-src-'))
  writeFileSync(join(sources, 'wx-gfs.toml'), GFS_FILE)
  // The terrain file too: the laptop has no right to it, and skips it without a word.
  writeFileSync(join(sources, 'terrain.toml'), readFileSync('../node/sources/terrain.toml'))
  const mesh = await startMesh([
    { id: 'store-k', role: 'gateway', port: 7343, zenoh: 7713, args: ['--sources', sources] },
    { id: 'ops-k', role: 'operator', port: 7344, zenoh: 7714, args: ['--sources', sources] },
    { id: 'asset-k', role: 'asset', port: 7345, zenoh: 7715, connect: 7714, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7344/api', { role: ClientRole.OPERATOR, name: 'cut' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    const peers = new Map<string, boolean>()
    ops.onPeer = (p) => peers.set(p.nodeId, p.up)
    await ops.connect()
    await ops.subscribe({ templates: [], tasks: true, rateLimitMs: 0 })
    const gfs = () => entities.get('src-wx-gfs')?.source
    const caps = (node: string) => entityToHeld(entities.get(`node-${node}`) ?? ({} as Entity))?.capabilities
    const heldRun = (node: string) => entityToHeld(entities.get(`node-${node}`) ?? ({} as Entity))?.sources.find((s) => s.sourceId === 'src-wx-gfs')
    const run = () => Number(gfs()?.weather?.runTime?.seconds ?? 0) * 1000
    const say = () => `src-wx-gfs: fetcher ${gfs()?.fetcher} rank ${gfs()?.fetchRank} run ${new Date(run()).toISOString()} lease ${Number(gfs()?.leaseUntil?.seconds ?? 0) * 1000 - Date.now()} ms; ops-k fetching [${caps('ops-k')?.fetching}] standby [${caps('ops-k')?.standby}]`
    const link = (node: string, cut: boolean) =>
      ops.request({ case: 'setLinkImpairment', value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut, linkClass: LinkClass.UNSPECIFIED }, node } })
    const wait = <T>(label: string, ms: number, f: () => T | undefined | false) =>
      until(label, ms, f).catch((e: Error) => {
        throw new Error(`${e.message}; ${say()}`)
      })

    // 1. The store fetches; the laptop stands by, and its terrain file is skipped.
    await wait('the store fetching GFS', 120_000, () => gfs()?.fetcher === 'store-k' && run() > 0 && gfs()?.weather?.stepsPending === 0)
    await wait('the laptop standing by', 30_000, () => caps('ops-k')?.standby.includes('GFS stub') && !caps('ops-k')?.fetching.length)
    const terrain = entities.get('src-terrain')?.source
    if (terrain && terrain.fetcher === 'ops-k') throw new Error('the laptop fetches terrain')
    pass(`the store fetches GFS ${new Date(run()).toISOString().slice(11, 13)}Z; ops-k stands by (standby: ${caps('ops-k')!.standby.join(', ')}), not taking terrain`)

    // 2. The store cut off and a new run out: the laptop takes the lease, fetches it, and the asset's node holds it.
    const storeRun = run()
    await link('store-k', true)
    newest += HOUR
    await wait('the store unheard', 60_000, () => peers.get('store-k') === false)
    const took = await wait('the laptop fetching', 60_000, () => {
      const s = gfs()
      return s?.fetcher === 'ops-k' && s.fetchRank === 1 && s.standbySince && s
    })
    const since = new Date(Number(took.standbySince!.seconds) * 1000)
    await wait('the new run fetched by the laptop', 120_000, () => run() > storeRun && gfs()?.fetcher === 'ops-k')
    const asset = await wait("ALPHA-1's node holding the new run", 120_000, () => {
      const h = heldRun('asset-k')
      return h && h.runMs > storeRun && h.held === h.wanted && h.held > 0 && h
    })
    pass(`the store cut off: ops-k fetches (rank 1, no store heard since ${since.toISOString().slice(11, 19)}), the new run ${new Date(run()).toISOString().slice(11, 13)}Z, and ALPHA-1's node holds it (${asset.held} tiles)`)

    // 3. The store back: it takes the lease again, and the laptop stands by.
    await link('store-k', false)
    await wait('the store fetching again', 90_000, () => gfs()?.fetcher === 'store-k' && gfs()?.fetchRank === 0)
    await wait('the laptop standing by again', 30_000, () => caps('ops-k')?.standby.includes('GFS stub') && !caps('ops-k')?.fetching.length)
    // It carries on from the laptop's newer run, never publishing its older one over it.
    const newRun = asset.runMs
    await new Promise((r) => setTimeout(r, 10_000))
    if (run() < newRun || (heldRun('asset-k')?.runMs ?? 0) < newRun) throw new Error(`the store published an older run over the laptop's: ${say()}; asset ${new Date(heldRun('asset-k')?.runMs ?? 0).toISOString()}`)
    pass(`the store back: it fetches again, carrying on from the laptop's ${new Date(run()).toISOString().slice(11, 13)}Z, and ops-k stands by`)

    // 4. The store stopped and the internet gone: no fetcher; the source is cut off since the store was last heard, and
    // an order is still taken.
    mesh.kill('store-k')
    stub.close()
    stub.closeAllConnections()
    await wait('the store unheard', 60_000, () => peers.get('store-k') === false)
    const lastLease = Number(gfs()!.leaseUntil!.seconds) * 1000
    // Taking over, the laptop hasn't fetched since, so it extends no lease: three leases on, nobody has renewed it.
    await new Promise((r) => setTimeout(r, 20_000))
    const s = gfs()!
    const until_ = Number(s.leaseUntil?.seconds ?? 0) * 1000
    if (until_ > Date.now()) throw new Error(`a live lease with no internet: ${say()}`)
    const alpha = INITIAL_ASSETS.find((a) => a.callsign === 'ALPHA-1')!
    const id = String(await ops.request({ case: 'createTask', value: { assigneeId: idOf('ALPHA-1'), spec: { spec: { case: 'moveTo', value: { point: { latDeg: alpha.lat + 0.02, lonDeg: alpha.lon } } } }, confirmNotReady: true } }))
    if (!id) throw new Error('the order was refused')
    pass(`no store and no internet: src-wx-gfs's lease ended ${Math.round((Date.now() - until_) / 1000)} s ago (the store's was ${Math.round((Date.now() - lastLease) / 1000)} s ago; fetcher ${s.fetcher}), so it reads cut off; an order is still taken`)
    if (!process.env.KEEP) await ops.request({ case: 'cancelTask', value: { taskId: id } }).catch(() => {})
  } finally {
    if (!process.env.KEEP) {
      await mesh.stop()
      stub.close()
    }
  }
}

main().then(
  () => {
    console.log('sim:cut passed')
    if (!process.env.KEEP) process.exit(0)
  },
  (e: Error) => {
    console.error(`sim:cut FAILED: ${e.message}`)
    process.exit(1)
  },
)
