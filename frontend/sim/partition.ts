import { create } from '@bufbuild/protobuf'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Disposition, EntitySchema, Template } from '../src/gen/c2/v1alpha/entity_pb'
import type { Zone } from '../src/data/zones'
import { NodeClient } from '../src/lib/nodeClient'
import { zoneToEntity } from '../src/proto/convert'

/**
 * Splits the mesh and heals it, checking that both sides settle on one picture. With both nodes
 * and the sim running (`npm run dev`), `npm run sim:partition` connects to each node as an
 * operator, cuts the link, draws a zone and classifies a track on the operator's side, checks an
 * order to the far side is refused, heals, and waits for both nodes to hold the same zones,
 * classifications, tasks and alerts. `--seconds N` sets how long the cut lasts (default 60).
 */

declare const process: { env: Record<string, string | undefined>; argv: string[]; exit(code?: number): never }

const OPS_URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const ASSET_URL = process.env.C2_ASSET_URL ?? 'ws://localhost:7071/api'
const arg = process.argv.indexOf('--seconds')
const CUT_SECONDS = arg >= 0 ? Number(process.argv[arg + 1]) : 60

/** What one node holds, reduced to what must agree across the mesh. */
class View {
  zones = new Map<string, string>()
  dispositions = new Map<string, Disposition>()
  tracks = new Set<string>()
  assets = new Map<string, string>()
  tasks = new Map<string, bigint>()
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
        this.tracks.delete(e.entityId)
        this.dispositions.delete(e.entityId)
        return
      }
      if (t === Template.GEO) this.zones.set(e.entityId, e.aliases?.name ?? '')
      if (t === Template.ASSET) this.assets.set(e.entityId, e.aliases?.name ?? '')
      if (t === Template.TRACK) {
        this.tracks.add(e.entityId)
        if (e.overrides?.overrides.length) this.dispositions.set(e.entityId, e.milView?.disposition ?? 0)
      }
    }
    this.client.onTask = (_type, t) => this.tasks.set(t.taskId, t.statusVersion)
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

async function main() {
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
  const refused = await ops.client
    .request({ case: 'createTask', value: { assigneeId: assetId, spec: { spec: { case: 'hold', value: {} } } } })
    .then(
      () => '',
      (e: Error) => e.message,
    )
  if (!refused.includes('unreachable')) throw new Error(`an order across the cut was not refused (${refused || 'accepted'})`)
  if (asset.zones.has(zone.id)) throw new Error('the zone crossed a cut link')
  pass(`zone drawn and ${trackId} classified on the operator side; an order across the cut refused`)

  console.log(`     holding the cut for ${CUT_SECONDS}s`)
  await sleep(CUT_SECONDS * 1000)

  // Heal, and wait for one truth.
  await ops.client.request({ case: 'setLinkImpairment', value: { impairment: NO_IMPAIRMENT } })
  await until('the nodes seeing each other again', 15_000, () => ops.peersUp.size > 0 && asset.peersUp.size > 0)
  pass('link healed')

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
