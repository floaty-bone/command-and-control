import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { teamToEntity } from '../src/proto/convert'
import { idOf as id, startMesh, until, type MeshNode } from './testMesh'

/**
 * A team's job and its lead (NODE_AGENT_PLAN step 6). `npm run sim:lead` starts a test mesh of its own on ports
 * nothing else uses (7190 to 7193): an operator's node and three asset nodes, GOLF-7's and ALPHA-1's each with a
 * scripted agent that may act, HOTEL-8's and DELTA-4's without one. Then:
 *
 * - A team of only the agentless node's assets is refused, saying what to do instead.
 * - HAWK (ALPHA-1, GOLF-7, HOTEL-8) is given "Search AO" as a job. ALPHA-1, first of the members with an agent,
 *   leads, and orders every member, those on other nodes included.
 * - ALPHA-1's node is cut off. Within 45 s GOLF-7's node takes the lead, saying so, and its agent orders the members.
 * - Healed, ALPHA-1 is earlier in the succession and leads again; GOLF-7 stands down. One lead.
 *
 * `--keep` leaves the mesh running afterwards, for a browser on `?node=7190`, until stopped. `C2_NODE_BIN` and
 * `C2_AGENT_BIN` use other builds.
 */

declare const process: { argv: string[]; exit(code?: number): never }

const OPS: MeshNode = { id: 'ops-l', role: 'operator', port: 7190, zenoh: 7567 }
const NODES: (MeshNode & { agent: boolean })[] = [
  { id: 'asset-la', role: 'asset', port: 7191, zenoh: 7568, assets: ['ALPHA-1'], agent: true },
  { id: 'asset-lg', role: 'asset', port: 7192, zenoh: 7569, assets: ['GOLF-7'], agent: true },
  { id: 'asset-ln', role: 'asset', port: 7193, zenoh: 7570, assets: ['HOTEL-8', 'DELTA-4'], agent: false },
]
const KEEP = process.argv.includes('--keep')
const NO_IMPAIRMENT = { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

/** One node as an operator client sees it: its tasks, whom it hears, the assets it holds. */
class View {
  tasks = new Map<string, Task>()
  peersUp = new Set<string>()
  assets = new Set<string>()
  readonly client: NodeClient
  constructor(port: number, name: string) {
    this.client = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name })
    this.client.onTask = (_type, t) => this.tasks.set(t.taskId, t)
    this.client.onPeer = (p) => (p.up ? this.peersUp.add(p.nodeId) : this.peersUp.delete(p.nodeId))
    this.client.onEntity = (_type, e) => this.assets.add(e.entityId)
  }
  async open() {
    await this.client.connect()
    await this.client.subscribe({ templates: [Template.ASSET, Template.TEAM], tasks: true })
  }
  /** The team job's stints still running, by asset. */
  stints(group: string) {
    return [...this.tasks.values()].filter((t) => t.parentTaskId === group && t.spec?.spec.case === 'job' && live(t))
  }
  /** Orders a stint's agent gave. */
  ordersOf(stint: string) {
    return [...this.tasks.values()].filter((t) => t.parentTaskId === stint)
  }
}

const live = (t: Task) => ![TaskStatus.DONE_OK, TaskStatus.DONE_NOT_OK, TaskStatus.REPLACED].includes(t.status)

