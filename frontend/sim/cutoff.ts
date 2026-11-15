import { spawn, spawnSync, type ChildProcess } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createConnection } from 'node:net'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { AgentEventKind, ClientRole, type AgentEvent } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskLogKind, TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { assetToEntity, setEpoch } from '../src/proto/convert'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'

/**
 * A job carried through a lost link (NODE_AGENT_PLAN step 5). `npm run sim:cutoff` starts a test mesh of its own,
 * an operator's node and an asset's node with GOLF-7 and a scripted agent that may act, on ports nothing else
 * uses (7180 and 7181), so it runs beside `npm run dev`. Then, three jobs in turn:
 *
 * - *On its own*: the asset's node is cut off; the agent keeps ordering within the job and writes reports, marked
 *   as written cut off; healed, the operator's node has every report, in order, and heard what the agent said.
 * - *Ask each*: the agent's proposal is out when the link drops; it is withdrawn, GOLF-7 holds, and once healed it
 *   is put again, approved, and carried out.
 * - A person's order to GOLF-7 on the asset's side during the cut: the agent stands down and the job ends saying so.
 *
 * `--seconds N` sets how long the first cut lasts (default 50). `--keep` leaves the mesh running afterwards, for a
 * browser on `?node=7180`, until stopped. `C2_NODE_BIN` and `C2_AGENT_BIN` use other builds.
 */

declare const process: { env: Record<string, string | undefined>; argv: string[]; exit(code?: number): never; platform: string }

