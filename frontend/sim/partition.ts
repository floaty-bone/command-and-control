import { create } from '@bufbuild/protobuf'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Disposition, EntitySchema, GeoDetailsSchema, Template, ZoneKind, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import type { Zone } from '../src/data/zones'
import { DeliveryState, TaskType } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { zoneToEntity } from '../src/proto/convert'

/**
 * Splits the mesh and heals it, checking that both sides settle on one picture. With both nodes
 * and the sim running (`npm run dev`), `npm run sim:partition` connects to each node as an
 * operator, cuts the link, draws a zone and classifies a track on the operator's side, checks an
 * order to the far side is held as pending rather than refused, heals, and waits for the order to
 * reach the asset's node and for both nodes to hold the same zones, classifications, tasks and alerts. `--seconds N` sets how long the cut lasts (default 60).
 *
 * `--three` runs it on three nodes instead: ops-1 cuts ops-2 off on its own, both operators edit the
 * same zone (a rename on one side, a new kind on the other) and classify the same track, and after
 * reconnecting all three must agree, with both zone edits kept and the later classification standing.
 */

declare const process: { env: Record<string, string | undefined>; argv: string[]; exit(code?: number): never }

const OPS_URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const ASSET_URL = process.env.C2_ASSET_URL ?? 'ws://localhost:7071/api'
const OPS2_URL = process.env.C2_OPS2_URL ?? 'ws://localhost:7072/api'
const THREE = process.argv.includes('--three')
const arg = process.argv.indexOf('--seconds')
const CUT_SECONDS = arg >= 0 ? Number(process.argv[arg + 1]) : 60

/** What one node holds, reduced to what must agree across the mesh. */
class View {
  /** Each zone as "name/kind", so a change to either shows. */
  zones = new Map<string, string>()
  zoneEntities = new Map<string, Entity>()
  dispositions = new Map<string, Disposition>()
  tracks = new Set<string>()
  /** The assets that can be told to hold, which the drill's held order goes to. */
  assets = new Map<string, string>()
  tasks = new Map<string, bigint>()
  pending = new Set<string>()
  alerts = new Map<string, string>()
  peersUp = new Set<string>()
  readonly client: NodeClient

  constructor(url: string) {
    this.client = new NodeClient(url, { role: ClientRole.OPERATOR, name: 'partition' })
    this.client.onEntity = (type, e) => {
      const gone = type === EventType.DELETED
      const t = e.ontology?.template
      if (gone) {
        this.zones.delete(e.entityId)
        this.zoneEntities.delete(e.entityId)
        this.tracks.delete(e.entityId)
        this.dispositions.delete(e.entityId)
        return
      }
      if (t === Template.GEO) {
        this.zones.set(e.entityId, `${e.aliases?.name ?? ''}/${e.geoDetails?.zoneKind ?? 0}`)
        this.zoneEntities.set(e.entityId, e)
      }
      if (t === Template.ASSET && e.taskCatalog?.taskTypes.includes(TaskType.HOLD)) this.assets.set(e.entityId, e.aliases?.name ?? '')
      if (t === Template.TRACK) {
        this.tracks.add(e.entityId)
        if (e.overrides?.overrides.length) this.dispositions.set(e.entityId, e.milView?.disposition ?? 0)
      }
    }
    this.client.onTask = (_type, t) => {
      this.tasks.set(t.taskId, t.statusVersion)
      if (t.deliveryState === DeliveryState.PENDING) this.pending.add(t.taskId)
      else this.pending.delete(t.taskId)
    }
    this.client.onAlert = (_type, a) => this.alerts.set(a.alertId, `${a.acknowledged}/${a.clearedTime ? 'cleared' : 'active'}`)
    this.client.onPeer = (p) => (p.up ? this.peersUp.add(p.nodeId) : this.peersUp.delete(p.nodeId))
  }

