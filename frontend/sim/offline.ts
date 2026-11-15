import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import type { Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { NODE_BIN, sleep, startMesh, until } from './testMesh'

/**
 * Data carried on a file (CRITICAL_DATA_PLAN.md step 5) on a mesh of its own (ports 7334-7336): `npm run sim:offline`.
 * ops-o keeps the terrain store and makes GLO-30 for BRAVO-2's reach; asset-o holds it on board. The High Atlas is
 * exported from asset-o's database and imported into lone's, a node started with `--no-internet` and no peers: lone
 * then reads the same ground as asset-o at 100 points, every one held. The same file with one byte changed is refused
 * whole, and nothing of it kept. Needs geodesy/egm2008-1.pgm and node/terrain-store (and the internet for tiles not
 * yet in it). `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const BOX = { south: 30.9, north: 31.3, west: -8.2, east: -7.6 }

/** The same seeded points as check:terrain. */
function points(n: number): { latDeg: number; lonDeg: number }[] {
  let s = 0x9e3779b97f4a7c15n
  const mask = (1n << 64n) - 1n
  const next = () => {
    s ^= (s << 13n) & mask
    s ^= s >> 7n
    s ^= (s << 17n) & mask
    return Number(s >> 11n) / 2 ** 53
  }
  return Array.from({ length: n }, () => ({ latDeg: BOX.south + (BOX.north - BOX.south) * next(), lonDeg: BOX.west + (BOX.east - BOX.west) * next() }))
}

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function main() {
  const sources = join(process.env.TEMP ?? '/tmp', `c2-offline-src-${Date.now()}`)
  spawnSync('node', ['-e', `require('fs').mkdirSync(${JSON.stringify(sources)}, { recursive: true })`])
  writeFileSync(join(sources, 'terrain.toml'), readFileSync('../node/sources/terrain.toml'))
  // lone is given a source file, to show an asset's node fetching nothing (MESH_DATA_PLAN.md step 6).
  const loneSources = `${sources}-lone`
  spawnSync('node', ['-e', `require('fs').mkdirSync(${JSON.stringify(loneSources)}, { recursive: true })`])
  writeFileSync(join(loneSources, 'metar.toml'), readFileSync('../node/sources/metar.toml'))
  const mesh = await startMesh([
    { id: 'ops-o', role: 'operator', port: 7334, zenoh: 7690, args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'] },
    { id: 'asset-o', role: 'asset', port: 7335, zenoh: 7691, assets: ['BRAVO-2'] },
    // No peers: it links only to a port nothing listens on.
    { id: 'lone', role: 'asset', port: 7336, zenoh: 7692, connect: 7699, later: true, args: ['--no-internet', '--sources', loneSources] },
  ])
  try {
    // asset-o holds BRAVO-2's reach whole, from a signed edition.
    let held: Entity | undefined
    const asset = new NodeClient('ws://localhost:7335/api', { role: ClientRole.OPERATOR, name: 'offline' })
    asset.onEntity = (_t, e) => {
      if (e.entityId === 'node-asset-o') held = e
    }
    await asset.connect()
    await asset.subscribe({ templates: [], rateLimitMs: 0 })
    const terrain = () => held?.heldData?.sources.find((s) => s.sourceId === 'src-terrain')
    const whole = await until('asset-o holding its reach whole', 900_000, () => {
      const t = terrain()
      return t && t.edition && t.wanted > 0 && t.held === t.wanted ? t : undefined
    })
    pass(`asset-o holds ${whole.held} of ${whole.wanted} of its reach, ${whole.edition} in force`)

    // The Atlas, exported from asset-o's database while it runs.
    const file = join(mesh.dir, 'atlas.c2data')
    const area = `${BOX.south},${BOX.west},${BOX.north},${BOX.east}`
    const out = spawnSync(NODE_BIN, ['data', 'export', '--db', join(mesh.dir, 'asset-o.db'), '--area', area, '--out', file], { encoding: 'utf8' })
    if (out.status !== 0) throw new Error(`export: ${out.stderr}`)
    pass(`exported: ${out.stdout.trim()}`)

    // One byte changed in the middle of it: refused whole, nothing kept.
    const bytes = readFileSync(file)
    const bad = Buffer.from(bytes)
    bad[Math.floor(bad.length / 2)] ^= 0x01
    const badFile = join(mesh.dir, 'bad.c2data')
    writeFileSync(badFile, bad)
    const refused = spawnSync(NODE_BIN, ['data', 'import', badFile, '--db', join(mesh.dir, 'bad.db'), '--pki', join(mesh.dir, 'pki')], { encoding: 'utf8' })
    if (refused.status === 0) throw new Error(`a changed file was taken: ${refused.stdout}`)
    const after = spawnSync(NODE_BIN, ['data', 'export', '--db', join(mesh.dir, 'bad.db'), '--area', area, '--out', join(mesh.dir, 'none.c2data')], { encoding: 'utf8' })
    if (!/0 sources, 0 objects/.test(after.stdout)) throw new Error(`something of a refused file was kept: ${after.stdout}`)
    pass(`one byte changed: refused whole, nothing kept (${refused.stderr.trim().replace(/^.*refused, nothing kept: /, '')})`)

    // Into lone's database, then lone started with no internet and no peers.
    const taken = spawnSync(NODE_BIN, ['data', 'import', file, '--db', join(mesh.dir, 'lone.db'), '--pki', join(mesh.dir, 'pki')], { encoding: 'utf8' })
    if (taken.status !== 0) throw new Error(`import: ${taken.stderr}`)
    pass(`imported: ${taken.stdout.trim()}`)
    await mesh.start('lone')
    const lone = new NodeClient('ws://localhost:7336/api', { role: ClientRole.OPERATOR, name: 'offline' })
    let metar: Entity | undefined
    lone.onEntity = (_t, e) => {
      if (e.entityId === 'src-metar') metar = e
    }
    await lone.connect()
    await lone.subscribe({ templates: [], rateLimitMs: 0 })
    await sleep(2000)

    // The same ground at 100 points, every one held.
    const pts = points(100)
    const there = await asset.query({ body: { case: 'terrainAt', value: { points: pts } } })
    const here = await lone.query({ body: { case: 'terrainAt', value: { points: pts } } })
    const notHeld = here.terrain.filter((t) => !t.held).length
    const differ = here.terrain.filter((t, i) => t.elevationM !== there.terrain[i].elevationM).length
    if (notHeld || differ) throw new Error(`lone: ${notHeld} points not held, ${differ} differ from asset-o`)
    pass('lone, with no internet and no peers, reads the same ground as asset-o at 100 points in the Atlas')
    // Given a source file, an asset's node still fetches nothing (MESH_DATA_PLAN.md step 6: drones never fetch). Its
    // fetchers settle 10 s after starting; a METAR entity from it would have come by 20 s.
    await sleep(20_000)
    if (metar) throw new Error(`lone published METAR: ${metar.source?.fetcher} ${metar.source?.error}`)
    pass("lone, an asset's node given a METAR file, fetches nothing")
    asset.close()
    lone.close()
  } finally {
    if (!process.env.KEEP) await mesh.stop()
  }
  console.log(`sim:offline: ${step} checks pass${process.env.KEEP ? '; KEEP=1: the mesh stays up on 7334-7336' : ''}`)
  // Kept up to look at: the assets go on being heard.
  if (process.env.KEEP) await new Promise(() => {})
  process.exit(0)
}

main().catch((e) => {
  console.error(e)
  process.exit(1)
})
