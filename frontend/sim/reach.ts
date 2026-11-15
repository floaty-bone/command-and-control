import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, type Reach } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { epoch, pointToEntity, zoneToEntity } from '../src/proto/convert'
import { markedPoint } from '../src/data/points'
import { advance } from '../src/data/geo'
import { idOf, sleep, startMesh } from './testMesh'

/**
 * Reach and diverts (ROUTE_PLANNING_PLAN step 3.3) on a mesh of its own (ports 7240-7241): `npm run sim:reach`. The
 * operator node fetches the real terrain and OurAirports' airfields for the assets' reach. ALPHA-1's reach is a closed
 * shape out and home again, its divert table lists home and real airfields ranked, each judged; BRAVO-2, over its
 * placeholder ceiling, has no reach and says why; a landing site marked
 * near ALPHA-1 joins its table, and a keep-out drawn over it takes it out, saying why. Needs the internet. `KEEP=1`
 * leaves the mesh running to look at (`?node=7240`). `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

/** Asks until the answer is there, an ask at a time. */
async function poll<T>(label: string, ms: number, probe: () => Promise<T | undefined>): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = await probe().catch(() => undefined)
    if (v) return v
    await sleep(500)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}

const km = (m: number) => `${(m / 1000).toFixed(1)} km`
const row = (r: Reach) => r.diverts.map((d) => `${d.name.slice(0, 28)} ${km(d.distanceM)} ${d.why || `${Math.round(d.leftPercent)}%`}`)

