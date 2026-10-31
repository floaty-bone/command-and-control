import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskLogKind, TaskStatus, TaskType, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Who did what to an order (MISSIONS_PLAN step 2). With `npm run dev` running, `npm run sim:audit`
 * gives an asset a Hold from ops-2, stops it from ops-1, and checks both operators' nodes hold the
 * same history: given by ops-2, the asset's steps, the stop asked by ops-1, and how it ended.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const OPS1_URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const OPS2_URL = process.env.C2_OPS2_URL ?? 'ws://localhost:7072/api'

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

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

class Operator {
  tasks = new Map<string, Task>()
  /** Assets this node can see, and whether each takes a Hold. */
  assets = new Map<string, boolean>()
  readonly client: NodeClient

  constructor(url: string) {
    this.client = new NodeClient(url, { role: ClientRole.OPERATOR, name: 'audit' })
    this.client.onTask = (_type, t) => this.tasks.set(t.taskId, t)
    this.client.onEntity = (type, e) => {
      if (e.ontology?.template !== Template.ASSET) return
      if (type === EventType.DELETED) this.assets.delete(e.entityId)
      else this.assets.set(e.entityId, !!e.taskCatalog?.taskTypes.includes(TaskType.HOLD))
    }
  }
}

const read = (t: Task | undefined) =>
  (t?.history ?? []).map((e) => `${TaskLogKind[e.kind]}${e.kind === TaskLogKind.STATUS ? `:${TaskStatus[e.status]}` : ''} by ${e.by}`)

async function main() {
  const [ops1, ops2] = [new Operator(OPS1_URL), new Operator(OPS2_URL)]
  for (const o of [ops1, ops2]) {
    await o.client.connect()
    await o.client.subscribe({ templates: [Template.ASSET], tasks: true })
  }
  // An asset both operators can see, that takes a Hold, and isn't flown by a flight controller.
  const asset = await until('an asset both operators see', 30_000, () =>
    [...ops2.assets].find(([id, hold]) => hold && id !== 'a2' && ops1.assets.has(id))?.[0],
  )
  pass(`both operators see ${asset}`)

  const id = await ops2.client.request({ case: 'createTask', value: { assigneeId: asset, spec: { spec: { case: 'hold', value: {} } } } })
  await until('the Hold executing on ops-1', 20_000, () => ops1.tasks.get(id)?.status === TaskStatus.EXECUTING)
  pass(`${ops1.tasks.get(id)!.name} given from ops-2, executing`)

  await ops1.client.request({ case: 'cancelTask', value: { taskId: id } })
  const ended = (o: Operator) => {
    const t = o.tasks.get(id)
    return !!t && t.status >= TaskStatus.DONE_OK && t
  }
  await until('the Hold ended on both', 20_000, () => ended(ops1) && ended(ops2))
  pass('stopped from ops-1, ended on both operators')

  const [one, two] = [read(ops1.tasks.get(id)), read(ops2.tasks.get(id))]
  if (JSON.stringify(one) !== JSON.stringify(two)) throw new Error(`histories differ:\n  ops-1 ${one.join(' | ')}\n  ops-2 ${two.join(' | ')}`)
  const has = (s: string) => one.some((e) => e.startsWith(s))
  if (!has('CREATED by ops-2/')) throw new Error(`not given by ops-2: ${one.join(' | ')}`)
  if (!has('CANCEL_REQUESTED by ops-1/')) throw new Error(`stop not asked by ops-1: ${one.join(' | ')}`)
  if (!has('STATUS:DONE_')) throw new Error(`no end recorded: ${one.join(' | ')}`)
  const times = ops1.tasks.get(id)!.history.map((e) => Number(e.time?.physicalMs ?? 0n))
  if (times.some((t, i) => t === 0 || (i > 0 && t < times[i - 1]))) throw new Error(`times missing or out of order: ${times.join(', ')}`)
  pass(`the same history on both, in order:\n     ${one.join('\n     ')}`)

  console.log('audit test passed')
  process.exit(0)
}

main().catch((e: unknown) => {
  console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
  process.exit(1)
})
