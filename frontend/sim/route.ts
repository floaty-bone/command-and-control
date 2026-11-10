import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Task as PbTask } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { create } from '@bufbuild/protobuf'
import { EntitySchema } from '../src/gen/c2/v1alpha/entity_pb'
import { entityToPreset, epoch, planToProto, zoneToEntity, pointToEntity, presetToEntity, routeTableFromProto, THREAT_RANGE_PATH, trackToEntity } from '../src/proto/convert'
import { markedPoint } from '../src/data/points'
import { BASE } from '../src/data/tasks'
import type { Track } from '../src/data/tracks'
import { NO_AVOIDING_ROUTE } from '../src/data/route'
import { idOf, startMesh, until } from './testMesh'

/**
 * Settings, presets and routes on the wire (ROUTE_PLANNING_PLAN step 1.2), across a mesh of its own: two operators and
 * ALPHA-1's node (ports 7210-7212): `npm run sim:route`. The settings table is served; a preset saved on one operator
 * is seen on the other, and an order given there naming it reaches the asset's node with its plan and a route planned
 * from the preset's settings under the order's own; a typo is refused across the mesh; an order with no plan, as from an
 * older client, is Auto. ALPHA-1's node plans the route (step 4.2): its points, cost and the direct line beside it.
 * Contested (step 4.3): an order past a marked threat goes round its reach; one whose corridor the reach fills is
 * refused with what the least exposed route takes, and flown through once given again with exposure Minimise. Stored
 * routes (step 4.3c): Back from B home on every order, and Lost link to a landing site marked near B, left out where
 * the best divert is home. Re-planning in flight (step 6.1): a keep-out going opens a faster way, and one proposal is put;
 * a keep-out activated across the route forces one re-plan, which says what changed and what was done; both again from
 * ALPHA-1's own node with its link cut, seen on the operator's node once healed; Use flies a proposal.
 * `C2_NODE_BIN` uses another build; `KEEP=1` leaves the mesh up afterwards, for a look in the browser.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

/** A value as JSON with its keys in order, so two objects with the same fields compare equal. */
const canon = (v: unknown): string =>
  JSON.stringify(v, (_k, x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([p], [q]) => p.localeCompare(q))) : x))

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function operator(port: number, name: string) {
  const entities = new Map<string, Entity>()
  const tasks = new Map<string, PbTask>()
  const peersUp = new Set<string>()
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name })
  c.onEntity = (_type, e) => entities.set(e.entityId, e)
  c.onTask = (_type, t) => tasks.set(t.taskId, t)
  c.onPeer = (p) => (p.up ? peersUp.add(p.nodeId) : peersUp.delete(p.nodeId))
  await c.connect()
  await c.subscribe({ templates: [Template.PRESET, Template.ASSET, Template.TRACK, Template.POINT, Template.GEO], tasks: true })
  return { c, entities, tasks, peersUp }
}