async function main() {
  const sources = mkdtempSync(join(tmpdir(), 'c2-reach-src-'))
  for (const f of ['terrain.toml', 'ourairports.toml']) writeFileSync(join(sources, f), readFileSync(`../node/sources/${f}`))
  const mesh = await startMesh([
    {
      id: 'ops-r',
      role: 'operator',
      port: 7240,
      zenoh: 7670,
      // GLO-30 is made by a node with a terrain store (TERRAIN_PLAN.md).
      args: ['--sources', sources, '--vehicles', '../node/vehicles', '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'],
    },
    { id: 'asset-r', role: 'asset', port: 7241, zenoh: 7671, assets: ['ALPHA-1', 'BRAVO-2'], args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const ops = new NodeClient('ws://localhost:7240/api', { role: ClientRole.OPERATOR, name: 'reach' })
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET] })
    const ask = async (callsign: string) => (await ops.query({ body: { case: 'reach', value: { assetId: idOf(callsign), altM: 0 } } })).reach!

    // The airfields come in once the source is fetched and held: asked until one is judged.
    const alpha = await poll('airfields in ALPHA-1’s table', 300_000, async () => {
      const r = await ask('ALPHA-1')
      return r.diverts.some((d) => d.kind.endsWith('airport')) && r.terrainHeld ? r : undefined
    })
    const t0 = performance.now()
    const again = await ask('ALPHA-1')
    const took = performance.now() - t0
    const ring = again.outline?.points ?? []
    if (!again.returns || ring.length !== 73 || ring[0].latDeg !== ring[72].latDeg) throw new Error(`the reach: returns ${again.returns}, ${ring.length} points`)
    pass(`ALPHA-1’s reach and return: a closed shape of 72 rays at ${Math.round(again.altM)} m, wind ${again.windHeld ? 'held' : 'calm'}, ${Math.round(took)} ms`)
    // One way, with nothing kept for the way home, it goes further on every ray.
    const one = again.oneWay?.points ?? []
    const from = { lat: 31.72, lon: -7.85 }
    const far = (pts: typeof one) => Math.max(...pts.map((p) => Math.hypot(p.latDeg - from.lat, (p.lonDeg - from.lon) * Math.cos((from.lat * Math.PI) / 180)) * 111_195))
    if (one.length !== 73 || !(far(one) > far(ring) * 1.5)) throw new Error(`one way: ${one.length} points, ${km(far(one))} against ${km(far(ring))}`)
    pass(`and one way: furthest ${km(far(one))}, out and back ${km(far(ring))}`)
    // Its outlines alone come at once, the same, with no divert table: asked at another height so nothing is kept.
    const t1 = performance.now()
    const quick = (await ops.query({ body: { case: 'reach', value: { assetId: idOf('ALPHA-1'), altM: 5000, outlineOnly: true } } })).reach!
    const quickMs = performance.now() - t1
    const full = await ask('ALPHA-1').then(() => ops.query({ body: { case: 'reach', value: { assetId: idOf('ALPHA-1'), altM: 5000 } } })).then((r) => r.reach!)
    const same = (a?: typeof quick.outline, b?: typeof quick.outline) => JSON.stringify(a?.points) === JSON.stringify(b?.points)
    if (quick.diverts.length || !same(quick.outline, full.outline) || !same(quick.oneWay, full.oneWay) || quickMs > 2000) {
      throw new Error(`outlines only: ${Math.round(quickMs)} ms, ${quick.diverts.length} diverts, same ${same(quick.outline, full.outline)} ${same(quick.oneWay, full.oneWay)}`)
    }
    pass(`its outlines alone: the same as the full reach's, no diverts, ${Math.round(quickMs)} ms`)

    const best = alpha.diverts[0]
    if (!best || best.why) throw new Error(`no site passes: ${row(alpha).join('; ')}`)
    const passing = alpha.diverts.filter((d) => !d.why)
    for (let i = 1; i < passing.length; i++) if (!(passing[i].timeS > 0)) throw new Error('a passing site with no time')
    if (alpha.diverts.findIndex((d) => d.why) !== -1 && alpha.diverts.slice(alpha.diverts.findIndex((d) => d.why)).some((d) => !d.why)) throw new Error('a passing site after a failing one')
    const home = alpha.diverts.find((d) => d.kind === 'home')
    if (!home) throw new Error('home is not in the table')
    console.log(`   home: ${home.why || `${km(home.distanceM)}, ${Math.round(home.leftPercent)}%`}`)
    pass(`its diverts, ${alpha.diverts.length} within ${km(alpha.radiusM)}: best ${best.name} ${km(best.distanceM)} with ${Math.round(best.leftPercent)}% (reserve ${alpha.reserveAtDivert}%)`)
    console.log(`   ${row(alpha).slice(0, 8).join('\n   ')}`)

    // BRAVO-2 flies over its placeholder ceiling: no reach, and the reach says why.
    const bravo = await ask('BRAVO-2')
    if (!/^Planned [\d,]+ m is above its [\d,]+ m ceiling$/.test(bravo.note) || bravo.outline) throw new Error(`BRAVO-2: note "${bravo.note}", outline ${!!bravo.outline}`)
    pass(`BRAVO-2: "${bravo.note}"; ${bravo.diverts[0]?.why ?? 'no sites'}`)

    // A landing site marked 3 km north of ALPHA-1.
    const b = { lat: 31.72, lon: -7.85 }
    const at = advance(b.lat, b.lon, 0, 3000)
    const now = (Date.now() - epoch()) / 1000
    const site = markedPoint([], 'poi-ls-reach', at.lat, at.lon, 'Operator', now, true)
    await ops.request({ case: 'publishEntity', value: { entity: pointToEntity(site, now) } })
    const marked = await poll('LS-001 in ALPHA-1’s table', 30_000, async () => (await ask('ALPHA-1')).diverts.find((d) => d.siteId === site.id))
    if (marked.kind !== 'marked' || marked.name !== 'LS-001') throw new Error(`the site: ${JSON.stringify(marked)}`)
    pass(`a landing site marked 3 km north joins ALPHA-1’s table: ${marked.why || `${km(marked.distanceM)}, ${Math.round(marked.timeS / 60)} min, ${Math.round(marked.leftPercent)}%`}`)

    // A keep-out over it: inside it now, and it says so.
    await ops.request({
      case: 'publishEntity',
      value: { entity: zoneToEntity({ id: 'z-reach-check', name: 'R-40', kind: 'keepOut', shape: { circle: { center: at, radiusM: 1500 } } }) },
    })
    const closed = await poll('LS-001 closed by R-40', 30_000, async () => {
      const d = (await ask('ALPHA-1')).diverts.find((x) => x.siteId === site.id)
      return d?.why.startsWith('Inside Keep-out R-40') ? d : undefined
    })
    pass(`a keep-out over it takes it out: "${closed.why}"`)

    await sleep(100)
    console.log(`sim:reach: ${step} checks pass${process.env.KEEP ? '; KEEP=1: the mesh stays up on 7240-7241' : ''}`)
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
