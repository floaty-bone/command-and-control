import { create, type MessageInitShape } from '@bufbuild/protobuf'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { ConnectionStatus, Template } from '../src/gen/c2/v1alpha/entity_pb'
import { DeliveryState, TaskErrorCode, TaskSpecSchema, TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Orders for an asset out of contact (MISSIONS_PLAN step 1). With `npm run dev` running, `npm run
 * sim:delivery` waits for FOXTROT-6's scripted radio silence (90 s to 210 s of the demo), then gives
 * it two orders: one due in 8 s, which must end Not delivered, and a Move to, which must wait as
 * Pending and reach the asset when it is heard again, then walk the handshake.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const ASSET = 'g6'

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

const tasks = new Map<string, Task>()
let lastHeard = 0

async function main() {
  const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'delivery' })
  client.onTask = (_type, t) => tasks.set(t.taskId, t)
  client.onEntity = (_type, e) => {
    // The node marking it offline is an update too, but not the asset being heard.
    const offline = e.health?.connectionStatus === ConnectionStatus.OFFLINE
    if (e.entityId === ASSET && e.ontology?.template === Template.ASSET && !offline) lastHeard = Date.now()
  }
  await client.connect()
  await client.subscribe({ templates: [Template.ASSET], tasks: true })
  await until('FOXTROT-6 on the node', 30_000, () => lastHeard > 0)

  console.log('     waiting for FOXTROT-6 to go quiet (90 s into the demo)')
  await until('FOXTROT-6 going quiet', 240_000, () => Date.now() - lastHeard > 7_000)
  pass('FOXTROT-6 is out of contact')

  const order = (spec: MessageInitShape<typeof TaskSpecSchema>, deliverBeforeMs?: number) =>
    client.request({
      case: 'createTask',
      value: {
        assigneeId: ASSET,
        spec: create(TaskSpecSchema, spec),
        deliverBefore: deliverBeforeMs === undefined ? undefined : timestampFromMs(deliverBeforeMs),
      },
    })

  const late = await order({ spec: { case: 'hold', value: {} } }, Date.now() + 8_000)
  await until('the short order pending', 5_000, () => tasks.get(late)?.deliveryState === DeliveryState.PENDING)
  pass(`${tasks.get(late)!.name}, due in 8 s, is pending`)
  const ended = await until('the short order ending undelivered', 20_000, () => {
    const t = tasks.get(late)
    return t?.status === TaskStatus.DONE_NOT_OK && t
  })
  if (ended.error?.code !== TaskErrorCode.TIMEOUT || ended.deliveryState !== DeliveryState.TIMEOUT) {
    throw new Error(`ended as ${TaskStatus[ended.status]} / ${TaskErrorCode[ended.error?.code ?? 0]}`)
  }
  pass(`${ended.name} ended: "${ended.error.message}"`)

  const move = await order({ spec: { case: 'moveTo', value: { point: { latDeg: 31.045, lonDeg: -7.915 } } } })
  await until('the move pending', 5_000, () => tasks.get(move)?.deliveryState === DeliveryState.PENDING)
  pass(`${tasks.get(move)!.name}, a Move to, is pending`)

  console.log('     waiting for FOXTROT-6 to be heard again (210 s into the demo)')
  await until('FOXTROT-6 heard again', 180_000, () => Date.now() - lastHeard < 2_000)
  const delivered = await until('the move delivered', 10_000, () => tasks.get(move)?.deliveryState === DeliveryState.DELIVERED && tasks.get(move))
  pass(`${delivered.name} delivered as soon as FOXTROT-6 was heard`)
  await until('the move executing', 15_000, () => tasks.get(move)?.status === TaskStatus.EXECUTING)
  pass(`${delivered.name} executing`)

  console.log('delivery test passed')
  process.exit(0)
}

main().catch((e: unknown) => {
  console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
  process.exit(1)
})