  /** Everything that must match, as one string per kind. */
  digest(): Record<string, string> {
    const sorted = <K, V>(m: Map<K, V>) => JSON.stringify([...m].map(([k, v]) => [String(k), String(v)]).sort())
    return {
      zones: sorted(this.zones),
      classifications: sorted(this.dispositions),
      tasks: sorted(this.tasks),
      alerts: sorted(this.alerts),
    }
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(200)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}

const NO_IMPAIRMENT = { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

const classify = (v: View, trackId: string, disposition: Disposition) =>
  v.client.request({
    case: 'overrideEntity',
    value: { entityId: trackId, fieldPath: 'mil_view.disposition', value: create(EntitySchema, { milView: { disposition } }) },
  })

async function three() {
  const [ops1, ops2, asset] = [new View(OPS_URL), new View(OPS2_URL), new View(ASSET_URL)]
  for (const v of [ops1, ops2, asset]) {
    await v.client.connect()
    await v.client.subscribe({ tasks: true, alerts: true })
  }
  await until('the three nodes seeing each other', 20_000, () => [ops1, ops2, asset].every((v) => v.peersUp.size === 2))
  // A track both operators hold (ops-2 may keep only its area of interest).
  const trackId = await until('a track both operators hold', 60_000, () => [...ops2.tracks].find((t) => ops1.tracks.has(t)))
  // A zone to edit from both sides.
  const zone: Zone = {
    id: `z-three-${Date.now().toString(36)}`,
    name: 'SHARED',
    kind: 'watch',
    shape: { circle: { center: { lat: 31.05, lon: -7.92 }, radiusM: 300 } },
  }
  await ops1.client.request({ case: 'publishEntity', value: { entity: zoneToEntity(zone) } })
  await until('the zone on ops-2', 10_000, () => ops2.zoneEntities.get(zone.id))
  pass('three nodes up; a shared zone and track on both operators')

  await ops1.client.request({ case: 'setLinkImpairment', value: { impairment: { ...NO_IMPAIRMENT, cut: true }, node: 'ops-2' } })
  await until('ops-2 cut off', 15_000, () => ops2.peersUp.size === 0 && !ops1.peersUp.has('ops-2') && !asset.peersUp.has('ops-2'))
  pass('ops-2 cut off: it reaches no one and no one reaches it, while ops-1 and asset-1 still see each other')

  // ops-1 renames the zone; ops-2, unaware, makes it a keep-out. Both classify the track, ops-2 last.
  await ops1.client.request({ case: 'publishEntity', value: { entity: zoneToEntity({ ...zone, name: 'SHARED NORTH' }) } })
  const theirs = ops2.zoneEntities.get(zone.id)!
  await ops2.client.request({
    case: 'publishEntity',
    value: { entity: create(EntitySchema, { ...theirs, geoDetails: create(GeoDetailsSchema, { zoneKind: ZoneKind.KEEP_OUT }) }) },
  })
  await classify(ops1, trackId, Disposition.SUSPICIOUS)
  await sleep(50)
  await classify(ops2, trackId, Disposition.HOSTILE)
  pass(`zone renamed on ops-1, made a keep-out on ops-2; ${trackId} classified on both`)

  console.log(`     holding the cut for ${CUT_SECONDS}s`)
  await sleep(CUT_SECONDS * 1000)

  await ops1.client.request({ case: 'setLinkImpairment', value: { impairment: NO_IMPAIRMENT, node: 'ops-2' } })
  await until('ops-2 back', 15_000, () => [ops1, ops2, asset].every((v) => v.peersUp.size === 2))
  pass('ops-2 reconnected')

  const want = `SHARED NORTH/${ZoneKind.KEEP_OUT}`
  let last: string[] = []
  await until('all three agreeing', 20_000, () => {
    const d = [ops1, ops2, asset].map((v) => v.digest())
    last = ['zones', 'tasks', 'alerts'].filter((k) => d[0][k] !== d[1][k] || d[0][k] !== d[2][k])
    return (
      last.length === 0 &&
      [ops1, ops2, asset].every((v) => v.zones.get(zone.id) === want) &&
      [ops1, ops2].every((v) => v.dispositions.get(trackId) === Disposition.HOSTILE)
    )
  }).catch((e: Error) => {
    const z = [ops1, ops2, asset].map((v) => v.zones.get(zone.id)).join(' | ')
    throw new Error(`${e.message}; differing: ${last.join(', ') || 'the edits'}; zone: ${z}`)
  })
  pass(`all three agree: the zone kept both edits ("SHARED NORTH", keep-out), and ${trackId} stands hostile`)

  await ops1.client.request({ case: 'deleteEntity', value: { entityId: zone.id } })
  console.log('three-node partition test passed')
  process.exit(0)
}

async function main() {
  if (THREE) return three()
  const ops = new View(OPS_URL)
  const asset = new View(ASSET_URL)
  for (const v of [ops, asset]) {
    await v.client.connect()
    await v.client.subscribe({ tasks: true, alerts: true })
  }
  await until('the nodes seeing each other', 20_000, () => ops.peersUp.size > 0 && asset.peersUp.size > 0)
  await until('a track on the operator side', 60_000, () => ops.tracks.size > 0)
  pass('both nodes up and seeing each other')

  // Cut. Each side should see the other go.
  await ops.client.request({ case: 'setLinkImpairment', value: { impairment: { ...NO_IMPAIRMENT, cut: true } } })
  await until('the asset node going down', 15_000, () => ops.peersUp.size === 0)
  pass('link cut; the asset node is unreachable from the operator side')

  // Work on the operator side while cut.
  const zone: Zone = {
    id: `z-partition-${Date.now().toString(36)}`,
    name: 'PARTITION',
    kind: 'watch',
    shape: { circle: { center: { lat: 31.63, lon: -8.0 }, radiusM: 400 } },
  }
  await ops.client.request({ case: 'publishEntity', value: { entity: zoneToEntity(zone) } })
  const trackId = [...ops.tracks][0]
  await ops.client.request({
    case: 'overrideEntity',
    value: {
      entityId: trackId,
      fieldPath: 'mil_view.disposition',
      value: create(EntitySchema, { milView: { disposition: Disposition.SUSPICIOUS } }),
    },
  })
  const assetId = [...ops.assets.keys()][0]
  const held = await ops.client.request({ case: 'createTask', value: { assigneeId: assetId, spec: { spec: { case: 'hold', value: {} } } } })
  await until('the held order pending on the operator side', 5_000, () => ops.pending.has(held))
  if (asset.tasks.has(held)) throw new Error('the held order crossed a cut link')
  if (asset.zones.has(zone.id)) throw new Error('the zone crossed a cut link')
  pass(`zone drawn and ${trackId} classified on the operator side; an order across the cut held as pending (${held})`)

  console.log(`     holding the cut for ${CUT_SECONDS}s`)
  await sleep(CUT_SECONDS * 1000)

  // Heal, and wait for one truth.
  await ops.client.request({ case: 'setLinkImpairment', value: { impairment: NO_IMPAIRMENT } })
  await until('the nodes seeing each other again', 15_000, () => ops.peersUp.size > 0 && asset.peersUp.size > 0)
  pass('link healed')
  const healed = Date.now()

  await until('the held order reaching the asset node', 15_000, () => asset.tasks.has(held) && (ops.tasks.get(held) ?? 0n) >= 1n)
  // Resent less and less often while the link was down, it goes at once when the far node is heard again.
  const after = (Date.now() - healed) / 1000
  if (after > 3) throw new Error(`the held order took ${after.toFixed(1)} s after the heal`)
  pass(`the held order reached the asset node ${after.toFixed(1)} s after the heal, under the same id, and the operator side took its copy`)

  let last: string[] = []
  await until('both nodes agreeing', 20_000, () => {
    const a = ops.digest()
    const b = asset.digest()
    last = Object.keys(a).filter((k) => a[k] !== b[k])
    return last.length === 0 && asset.zones.has(zone.id) && asset.dispositions.get(trackId) === Disposition.SUSPICIOUS
  }).catch((e: Error) => {
    throw new Error(`${e.message}; differing: ${last.join(', ') || 'the cut-time edits'}`)
  })
  pass(`both nodes agree: ${ops.zones.size} zones, ${ops.dispositions.size} classifications, ${ops.tasks.size} tasks, ${ops.alerts.size} alerts`)

  await ops.client.request({ case: 'deleteEntity', value: { entityId: zone.id } })
  console.log('partition test passed')
  process.exit(0)
}

main().catch((e: unknown) => {
  console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
  process.exit(1)
})
