import { AgentEventKind, ClientRole, type AgentEvent } from '../src/gen/c2/v1alpha/api_pb'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Asks the node's agent questions as an operator would and prints each step and answer, with how long
 * it took: a live look at whatever model is in the slot. `npm run sim:ask -- "What needs my attention?"`
 * (several questions carry on one conversation). `C2_NODE_URL` points it at another operator node.
 */

declare const process: { env: Record<string, string | undefined>; argv: string[]; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const QUESTIONS = process.argv.slice(2).length ? process.argv.slice(2) : ['What needs my attention?']

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

async function main() {
  const op = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'ask' })
  const heard: AgentEvent[] = []
  let model = ''
  op.listenAgent((e) => heard.push(e), (p) => (model = p?.up ? p.model : ''))
  await op.connect()
  await op.subscribe({ templates: [] })
  for (let i = 0; i < 40 && !model; i++) await sleep(250)
  if (!model) throw new Error('no agent serves this node')
  console.log(`agent: ${model}`)

  let conversationId = ''
  for (const text of QUESTIONS) {
    const from = heard.length
    const started = Date.now()
    console.log(`\n> ${text}`)
    conversationId = await op.request({ case: 'agentAsk', value: { conversationId, text } })
    let shown = from
    for (;;) {
      while (shown < heard.length) {
        const e = heard[shown++]
        const s = ((Date.now() - started) / 1000).toFixed(1).padStart(5)
        if (e.kind === AgentEventKind.STEP) console.log(`${s}s  · ${e.text}`)
        if (e.kind === AgentEventKind.NOTE) console.log(`${s}s    ${e.text}`)
        if (e.kind === AgentEventKind.ANSWER) console.log(`${s}s  ${e.text}`)
        if (e.kind === AgentEventKind.FAILED) console.log(`${s}s  FAILED: ${e.text}`)
      }
      const last = heard.at(-1)
      if (heard.length > from && last && (last.kind === AgentEventKind.ANSWER || last.kind === AgentEventKind.FAILED)) break
      if (Date.now() - started > 600_000) throw new Error('no answer within 10 min')
      await sleep(200)
    }
  }
  op.close()
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
    process.exit(1)
  },
)
