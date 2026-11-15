import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, LinkClass } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus } from '../src/gen/c2/v1alpha/task_pb'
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
 * toward it, when the finding clears. Step 3: on a radio its node loads nothing bulk, its line saying it waits for a
 * cable, and orders are heard as fast as idle. Step 2: on a cable capped at 64 KB/s it loads toward the order in
 * pieces, its On board line saying how far, how fast and how long; an order given meanwhile is heard as fast as on an
 * idle link. Back on radio mid-square the load stops; cut, then on a cable, it finishes with no more crossing than was
 * missing. `KEEP=1` leaves the mesh running (`?node=7342`).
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
  // Each node's log to a file, read by the last checks: whether a load stopped and resumed, and loaded nothing twice.
  process.env.C2_MESH_LOG_DIR ??= mkdtempSync(join(tmpdir(), 'c2-ready-logs-'))
  const assetLog = () => readFileSync(join(process.env.C2_MESH_LOG_DIR!, 'asset-r.log'), 'utf8').replace(/\x1b\[[0-9;]*m/g, '')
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
    // When it hears each order ended (a cancel's record).
    const ended = new Map<string, number>()
    ops.onTask = (_t, task) => {
      if (!heard.has(task.taskId)) heard.set(task.taskId, Date.now())
      if (task.status === TaskStatus.DONE_NOT_OK && !ended.has(task.taskId)) ended.set(task.taskId, Date.now())
    }
    /** An order given, and how long until its record reaches the operator node. */
    const timed = async (to: { latDeg: number; lonDeg: number }, confirmNotReady = false) => {
      const t0 = Date.now()
      const id = String(await move(to, confirmNotReady))
      const at = await until(`order ${id} heard on the operator node`, 30_000, () => heard.get(id))
      return { id, ms: at - t0 }
    }
    /** The same 3 km order five times, each cancelled once heard: how long each cancel's record takes to reach the
     *  operator node, the middle of them. A cancel, not the order itself: the operator hears an order only once its
     *  asset's node has done the work of taking it (reach, diverts, the routes home, 3 s here and up to 10), which
     *  is this PC's load, not the link. */
    const nearTimes = async () => {
      const ms: number[] = []
      for (let i = 0; i < 5; i++) {
        const { id } = await timed(east(alpha.lat, alpha.lon, 3_000)).catch((e: Error) => {
          throw new Error(`an order 3 km off was refused: ${e.message}`)
        })
        const t0 = Date.now()
        await ops.request({ case: 'cancelTask', value: { taskId: id } })
        const at = await until(`order ${id} heard cancelled`, 30_000, () => ended.get(id))
        ms.push(at - t0)
      }
      return { ms: [...ms].sort((a, b) => a - b)[2], all: ms }
    }

    // Close by: its corridor is in what it holds.
    const idle = await nearTimes()
    const idleMs = idle.ms
    pass(`an order 3 km off is taken at once; cancelled, its record reaches the operator node in ${idle.all.join(', ')} ms`)

    // 60 km west, beyond its reach, over the flat Haouz (east is the High Atlas, above its altitude): short, said with the count, for the operator to confirm.
    const far = east(alpha.lat, alpha.lon, -60_000)
    const why = await move(far).then(
      () => null,
      (e: Error) => e.message,
    )
    if (!why?.startsWith('Not ready: ALPHA-1 · Terrain heights') || !/\d+ of [\d,]+ squares along the route \(\d+%\)/.test(why)) throw new Error(`refused as "${why}"`)
    pass(`an order 60 km off asks to be confirmed: "${why}"`)

    // Step 3: ALPHA-1's node on a radio, so nothing bulk crosses to it while orders flow.
    const link = (impairment: { rateBytesPerS?: number; cut?: boolean; linkClass?: LinkClass }) =>
      ops.request({
        case: 'setLinkImpairment',
        value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false, linkClass: LinkClass.UNSPECIFIED, ...impairment }, node: 'asset-r' },
      })
    const classes = new Map<string, LinkClass>()
    ops.onPeer = (p) => classes.set(p.nodeId, p.linkClass)
    await link({ linkClass: LinkClass.RADIO })
    await until("ALPHA-1's node saying it is on radio", 15_000, () => classes.get('asset-r') === LinkClass.RADIO)
    const received = () => entityToHeld(entities.get('node-asset-r')!)!.receivedBytes
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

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

    // On radio: its line says what waits for a cable, and nothing bulk arrives.
    const waiting = await until('a line saying it waits for cable', 60_000, () => {
      const s = terrainHeld()
      return s && s.waitsBytes > 0 ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrainHeld() ?? null)}`)
    })
    const w = heldText(waiting, 0)
    if (w.meta !== 'waits for cable' || !/ waits for cable$/.test(w.title ?? '')) throw new Error(`its line reads "${w.text}", "${w.meta}", "${w.title}"`)
    const w0 = received()
    await sleep(15_000)
    const onRadio = received() - w0
    if (onRadio > 300_000) throw new Error(`${onRadio} bytes arrived on radio in 15 s`)
    pass(`on radio its line reads "Terrain ${w.text} · ${w.meta}" (${w.title}), and ${(onRadio / 1024).toFixed(0)} KB arrives in 15 s`)
    const radio = await nearTimes()
    if (radio.ms > idleMs + 1_000) throw new Error(`a cancel took ${radio.all.join(', ')} ms on radio, ${idle.all.join(', ')} ms idle`)
    pass(`on radio a cancel's record is heard in ${radio.all.join(', ')} ms (idle: ${idle.all.join(', ')} ms)`)
    id = String(await move(far, true))

    // Step 2, on a cable capped at 64 KB/s: what it loads toward the order comes in pieces at the lowest priority.
    await link({ rateBytesPerS: CAP, linkClass: LinkClass.CABLE })
    // Its On board line says how far, how fast and how long.
    const loading = await until('a loading line with a rate', 120_000, () => {
      const s = terrainHeld()
      return s && s.rate > 0 && s.loadingBytes > 0 && s.waitsBytes === 0 ? s : undefined
    }).catch((e: Error) => {
      throw new Error(`${e.message}; last: ${JSON.stringify(terrainHeld() ?? null)}`)
    })
    const said = heldText(loading, 0)
    if (!/^\d+%$/.test(said.text) || !/\/s · ~/.test(said.meta) || !/ of .* loaded( from \S+)?$/.test(said.title ?? '')) throw new Error(`its line reads "${said.text}", "${said.meta}", "${said.title}"`)
    // The cap holds, and data keeps coming: what the node takes in over 20 s while loading (its held data is said every
    // 3 s). Its link also serves the operator node's own loads (step 4 asks the faster holder), so it may take in
    // less. The line's own rate averages 30 s, which at first still holds the reach loaded uncapped just before.
    const r0 = received()
    const t0 = Date.now()
    await sleep(20_000)
    const measured = ((received() - r0) * 1000) / (Date.now() - t0)
    if (measured > CAP * 1.2 || measured < 1024) throw new Error(`loading at ${Math.round(measured)} B/s over a ${CAP} B/s link`)
    pass(`on a ${CAP / 1024} KB/s cable it takes in ${(measured / 1024).toFixed(0)} KB/s; its On board line reads "Terrain ${said.text} · ${said.meta}" (${said.title})`)

    // The same order as the idle one, given meanwhile, reaches the operator node as fast as on an idle link: the
    // same route planned, so only the link differs.
    const busy = await nearTimes()
    if (busy.ms > idleMs + 1_000) throw new Error(`a cancel took ${busy.all.join(', ')} ms while loading, ${idle.all.join(', ')} ms idle`)
    pass(`while it loads a cancel's record is heard in ${busy.all.join(', ')} ms (idle: ${idle.all.join(', ')} ms)`)
    // Back to the order given anyway, to watch it clear.
    id = String(await move(far, true))

    // Back on radio mid-square (a megabyte of its pieces in): the load stops, the pieces kept.
    await until('a square part-loaded', 120_000, () => {
      const s = terrainHeld()
      return s && s.loadingBytes >= 1_000_000 ? s : undefined
    })
    const before = entityToHeld(entities.get('node-asset-r')!)!
    await link({ rateBytesPerS: CAP, linkClass: LinkClass.RADIO })
    // The pieces already asked for finish (four at most); then nothing more.
    await sleep(8_000)
    const s0 = received()
    await sleep(10_000)
    const stopped = received() - s0
    if (stopped > 100_000) throw new Error(`${stopped} bytes arrived in 10 s after going back on radio`)
    pass(`back on radio mid-square, the load stops: ${(stopped / 1024).toFixed(0)} KB in 10 s`)

    // Cut, then on an uncapped cable: it finishes from the pieces held, and only what was missing crosses.
    await link({ cut: true })
    await sleep(3_000)
    await link({})
    // Its node now holds toward the order's target too: once loaded, the finding clears.
    const cleared = await until('the finding cleared once loaded', 300_000, () => {
      const o = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
      return o && !o.findings.some((f) => f.id === 'data') && o.ready.some((l) => l.critical && l.state === ReadyState.OK) ? o : undefined
    })
    const ok = cleared.ready.find((l) => l.critical)!
    pass(`loaded toward it, the finding clears: ${ok.held} of ${ok.wanted} squares along the route held`)
    // It finished from the pieces it held when it went on radio: the square it stopped on, its log says, resumed from
    // at least those, and no square came twice.
    const log = assetLog()
    const stop = [...log.matchAll(/off a cable: the load stops id="([0-9a-f]+)" held=(\d+) of=(\d+)/g)].at(-1)
    if (!stop) throw new Error('no load stopped on going back on radio')
    const [, stoppedId, heldAt] = stop
    const done = log.match(new RegExp(`object loaded in pieces id="${stoppedId}" pieces=(\\d+) resumed=(\\d+)`))
    if (!done || Number(done[2]) < Number(heldAt)) throw new Error(`the square stopped with ${heldAt} pieces held ${done ? `resumed from ${done[2]}` : 'never finished'}`)
    const loads = [...log.matchAll(/object loaded in pieces id="([0-9a-f]+)"/g)].map((m) => m[1])
    const twice = loads.filter((id, i) => loads.indexOf(id) !== i)
    if (twice.length) throw new Error(`${twice.length} squares loaded twice`)
    const crossed = entityToHeld(entities.get('node-asset-r')!)!.receivedBytes - before.receivedBytes
    pass(`stopped on radio with ${heldAt} of ${stop[3]} pieces in, cut, back on a cable: that square resumed from ${done[2]}, no square loaded twice (${loads.length} loads, ${(crossed / 1e6).toFixed(0)} MB since)`)
    // On radio while the store signs new revisions (one about every 25 s as it makes squares), the order stays ready:
    // the edition held whole stays in force until a newer one is whole, though the store lists only its newest.
    await link({ linkClass: LinkClass.RADIO })
    await sleep(75_000)
    const still = entities.get(`check-${alphaId}`)?.routeCheck?.orders.find((o) => o.taskId === id)
    const stillLine = still?.ready.find((l) => l.critical)
    if (!stillLine || stillLine.state !== ReadyState.OK) throw new Error(`on radio its order's readiness: ${JSON.stringify(still?.ready ?? null)}`)
    pass(`on radio for 75 s of new revisions, the order stays ready: ${stillLine.held} of ${stillLine.wanted} squares, ${terrainHeld()?.edition} in force`)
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