async function main() {
  const mesh = await startMesh([OPS, ...NODES])
  const dir = mesh.dir
  try {
    const ops = new View(OPS.port, 'lead')
    const views = new Map(NODES.map((n) => [n.id, new View(n.port, 'local')]))
    await ops.open()
    for (const v of views.values()) await v.open()
    const all = ['ALPHA-1', 'GOLF-7', 'HOTEL-8', 'DELTA-4'].map(id)
    await until('every node hearing ops-l and every asset', 30_000, () =>
      [...views.values()].every((v) => v.peersUp.has(OPS.id)) && all.every((a) => ops.assets.has(a)),
    )

    // Both agents run the same script: the lead orders each member to orbit, then waits.
    const script = join(dir, 'script.json')
    const orbit = (to: string, dlat: number) => ({ name: 'give_order', input: { to, order: 'orbit', lat: 31.06 + dlat, lon: -7.92, radius_m: 300 } })
    writeFileSync(
      script,
      JSON.stringify({
        replies: [],
        jobs: [
          {
            ask: 'Search AO',
            replies: [
              { calls: [orbit('ALPHA-1', 0)] },
              { calls: [orbit('GOLF-7', 0.004)] },
              { calls: [orbit('HOTEL-8', 0.008)] },
              { calls: [{ name: 'wait_for', input: { until: 'time', minutes: 10 } }] },
            ],
          },
        ],
      }),
    )
    for (const n of NODES.filter((n) => n.agent)) mesh.agent(n, `script:${script}`, 'asset')
    await until('both agents, as ops-l hears them', 20_000, () => NODES.filter((n) => n.agent).every((n) => ops.client.agents.get(n.id)?.up))
    pass('a test mesh: ops-l, and ALPHA-1 and GOLF-7 each on a node with an agent that may act, HOTEL-8 and DELTA-4 on one without')

    const team = (name: string, members: string[]) =>
      ops.client.request({ case: 'publishEntity', value: { entity: teamToEntity({ id: name.toLowerCase(), name, memberIds: members.map(id) }) } })
    await team('HAWK', ['ALPHA-1', 'GOLF-7', 'HOTEL-8'])
    await team('SLOW', ['HOTEL-8', 'DELTA-4'])
    const give = (teamId: string) => {
      const untilMs = Date.now() + 10 * 60_000
      const value = { intent: 'Search AO', assetIds: [teamId], areaId: '', maxOrders: 0, untilMs: BigInt(untilMs), onItsOwn: true, holdAtEnd: false, succession: [] }
      return ops.client.request({ case: 'createTask', value: { assigneeId: teamId, spec: { spec: { case: 'job', value } }, completeBefore: timestampFromMs(untilMs) } })
    }
    const refused = await give('slow').then(
      () => '',
      (e: Error) => e.message,
    )
    if (refused !== 'No one in SLOW has an agent that may take it: give the team an order') throw new Error(`SLOW: ${refused || 'taken'}`)
    pass(`SLOW, with no agent on any member's node: refused, "${refused}"`)

    // HAWK's job: ALPHA-1 leads, and orders every member.
    const first = await give('hawk')
    const stint = await until('the lead at ops-l', 15_000, () => ops.tasks.get(first))
    const group = stint.parentTaskId
    const job = stint.spec?.spec.case === 'job' ? stint.spec.spec.value : null
    if (stint.assigneeId !== id('ALPHA-1')) throw new Error(`led by ${stint.assigneeId}`)
    if (job?.succession.join() !== [id('ALPHA-1'), id('GOLF-7')].join()) throw new Error(`succession ${job?.succession}`)
    const hotel = views.get('asset-ln')!
    await until("ALPHA-1's orders to every member", 30_000, () => {
      const given = ops.ordersOf(first).map((t) => t.assigneeId)
      return ['ALPHA-1', 'GOLF-7', 'HOTEL-8'].every((cs) => given.includes(id(cs))) && hotel.ordersOf(first).length > 0
    })
    pass('HAWK given "Search AO": ALPHA-1 leads, GOLF-7 next, and ALPHA-1\'s agent ordered all three, HOTEL-8 on its own node')

    // ALPHA-1's node cut off: GOLF-7's takes over.
    const cutAt = Date.now()
    await ops.client.request({ case: 'setLinkImpairment', value: { impairment: { ...NO_IMPAIRMENT, cut: true }, node: 'asset-la' } })
    const golf = views.get('asset-lg')!
    const taken = await until("GOLF-7's node leading", 60_000, () => golf.stints(group).find((t) => t.assigneeId === id('GOLF-7')))
    const after = (Date.now() - cutAt) / 1000
    if (after > 45) throw new Error(`took ${after.toFixed(0)} s`)
    if (!taken.note.startsWith('GOLF-7 leads: ALPHA-1 unheard since')) throw new Error(`said: ${taken.note}`)
    await until("GOLF-7's agent ordering HOTEL-8", 30_000, () => hotel.ordersOf(taken.taskId).some((t) => t.assigneeId === id('HOTEL-8')))
    pass(`ALPHA-1's node cut off: ${after.toFixed(0)} s later GOLF-7 leads ("${taken.note}"), and its agent ordered HOTEL-8 on`)

    // Healed: ALPHA-1 leads again, GOLF-7 stands down.
    await ops.client.request({ case: 'setLinkImpairment', value: { impairment: NO_IMPAIRMENT, node: 'asset-la' } })
    const down = await until('GOLF-7 standing down', 40_000, () => {
      const t = golf.tasks.get(taken.taskId)
      return t && t.status === TaskStatus.DONE_OK && t
    })
    if (down.note !== 'Stood down: ALPHA-1 leads') throw new Error(`said: ${down.note}`)
    await until('one lead at ops-l', 20_000, () => {
      const s = ops.stints(group)
      return s.length === 1 && s[0].assigneeId === id('ALPHA-1')
    })
    pass('healed: GOLF-7 stood down ("Stood down: ALPHA-1 leads"), and ops-l sees one lead, ALPHA-1')
    if (KEEP) {
      console.log(`     kept running: the browser on ?node=${OPS.port}; stop this to end it`)
      await new Promise(() => {})
    }
  } finally {
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e: Error) => {
    console.error(`FAIL  ${e.message}`)
    process.exit(1)
  },
)