const EXE = process.platform === 'win32' ? '.exe' : ''
const NODE_BIN = process.env.C2_NODE_BIN ?? `../node/target/debug/c2-node${EXE}`
const AGENT_BIN = process.env.C2_AGENT_BIN ?? `../node/target/debug/c2-agent${EXE}`
const OPS = { id: 'ops-c', port: 7180, zenoh: 7557 }
const ASSET = { id: 'asset-c', port: 7181, zenoh: 7558 }
const arg = process.argv.indexOf('--seconds')
const CUT_SECONDS = arg >= 0 ? Number(process.argv[arg + 1]) : 50
const KEEP = process.argv.includes('--keep')
const NO_IMPAIRMENT = { loss: 0, latencyMs: 0, rateBytesPerS: 0, cut: false }

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(250)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}
const listening = (port: number) =>
  new Promise<boolean>((resolve) => {
    const s = createConnection({ port, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

/** One node as a client sees it: its tasks, whom it hears, and what agents said to this client. */
class View {
  tasks = new Map<string, Task>()
  peersUp = new Set<string>()
  heard: AgentEvent[] = []
  assets = new Set<string>()
  readonly client: NodeClient
  constructor(port: number, role: ClientRole, name: string) {
    this.client = new NodeClient(`ws://localhost:${port}/api`, { role, name })
    this.client.onTask = (_type, t) => this.tasks.set(t.taskId, t)
    this.client.onPeer = (p) => (p.up ? this.peersUp.add(p.nodeId) : this.peersUp.delete(p.nodeId))
    this.client.onAgentEvent = (e) => this.heard.push(e)
    this.client.onEntity = (_type, e) => this.assets.add(e.entityId)
  }
  async open() {
    await this.client.connect()
    await this.client.subscribe({ templates: [Template.ASSET], tasks: true })
  }
  /** The job's orders the agent gave, oldest first. */
  children(jobId: string) {
    return [...this.tasks.values()]
      .filter((t) => t.parentTaskId === jobId && (t.history[0]?.by ?? '').includes('/agent'))
      .sort((a, b) => Number((a.createTime?.seconds ?? 0n) - (b.createTime?.seconds ?? 0n)))
  }
}

const reports = (t: Task | undefined) => (t?.history ?? []).filter((h) => h.kind === TaskLogKind.REPORT)
const live = (t: Task) => ![TaskStatus.DONE_OK, TaskStatus.DONE_NOT_OK, TaskStatus.REPLACED].includes(t.status)

async function main() {
  const dir = mkdtempSync(join(tmpdir(), 'c2-cutoff-'))
  const children: ChildProcess[] = []
  const stop = () => {
    for (const c of children) c.kill()
  }
  try {
    for (const n of [OPS, ASSET]) if (await listening(n.port)) throw new Error(`port ${n.port} is in use: is a sim:cutoff already running?`)
    if (!process.env.C2_NODE_BIN) {
      const build = spawnSync('cargo', ['build', '-q', '-p', 'c2-node', '-p', 'c2-agent', '--manifest-path', '../node/Cargo.toml'], { stdio: 'inherit', shell: true })
      if (build.status !== 0) throw new Error('the node did not build')
    }
    const pki = spawnSync(NODE_BIN, ['pki', '--dir', join(dir, 'pki'), '--node', `${OPS.id}:operator`, '--node', `${ASSET.id}:asset`], { stdio: 'inherit' })
    if (pki.status !== 0) throw new Error('no certificates')
    const node = (n: typeof OPS, connect?: number) => {
      const args = ['--node-id', n.id, '--pki', join(dir, 'pki'), '--port', n.port, '--db', join(dir, `${n.id}.db`), '--listen', `tls/127.0.0.1:${n.zenoh}`]
      if (connect) args.push('--connect', `tls/127.0.0.1:${connect}`)
      children.push(spawn(NODE_BIN, args.map(String), { stdio: 'ignore' }))
    }
    node(ASSET)
    node(OPS, ASSET.zenoh)
    for (const n of [OPS, ASSET]) {
      const end = Date.now() + 30_000
      while (!(await listening(n.port))) {
        if (Date.now() > end) throw new Error(`${n.id} didn't start`)
        await sleep(250)
      }
    }

    // GOLF-7, kept heard on its node.
    const golf = INITIAL_ASSETS.find((a) => a.callsign === 'GOLF-7')!
    const workload = new NodeClient(`ws://localhost:${ASSET.port}/api`, { role: ClientRole.WORKLOAD, name: 'sim' })
    await workload.connect()
    // In real time: heard now, every time, so its node neither expires it nor calls its link down.
    const started = Date.now()
    setEpoch(started)
    const publish = () =>
      workload.request({ case: 'publishEntity', value: { entity: assetToEntity({ ...golf, lastHeard: (Date.now() - started) / 1000 }) } }).catch(() => {})
    await publish()
    const beat = setInterval(publish, 2000)

    const ops = new View(OPS.port, ClientRole.OPERATOR, 'cutoff')
    const asset = new View(ASSET.port, ClientRole.OPERATOR, 'local')
    await ops.open()
    await asset.open()
    await until('the nodes hearing each other', 20_000, () => ops.peersUp.has(ASSET.id) && asset.peersUp.has(OPS.id))
    await until('GOLF-7 at ops-c', 20_000, () => ops.assets.has(golf.id))

    // The asset's agent, scripted, with authority to act (as a test card would give it).
    const script = join(dir, 'script.json')
    const orbit = { to: 'GOLF-7', order: 'orbit', lat: 31.064, lon: -7.921, radius_m: 400 }
    const move = { to: 'GOLF-7', order: 'move_to', lat: 31.066, lon: -7.918 }
    const pause = { name: 'wait_for', input: { until: 'time', minutes: 0.25 } }
    const long = { name: 'wait_for', input: { until: 'time', minutes: 10 } }
    writeFileSync(
      script,
      JSON.stringify({
        replies: [],
        jobs: [
          {
            ask: 'Watch round GOLF-7',
            replies: [
              { calls: [{ name: 'give_order', input: orbit }] },
              { calls: [pause] },
              { calls: [{ name: 'give_order', input: move }] },
              { calls: [pause] },
              { calls: [{ name: 'give_order', input: orbit }] },
              { calls: [pause] },
              { calls: [{ name: 'give_order', input: move }] },
              { calls: [long] },
            ],
          },
          { ask: 'Hold the line', replies: [{ calls: [{ name: 'give_order', input: orbit }] }, { calls: [long] }] },
          { ask: 'Keep watch', replies: [{ calls: [{ name: 'give_order', input: orbit }] }, { calls: [long] }] },
        ],
      }),
    )
    const agentArgs = ['--node', `ws://localhost:${ASSET.port}/api`, '--model', `script:${script}`, '--jobs', join(dir, 'jobs'), '--role', 'asset', '--qualify']
    children.push(spawn(AGENT_BIN, agentArgs, { stdio: 'ignore' }))
    await until("asset-c's agent, as ops-c hears it", 20_000, () => ops.client.agents.get(ASSET.id)?.up)
    pass('a test mesh: ops-c and asset-c with GOLF-7, whose node runs an agent that may act')

    const cut = (on: boolean) => ops.client.request({ case: 'setLinkImpairment', value: { impairment: { ...NO_IMPAIRMENT, cut: on } } })
    const give = async (intent: string, onItsOwn: boolean) => {
      const untilMs = Date.now() + 5 * 60_000
      const value = { intent, assetIds: ['h7'], areaId: '', maxOrders: 0, untilMs: BigInt(untilMs), onItsOwn, holdAtEnd: false }
      return ops.client.request({
        case: 'createTask',
        value: { assigneeId: 'h7', spec: { spec: { case: 'job', value } }, completeBefore: timestampFromMs(untilMs) },
      }).catch((e: Error) => { throw new Error(`giving ${intent}: ${e.message}`) })
    }
    const cutOff = async () => {
      await cut(true)
      await until('asset-c cut off from ops-c', 20_000, () => !asset.peersUp.has(OPS.id) && !ops.peersUp.has(ASSET.id))
    }
    const heal = async () => {
      await cut(false)
      await until('the link back', 30_000, () => asset.peersUp.has(OPS.id) && ops.peersUp.has(ASSET.id))
    }

    // 1. On its own: it carries on through the cut, and what it reported comes back.
    const a = await give('Watch round GOLF-7', true)
    await until("the job's first order", 20_000, () => asset.children(a).length >= 1 && ops.tasks.get(a)?.status === TaskStatus.EXECUTING)
    await cutOff()
    const cutAt = Date.now()
    const before = asset.children(a).length
    pass(`job ${a} given On its own, its first order given; asset-c cut off`)
    await sleep(CUT_SECONDS * 1000)
    const during = asset.children(a).length - before
    const marked = reports(asset.tasks.get(a)).filter((h) => h.cutOff)
    if (during < 2) throw new Error(`only ${during} orders given while cut off`)
    if (marked.length < 2) throw new Error(`only ${marked.length} reports marked cut off`)
    if (reports(ops.tasks.get(a)).some((h) => h.cutOff)) throw new Error('a report crossed the cut')
    pass(`cut off for ${Math.round((Date.now() - cutAt) / 1000)} s, the agent gave ${during} orders within the job and wrote ${marked.length} reports, marked cut off`)
    await heal()
    const same = (t?: Task) => reports(t).map((h) => `${h.detail}|${h.cutOff}`).join('\n')
    await until("ops-c's copy of the job with every report", 20_000, () => same(ops.tasks.get(a)) === same(asset.tasks.get(a)))
    const said = marked.map((h) => h.detail)
    // Heard in the order said: each after the one before it.
    const inOrder = () => {
      const heard = ops.heard.filter((e) => e.conversationId === a)
      let at = -1
      for (const d of said) {
        at = heard.findIndex((e, i) => i > at && e.text.startsWith(d.slice(0, 40)))
        if (at < 0) return false
      }
      return true
    }
    await until('what the agent said while cut off, at ops-c', 20_000, inOrder)
    pass(`healed: ops-c has all ${reports(asset.tasks.get(a)).length} reports in order, ${marked.length} marked cut off, and heard them said, in order`)

    // 2. Ask each: a proposal out when the link drops is withdrawn, GOLF-7 holds, and it is put again once healed.
    const b = await give('Hold the line', false)
    const proposal = await until('the proposal at ops-c', 20_000, () =>
      ops.heard.find((e) => e.conversationId === b && e.kind === AgentEventKind.PROPOSAL),
    )
    await cutOff()
    const holding = await until('GOLF-7 holding for the job', 20_000, () =>
      asset.children(b).find((t) => t.spec?.spec.case === 'hold' && live(t)),
    )
    await until('the proposal withdrawn', 10_000, () => reports(asset.tasks.get(b)).some((h) => h.detail.startsWith('Withdrawn')))
    pass(`job ${b} given Ask each; its proposal out, then cut off: withdrawn, and GOLF-7 holds (${holding.name})`)
    await sleep(5000)
    if (asset.children(b).some((t) => t.spec?.spec.case === 'orbit')) throw new Error('it orbited without asking')
    await heal()
    const again = await until('the proposal put again', 30_000, () =>
      ops.heard.find((e) => e.conversationId === b && e.kind === AgentEventKind.PROPOSAL && e.proposalId !== proposal.proposalId),
    )
    await ops.client.request({ case: 'agentDecide', value: { conversationId: b, proposalId: again.proposalId, approve: true, nodeId: ASSET.id } })
    await until('the orbit, once approved', 20_000, () => asset.children(b).some((t) => t.spec?.spec.case === 'orbit' && live(t)))
    pass('healed: put again, approved at ops-c, and GOLF-7 orbits')

    // 3. A person's order on the asset's side during the cut: the agent stands down, and the job ends saying so.
    const c = await give('Keep watch', true)
    await until("the job's orbit", 20_000, () => asset.children(c).some((t) => t.spec?.spec.case === 'orbit'))
    await cutOff()
    await asset.client.request({ case: 'createTask', value: { assigneeId: 'h7', spec: { spec: { case: 'returnToBase', value: {} } } } })
    const ended = await until('the job standing down', 20_000, () => {
      const t = asset.tasks.get(c)
      return t && t.status === TaskStatus.DONE_OK && t
    })
    if (!ended.note.startsWith('Stood down for GOLF-7: asset-c/local ordered it to return to base')) throw new Error(`ended: ${ended.note}`)
    if (!reports(ended).some((h) => h.detail.startsWith('Stood down') && h.cutOff)) throw new Error('its last word is not marked cut off')
    pass(`cut off, asset-c's own operator sent GOLF-7 home: "${ended.note}"`)
    await heal()
    await until("the job's end at ops-c", 20_000, () => ops.tasks.get(c)?.status === TaskStatus.DONE_OK)
    pass('healed: ops-c has the job ended the same way')
    if (KEEP) {
      console.log(`     kept running: the browser on ?node=${OPS.port}; stop this to end it`)
      await new Promise(() => {})
    }
    clearInterval(beat)
  } finally {
    stop()
    await sleep(500)
    try {
      rmSync(dir, { recursive: true, force: true })
    } catch {
      // A node's database may still be held for a moment on Windows; the temp folder is the OS's to clear.
    }
  }
}

main().then(
  () => process.exit(0),
  (e: Error) => {
    console.error(`FAIL  ${e.message}`)
    process.exit(1)
  },
)