async function main() {
  const mesh = await startMesh([
    { id: 'ops-a', role: 'operator', port: 7210, zenoh: 7660 },
    { id: 'ops-b', role: 'operator', port: 7211, zenoh: 7661 },
    { id: 'asset-r', role: 'asset', port: 7212, zenoh: 7662, assets: ['ALPHA-1'], args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const a = await operator(7210, 'route-a')
    const b = await operator(7211, 'route-b')
    const alpha = idOf('ALPHA-1')
    await until('ALPHA-1 on B', 20_000, () => b.entities.get(alpha))

    const reply = await a.c.query({ body: { case: 'routeSettings', value: {} } })
    const table = routeTableFromProto(reply.routeSettings!)
    const floor = table.settings.find((s) => s.key === 'floor')
    if (table.presets.length !== 4 || floor?.numbers.contested !== 60 || table.settings.length < 60) throw new Error(`table: ${table.settings.length} settings`)
    pass(`the node serves the settings table: ${table.settings.length} settings, ${table.presets.map((p) => p.name).join(', ')}`)

    const night = { id: 'preset-night-check', name: 'Night low', base: 'contested', settings: { floor: 45, cost_index: 0.2 }, choices: { models: 'ecmwf' } }
    await a.c.request({ case: 'publishEntity', value: { entity: presetToEntity(night) } })
    const seen = await until('the preset on B', 20_000, () => {
      const e = b.entities.get(night.id)
      return e ? entityToPreset(e) : undefined
    })
    if (canon(seen) !== canon(night)) throw new Error(`preset read back as ${JSON.stringify(seen)}`)
    pass('a preset saved on one operator is seen on the other, as saved')

    const order = (plan?: Parameters<typeof planToProto>[0]) =>
      b.c.request({
        case: 'createTask',
        value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: { latDeg: 31.07, lonDeg: -7.93 } } } }, ...(plan ? { plan: planToProto(plan) } : {}) },
      })
    const id = await order({ preset: night.id, settings: { reserve_at_b: 20 }, choices: {} })
    const task = await until('the order on A, from the asset node', 20_000, () => {
      const t = a.tasks.get(id)
      return t?.route?.points.length ? t : undefined
    })
    const used = task.route!.settingsUsed
    if (task.plan?.preset !== night.id || used.floor !== 45 || used.cost_index !== 0.2 || used.reserve_at_b !== 20 || used.threat_buffer !== 1000) {
      throw new Error(`plan ${JSON.stringify(task.plan)} used ${JSON.stringify(used)}`)
    }
    // Planned on ALPHA-1's node (step 4.2): from where it is to the point, each point placed in time with why it is
    // there, its cost, and the direct line beside it.
    const r = task.route!
    const pts = r.points
    const last = pts[pts.length - 1]
    if (pts.length < 2 || Math.abs((last.at?.latDeg ?? 0) - 31.07) > 1e-6 || Math.abs((last.at?.lonDeg ?? 0) + 7.93) > 1e-6) throw new Error(`route ends at ${JSON.stringify(last.at)}`)
    if (!pts.every((p, i) => p.why && (i === 0 || Number(p.at!.timeMs) >= Number(pts[i - 1].at!.timeMs)))) throw new Error(`points ${JSON.stringify(pts.map((p) => p.why))}`)
    if (!r.cost || !(r.cost.timeS > 0) || !(r.cost.fuelUsed > 0) || !r.options.some((o) => o.label === 'Direct')) throw new Error(`cost ${JSON.stringify(r.cost)} options ${r.options.map((o) => o.label)}`)
    if (!r.modelSource.startsWith('delta-vtol') || !r.note.includes('No weather held')) throw new Error(`model "${r.modelSource}", note "${r.note}"`)
    pass(
      `an order naming it reaches ALPHA-1's node with its plan, planned there: ${pts.length} points, ${Math.round(r.cost.timeS / 60)} min, ${r.cost.fuelUsed.toFixed(1)} kg, reserve ${r.cost.reserveAtB.toFixed(0)}%, options ${r.options.map((o) => o.label).join(', ')}; floor 45, reserve 20, threat buffer 1000 from Contested`,
    )

    // Its ways out (step 4.3c): Back home from B, from when and with what it arrives; the best divert is home, so no
    // Lost link.
    const near = (p: { latDeg: number; lonDeg: number } | undefined, lat: number, lon: number) => !!p && Math.abs(p.latDeg - lat) < 1e-6 && Math.abs(p.lonDeg - lon) < 1e-6
    const backOf = (route: NonNullable<PbTask['route']>) => {
      const back = route.stored.find((s) => s.kind === 'back')
      const end = route.points[route.points.length - 1]
      const first = back?.points[0]
      const home = back?.points[back.points.length - 1]
      if (!back || back.to !== 'Home' || !back.cost || !first || !near(first.at, end.at!.latDeg, end.at!.lonDeg) || !near(home?.at, BASE.lat, BASE.lon)) {
        throw new Error(`back: ${JSON.stringify(route.stored.map((s) => [s.kind, s.to, s.points.length, s.note]))}`)
      }
      if (Number(first.at!.timeMs) !== Number(end.at!.timeMs) || Math.abs(first.fuelLeft - end.fuelLeft) > 1e-6) throw new Error(`back leaves at ${first.at!.timeMs} with ${first.fuelLeft}, the route arrives at ${end.at!.timeMs} with ${end.fuelLeft}`)
      return back
    }
    const back = backOf(r)
    if (r.stored.some((s) => s.kind === 'lost_link')) throw new Error(`a lost link where home is the best divert: ${r.stored.map((s) => s.to)}`)
    pass(`stored with it: Back home from B, ${back.points.length} points, ${Math.round(back.cost!.timeS / 60)} min, leaving when and with what it arrives; no Lost link, home being the best divert`)

    const typo = await order({ preset: 'range', settings: { flor: 100 }, choices: {} }).then(
      () => null,
      (e: unknown) => String(e),
    )
    if (!typo?.includes('Unknown setting: flor')) throw new Error(`typo: ${typo ?? 'accepted'}`)
    pass('a typo in a setting is refused, by name')

    const old = await order()
    const auto = await until('the older order', 20_000, () => {
      const t = a.tasks.get(old)
      return t?.route ? t : undefined
    })
    if (auto.plan?.preset !== 'auto' || auto.route?.preset !== 'range') throw new Error(`older order: ${JSON.stringify(auto.plan)} ${auto.route?.preset}`)
    pass('an order with no plan, as from an older client, is Auto, and planned as Range with nothing in the way')

    // Contested: a marked threat 30 km east of ALPHA-1 (at home, 31.72 N 7.85 W), across its way to a point 57 km east.
    const sim = new NodeClient('ws://localhost:7210/api', { role: ClientRole.WORKLOAD, name: 'route-sim' })
    await sim.connect()
    const now = (Date.now() - epoch()) / 1000
    const sam = (id: string, name: string, rangeM: number): Track => ({
      id,
      name,
      contactId: '',
      platform: 'vehicle',
      disposition: 'hostile',
      decisions: {},
      threat: true,
      highValue: false,
      threatRangeM: rangeM,
      lat: 31.72,
      lon: -7.53,
      alt: 0,
      heading: 0,
      speed: 0,
      quality: 10,
      hits: 5,
      firstSeen: now,
      lastSeen: now,
      trackedBy: [],
      primaryId: null,
      decorrelatedFrom: null,
    })
    const threats: Track[] = [sam('trk-sam-route', 'SAM-1', 5_000)]
    const beat = setInterval(() => {
      for (const t of threats) void sim.request({ case: 'publishEntity', value: { entity: trackToEntity({ ...t, lastSeen: (Date.now() - epoch()) / 1000 }, now) } }).catch(() => {})
    }, 1000)
    try {
      await until('SAM-1 on both operators', 20_000, () => a.entities.get('trk-sam-route') && b.entities.get('trk-sam-route'))
      const east = (plan: Parameters<typeof planToProto>[0]) =>
        b.c.request({ case: 'createTask', value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: { latDeg: 31.72, lonDeg: -7.25 } } } }, plan: planToProto(plan) } })
      const planned = (id: string) => until(`order ${id} planned`, 120_000, () => a.tasks.get(id)?.route?.points.length ? a.tasks.get(id)!.route! : undefined)
      // A landing site an operator marks 4 km north-east of where the order ends: the best divert from there.
      const ls = markedPoint([], 'poi-ls-route', 31.745, -7.22, 'route-a', now, true)
      await a.c.request({ case: 'publishEntity', value: { entity: pointToEntity(ls, now) } })
      await until('the landing site on the asset side', 20_000, () => b.entities.get('poi-ls-route'))
      const round = await planned(await east({ preset: 'auto', settings: {}, choices: {} }))
      if (round.preset !== 'contested' || round.cost!.exposedS !== 0 || round.points.some((p) => p.exposed)) {
        throw new Error(`round it: ${round.preset}, ${round.cost?.exposedS} s exposed`)
      }
      const off = Math.max(...round.points.map((p) => Math.abs((p.at?.latDeg ?? 31.72) - 31.72) * 111_000))
      if (off < 6_000) throw new Error(`only ${Math.round(off)} m off the line, inside the reach`)
      pass(`an order past SAM-1 is Auto Contested and goes round its reach, ${(off / 1000).toFixed(1)} km off the line, 0 s exposed; options ${round.options.map((o) => o.label).join(', ')}`)
      const home = backOf(round)
      const lost = round.stored.find((s) => s.kind === 'lost_link')
      const there = lost?.points[lost.points.length - 1]
      if (!lost || lost.to !== ls.name || !lost.cost || !near(there?.at, ls.lat, ls.lon)) throw new Error(`lost link: ${JSON.stringify(round.stored.map((s) => [s.kind, s.to, s.points.length, s.note]))}`)
      if (home.points.some((p) => p.exposed) || lost.points.some((p) => p.exposed)) throw new Error("a stored route inside SAM-1's reach")
      pass(`stored with it: Back home ${Math.round(home.cost!.timeS / 60)} min and Lost link to ${lost.to} ${Math.round(lost.cost!.timeS)} s, the best divert from B, both clear of SAM-1`)

      // A reach of 9 km (8 km and Contested's 1 km buffer) across a corridor held at 10 km wide: nothing avoids it. The
      // range is an operator's judgement, set over what its publisher reports.
      await a.c.request({
        case: 'overrideEntity',
        value: { entityId: 'trk-sam-route', fieldPath: THREAT_RANGE_PATH, value: create(EntitySchema, { targetPriority: { threat: true, threatRangeM: 8_000 } }) },
      })
      await until('SAM-1 at 8 km on the asset side', 20_000, () => b.entities.get('trk-sam-route')?.targetPriority?.threatRangeM === 8_000)
      const narrow = { preset: 'contested', settings: { corridor_width: 10 }, choices: {} }
      const refused = await east(narrow).then(
        () => null,
        (e: unknown) => String(e instanceof Error ? e.message : e),
      )
      if (!refused?.startsWith(`${NO_AVOIDING_ROUTE} SAM-1's reach: the least exposed is `)) throw new Error(`refused: ${refused ?? 'accepted'}`)
      pass(`with nothing clear of it, refused: "${refused}"`)
      const through = await planned(await east({ ...narrow, choices: { exposure_mode: 'minimise' } }))
      const into = through.points.findIndex((p) => p.why === "Into SAM-1's reach")
      if (!(through.cost!.exposedS > 0) || into < 1 || !through.points[into].exposed || through.points[into - 1].exposed) {
        throw new Error(`through: ${through.cost?.exposedS} s, ${JSON.stringify(through.points.map((p) => [p.why, p.exposed]))}`)
      }
      if (!refused.includes(`is ${Math.round(through.cost!.exposedS)} s inside it`)) throw new Error(`the refusal said "${refused}", flown ${through.cost!.exposedS} s`)
      pass(`given again with exposure Minimise it is flown through: ${Math.round(through.cost!.exposedS)} s exposed, as the refusal said, its way in and out marked`)
    } finally {
      // Kept beating under KEEP, so the threat stays in the picture for a look.
      if (!process.env.KEEP) clearInterval(beat)
    }

    // Re-planning in flight (step 6.1). ALPHA-1 is held still at home, so each order stays live from where it starts.
    // To a point 29 km north; a keep-out astride the line half way.
    const north = { latDeg: 31.98, lonDeg: -7.85 }
    const mid = { lat: 31.85, lon: -7.85 }
    const keepOut = (id: string, name: string, active?: { start: number; end: number }[]) =>
      zoneToEntity({ id, name, kind: 'keepOut', shape: { circle: { center: mid, radiusM: 3000 } }, ...(active ? { active } : {}) } as never)
    // A threshold a few seconds' detour passes: the order's own setting, as an operator may give it.
    const quick = { preset: 'range', settings: { propose_if_time_saved: 0.25 }, choices: {} }
    type Op = Awaited<ReturnType<typeof operator>>
    const give = (op: Op) =>
      op.c.request({ case: 'createTask', value: { assigneeId: alpha, spec: { spec: { case: 'moveTo', value: { point: north } } }, plan: planToProto(quick) } })
    const offLine = (pts: { at?: { latDeg: number; lonDeg: number } }[]) => Math.max(...pts.map((p) => Math.abs((p.at?.lonDeg ?? -7.85) + 7.85) * 95_000))
    const routeLog = (t: PbTask | undefined) => (t?.history ?? []).filter((h) => h.kind === 8)
    const nowS = () => (Date.now() - epoch()) / 1000
    const wait = (ms: number) => new Promise((res) => setTimeout(res, ms))

    // Both cases on an operator's node, and again from ALPHA-1's own node with the link cut.
    const replanning = async (op: Op, tag: string, cut: boolean) => {
      const say = cut ? ' with the link cut' : ''
      // A faster way opening: planned round R-OPEN, which then goes. A new run opening a corridor takes the same path
      // after its search: a route that beats what is left.
      await op.c.request({ case: 'publishEntity', value: { entity: keepOut(`zone-open${tag}`, `R-OPEN${tag}`) } })
      await until('R-OPEN held', 10_000, () => op.entities.get(`zone-open${tag}`))
      await wait(1500)
      const id = await give(op)
      const round = await until(`order ${id} planned round R-OPEN`, 120_000, () => (op.tasks.get(id)?.route?.points.length ? op.tasks.get(id) : undefined))
      if (offLine(round.route!.points) < 3_000) throw new Error(`not round R-OPEN: ${offLine(round.route!.points)} m off the line`)
      await wait(12_000)
      if (op.tasks.get(id)?.proposal) throw new Error(`a proposal with R-OPEN still there: ${op.tasks.get(id)?.proposal?.label} ${op.tasks.get(id)?.proposal?.saving}`)
      await op.c.request({ case: 'deleteEntity', value: { entityId: `zone-open${tag}` } })
      const proposed = await until(`a proposal on ${id}`, 60_000, () => op.tasks.get(id)?.proposal)
      // One proposal: still the same one a while on.
      await wait(15_000)
      const after = op.tasks.get(id)!
      if (after.proposal?.id !== proposed.id || routeLog(after).length !== 1) throw new Error(`proposals: ${after.proposal?.id} vs ${proposed.id}, ${routeLog(after).map((h) => h.detail)}`)
      if (proposed.cutOff !== cut || !routeLog(after).every((h) => h.cutOff === cut)) throw new Error(`cut off: ${proposed.cutOff}`)
      pass(`R-OPEN${tag} gone${say}: one proposal on the order, "${proposed.label}" · ${proposed.saving}${cut ? ', marked as found cut off' : ''}`)

      // An activated zone: an order on the direct line, then R-ACT across it, in force from now.
      const direct = await give(op)
      const line = await until(`order ${direct} planned`, 120_000, () => (op.tasks.get(direct)?.route?.points.length ? op.tasks.get(direct) : undefined))
      if (offLine(line.route!.points) > 500) throw new Error(`not the direct line: ${offLine(line.route!.points)} m`)
      await op.c.request({ case: 'publishEntity', value: { entity: keepOut(`zone-act${tag}`, `R-ACT${tag}`, [{ start: nowS() - 60, end: nowS() + 3 * 3600 }]) } })
      const forced = await until(`order ${direct} re-planned`, 90_000, () => {
        const t = op.tasks.get(direct)
        return t && routeLog(t).length ? t : undefined
      })
      const why = routeLog(forced)[0].detail
      if (!why.startsWith(`R-ACT${tag} active `) || !why.includes(' · re-planned round it, ') || forced.note !== why || forced.route!.note !== why) throw new Error(`forced: "${why}", note "${forced.note}"`)
      if (offLine(forced.route!.points) < 3_000) throw new Error(`re-planned only ${offLine(forced.route!.points)} m off the line`)
      await wait(15_000)
      const later = routeLog(op.tasks.get(direct))
      if (later.length !== 1 || later[0].cutOff !== cut) throw new Error(`forced re-plans: ${JSON.stringify(later.map((h) => [h.detail, h.cutOff]))}`)
      pass(`R-ACT${tag} activated across the route${say}: one forced re-plan, "${why}"`)
      await op.c.request({ case: 'deleteEntity', value: { entityId: `zone-act${tag}` } })
      return { direct }
    }
    await replanning(a, '', false)

    // The link cut: ALPHA-1's node hears no operator node; a client of its own gives the orders.
    const onAsset = await operator(7212, 'route-r')
    const link = (cut: boolean) => a.c.request({ case: 'setLinkImpairment', value: { impairment: { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut }, node: 'asset-r' } })
    await link(true)
    await until('asset-r cut off', 30_000, () => !a.peersUp.has('asset-r'))
    const cutRun = await replanning(onAsset, '-C', true)
    await link(false)
    await until('the link back', 30_000, () => a.peersUp.has('asset-r'))
    const seenCut = await until('the forced re-plan on ops-a', 60_000, () => {
      const t = a.tasks.get(cutRun.direct)
      return t && routeLog(t).length ? t : undefined
    })
    pass(`healed, ops-a has what was done cut off: "${routeLog(seenCut)[0].detail}", marked ${routeLog(seenCut)[0].cutOff ? 'cut off' : 'NOT cut off'}`)

    // Use: a fresh proposal with the link up, flown.
    await a.c.request({ case: 'publishEntity', value: { entity: keepOut('zone-open-u', 'R-OPEN-U') } })
    await until('R-OPEN-U on asset-r', 10_000, () => onAsset.entities.get('zone-open-u'))
    await wait(1500)
    const u = await give(a)
    await until(`order ${u} planned`, 120_000, () => a.tasks.get(u)?.route?.points.length)
    await a.c.request({ case: 'deleteEntity', value: { entityId: 'zone-open-u' } })
    const p = await until(`a proposal on ${u}`, 60_000, () => a.tasks.get(u)?.proposal)
    await a.c.request({ case: 'decideRoute', value: { taskId: u, proposalId: p.id, use: true } })
    const usedRoute = await until('the proposal flown', 20_000, () => {
      const t = a.tasks.get(u)
      return t && !t.proposal && t.route?.note.startsWith('Proposal used: ') ? t : undefined
    })
    if (offLine(usedRoute.route!.points) > 500 || usedRoute.route!.stored.length === 0 || !(usedRoute.route!.cost!.reserveAtB > 0)) throw new Error(`used: ${offLine(usedRoute.route!.points)} m off, ${usedRoute.route!.stored.length} stored, reserve ${usedRoute.route!.cost?.reserveAtB}`)
    pass(`Use flies it: "${usedRoute.route!.note}", its ways out kept`)
    // Under KEEP, one proposal left waiting, for a look in the browser.
    if (process.env.KEEP) {
      await a.c.request({ case: 'publishEntity', value: { entity: keepOut('zone-open-k', 'R-OPEN-K') } })
      await until('R-OPEN-K on asset-r', 10_000, () => onAsset.entities.get('zone-open-k'))
      await wait(1500)
      const k = await give(a)
      await until(`order ${k} planned`, 120_000, () => a.tasks.get(k)?.route?.points.length)
      await a.c.request({ case: 'deleteEntity', value: { entityId: 'zone-open-k' } })
      await until(`a proposal on ${k}`, 60_000, () => a.tasks.get(k)?.proposal)
      console.log(`left waiting: a proposal on ${k}`)
    }

    console.log(`sim:route: ${step} checks pass`)
  } finally {
    // Kept up until stopped: its nodes go with this process.
    if (process.env.KEEP) await new Promise(() => {})
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e) => {
    console.error('FAIL', e instanceof Error ? e.message : e)
    process.exit(1)
  },
)
