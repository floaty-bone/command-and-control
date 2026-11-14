import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { ReadyState } from '../src/gen/c2/v1alpha/source_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { dataMark, entityToHeld, heldText } from '../src/data/onboard'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { idOf, startMesh, until } from './testMesh'

/**
 * `npm run sim:ready` (MESH_DATA_PLAN.md step 1): ready for the order, on a mesh of its own (7340-7342). A store
 * makes GLO-30 terrain (from node/terrain-store, needs geodesy/egm2008-1.pgm); ALPHA-1's node holds all of it over
 * its reach, and its Data column reads ✓. An order close by is taken at once. One 60 km off, beyond its reach, asks
 * to be confirmed, saying how many squares along its route are held; the operator gives it anyway, and the order
 * says "Data short" on its route check, with the shortfall in its readiness lines, until ALPHA-1's node has loaded
 * toward it, when the finding clears. Step 2: it loads toward the order over a link capped at 64 KB/s, in pieces, its
 * On board line saying how far, how fast and how long; an order given meanwhile is heard as fast as on an idle link;
 * the link cut mid-load and restored, no more crosses than was missing. `KEEP=1` leaves the mesh running
 * (`?node=7342`).
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

/** ALPHA-1's link while it loads toward the order (step 2): a 4 MB square in about a minute. */
const CAP = 64 * 1024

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
    await ops.subscribe({ templates: [Template.ASSET, Template.NODE, Template.ROUTE_CHECK], tasks: true })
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
    // When the operator node first hears each order's record, which ALPHA-1's node sends at command priority.
    const heard = new Map<string, number>()
    ops.onTask = (_t, task) => {
      if (!heard.has(task.taskId)) heard.set(task.taskId, Date.now())
    }
    /** An order given, and how long until its record reaches the operator node. */
    const timed = async (to: { latDeg: number; lonDeg: number }, confirmNotReady = false) => {
      const t0 = Date.now()
      const id = String(await move(to, confirmNotReady))
      const at = await until(`order ${id} heard on the operator node`, 30_000, () => heard.get(id))
      return { id, ms: at - t0 }
    }
    /** The same 3 km order three times, each cancelled: the middle time, as one order's time varies by a second or two
     *  with the planning and acceptance on the asset's node. */
    const nearTimes = async () => {
      const ms: number[] = []
      for (let i = 0; i < 3; i++) {
        const t = await timed(east(alpha.lat, alpha.lon, 3_000)).catch((e: Error) => {
          throw new Error(`an order 3 km off was refused: ${e.message}`)
        })
        ms.push(t.ms)
        await ops.request({ case: 'cancelTask', value: { taskId: t.id } }).catch(() => {})
      }
      return { ms: [...ms].sort((a, b) => a - b)[1], all: ms }
    }

    // Close by: its corridor is in what it holds.
    const idle = await nearTimes()
    const idleMs = idle.ms
    pass(`an order 3 km off is taken at once, its record on the operator node in ${idle.all.join(', ')} ms`)

    // 60 km west, beyond its reach, over the flat Haouz (east is the High Atlas, above its altitude): short, said with the count, for the operator to confirm.
    const far = east(alpha.lat, alpha.lon, -60_000)
    const why = await move(far).then(
      () => null,
      (e: Error) => e.message,
    )
    if (!why?.startsWith('Not ready: ALPHA-1 · Terrain heights') || !/\d+ of [\d,]+ squares along the route \(\d+%\)/.test(why)) throw new Error(`refused as "${why}"`)
    pass(`an order 60 km off asks to be confirmed: "${why}"`)

    // Step 2: ALPHA-1's link capped, so what it loads toward the order comes in pieces at the lowest priority.
    const link = (impairment: { rateBytesPerS?: number; cut?: boolean }) =>
      ops.request({ case: 'setLinkImpairment', value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, ...impairment }, node: 'asset-r' } })
    await link({ rateBytesPerS: CAP })

    // The operator gives it anyway: taken, and its route check says what it is short of.
    let id = String(await move(far, true))
    const check = await until('the order saying Data short', 60_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o?.findings.some((f) => f.id === 'data') ? o : undefined
    })
    const data = check.findings.find((f) => f.id === 'data')!
    const line = check.ready.find((l) => l.critical)
    if (!line || line.state !== ReadyState.SHORT || line.held >= line.wanted) throw new Error(`its readiness: ${JSON.stringify(check.ready)}`)
    pass(`given anyway: its route check says "${data.what} · ${data.detail}"`)

    // Loading over the capped link: its On board line says how far, how fast and how long.
    const loading = await until('a loading line with a rate', 120_000, () => {
      const s = terrainHeld()
      return s && s.rate > 0 && s.loadingBytes > 0 ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrainHeld() ?? null)}`)
    })
    const said = heldText(loading, 0)
    if (!/^\d+%$/.test(said.text) || !/\/s · ~/.test(said.meta) || !/ of .* loaded$/.test(said.title ?? '')) throw new Error(`its line reads "${said.text}", "${said.meta}", "${said.title}"`)
    // The cap holds, and data keeps coming: what the node takes in over 20 s while loading (its held data is said every
    // 3 s). Its link also serves the operator node's own loads (step 4 asks the faster holder), so it may take in
    // less. The line's own rate averages 30 s, which at first still holds the reach loaded uncapped just before.
    const r0 = entityToHeld(entities.get('node-asset-r')!)!.receivedBytes
    const t0 = Date.now()
    await new Promise((r) => setTimeout(r, 20_000))
    const r1 = entityToHeld(entities.get('node-asset-r')!)!.receivedBytes
    const measured = ((r1 - r0) * 1000) / (Date.now() - t0)
    if (measured > CAP * 1.2 || measured < 1024) throw new Error(`loading at ${Math.round(measured)} B/s over a ${CAP} B/s link`)
    pass(`over a ${CAP / 1024} KB/s link it takes in ${(measured / 1024).toFixed(0)} KB/s; its On board line reads "Terrain ${said.text} · ${said.meta}" (${said.title})`)

    // The same order as the idle one, given meanwhile, reaches the operator node as fast as on an idle link: the
    // same route planned, so only the link differs.
    const busy = await nearTimes()
    if (busy.ms > idleMs + 1_000) throw new Error(`an order took ${busy.all.join(', ')} ms while loading, ${idle.all.join(', ')} ms idle`)
    pass(`an order given while it loads is heard in ${busy.all.join(', ')} ms (idle: ${idle.all.join(', ')} ms)`)
    // Back to the order given anyway, to watch it clear.
    id = String(await move(far, true))

    // Cut mid-square (a megabyte of its pieces in) and restored, uncapped: only what was missing crosses, so the
    // pieces kept are not sent again.
    const b0 = await until('a square part-loaded', 120_000, () => {
      const s = terrainHeld()
      return s && s.loadingBytes >= 1_000_000 ? s : undefined
    })
    const before = entityToHeld(entities.get('node-asset-r')!)!
    await link({ cut: true })
    await new Promise((r) => setTimeout(r, 5_000))
    await link({})
    // Its node now holds toward the order's target too: once loaded, the finding clears.
    const cleared = await until('the finding cleared once loaded', 300_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o && !o.findings.some((f) => f.id === 'data') && o.ready.some((l) => l.critical && l.state === ReadyState.OK) ? o : undefined
    })
    const ok = cleared.ready.find((l) => l.critical)!
    pass(`loaded toward it, the finding clears: ${ok.held} of ${ok.wanted} squares along the route held`)
    const whole = await until('the terrain over its reach all held', 300_000, () => {
      const s = terrainHeld()
      return s && s.held === s.wanted ? s : undefined
    })
    const after = entityToHeld(entities.get('node-asset-r')!)!
    const crossed = after.receivedBytes - before.receivedBytes
    const needed = whole.bytes - b0.bytes - b0.loadingBytes
    // At most the pieces in flight at the cut again, and the manifests.
    const slack = 4 * 65_536 + 64 * 1024
    if (crossed > needed + slack) throw new Error(`${crossed} bytes crossed after the cut for ${needed} missing`)
    pass(`cut mid-load and restored: ${(crossed / 1e6).toFixed(1)} MB crossed for ${(needed / 1e6).toFixed(1)} MB missing (${(b0.loadingBytes / 1e6).toFixed(1)} MB of pieces kept)`)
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
