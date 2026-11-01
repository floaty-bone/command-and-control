import { spawn, spawnSync } from 'node:child_process'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { AgentEventKind, ClientRole, type AgentEvent } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * The agent, looking only (AGENT_PLAN step 2), with no key and the same result every time.
 * `npm run sim:agent` starts `c2-agent` with a scripted model against an operator node (a test mesh's:
 * the demo's own agent, if it runs, holds the node's one seat), asks it two questions as one
 * conversation and checks each step and answer comes back to the asker, with real data from its tools,
 * and that another operator hears nothing of it.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never; platform: string }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const BIN = process.env.C2_AGENT_BIN ?? `../node/target/debug/c2-agent${process.platform === 'win32' ? '.exe' : ''}`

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

async function main() {
  // An operator, to read the picture and ask; another, who should hear nothing.
  const entities = new Map<string, Entity>()
  const op = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'agent-check' })
  op.onEntity = (_type, e) => entities.set(e.entityId, e)
  const heard: AgentEvent[] = []
  let up = false
  op.listenAgent((e) => heard.push(e), (p) => (up = !!p?.up))
  await op.connect()
  await op.subscribe({ templates: [Template.ASSET, Template.TRACK] })
  const other = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'agent-bystander' })
  const overheard: AgentEvent[] = []
  other.listenAgent((e) => overheard.push(e), () => {})
  await other.connect()
  await other.subscribe({ templates: [Template.ASSET] })

  const track = await until('a track', 60_000, () => [...entities.values()].find((e) => e.ontology?.template === Template.TRACK))
  const trackName = track.aliases?.name ?? track.entityId
  const assets = [...entities.values()].filter((e) => e.ontology?.template === Template.ASSET).length

  // The script: the briefing then an answer quoting it; then the node's judgement on the track.
  const dir = mkdtempSync(join(tmpdir(), 'c2-agent-'))
  const script = join(dir, 'script.json')
  writeFileSync(
    script,
    JSON.stringify({
      replies: [
        { calls: [{ name: 'briefing', input: {} }] },
        { text: 'Briefing: {result}' },
        { note: 'Asking the node.', calls: [{ name: 'who_can', input: { order: 'investigate', target: trackName } }] },
        { text: 'The node says: {result}' },
      ],
    }),
  )

  const build = spawnSync('cargo', ['build', '-q', '-j', '2', '-p', 'c2-agent', '--manifest-path', '../node/Cargo.toml'], { stdio: 'inherit', shell: true })
  if (!process.env.C2_AGENT_BIN && build.status !== 0) throw new Error('c2-agent did not build')
  const agent = spawn(BIN, ['--node', URL, '--model', `script:${script}`], { stdio: 'inherit' })
  try {
    await until('the agent serving the node', 20_000, () => up)
    pass('the agent took the node\'s seat, and operators hear it is up')

    // What this ask brought: only the events heard after it, in a conversation that may carry on.
    const ask = async (text: string, conversationId = '') => {
      const from = heard.length
      const id = await op.request({ case: 'agentAsk', value: { conversationId, text } })
      const mine = () => heard.slice(from).filter((e) => e.conversationId === id)
      const end = await until(`an answer to "${text}"`, 30_000, () =>
        mine().find((e) => e.kind === AgentEventKind.ANSWER || e.kind === AgentEventKind.FAILED),
      )
      const steps = mine().filter((e) => e.kind === AgentEventKind.STEP).map((e) => e.text)
      const notes = mine().filter((e) => e.kind === AgentEventKind.NOTE).map((e) => e.text)
      return { id, end, steps, notes }
    }

    const first = await ask('What needs my attention?')
    console.log(`     steps: ${first.steps.join(' | ')}`)
    console.log(`     answer: ${first.end.text}`)
    if (first.end.kind !== AgentEventKind.ANSWER) throw new Error(`failed: ${first.end.text}`)
    if (!first.steps.includes('Read the briefing')) throw new Error('the briefing step was not reported')
    if (!first.end.text.startsWith(`Briefing: ${assets} assets`)) throw new Error('the answer did not carry the briefing')
    if (!heard.some((e) => e.conversationId === first.id && e.kind === AgentEventKind.ASKED)) throw new Error('the ask was not echoed')
    pass(`asked, it read the briefing and answered with it (${assets} assets)`)

    const second = await ask(`Who could investigate ${trackName}?`, first.id)
    console.log(`     steps: ${second.steps.join(' | ')}; notes: ${second.notes.join(' | ')}`)
    console.log(`     answer: ${second.end.text}`)
    if (second.id !== first.id) throw new Error('the conversation did not carry on')
    if (!second.steps.includes(`Asked the node who can investigate ${trackName}`)) throw new Error('the who-can step was not reported')
    if (!/assets with it in their catalog/.test(second.end.text)) throw new Error("the node's judgement did not come through")
    if (!second.notes.includes('Asking the node.')) throw new Error('the note was not reported')
    pass("the same conversation carried on, and the node's judgement came through")

    await sleep(500)
    if (overheard.length) throw new Error(`another operator heard ${overheard.length} events`)
    pass('another operator heard none of it')
  } finally {
    agent.kill()
  }
  await until('operators hearing the agent left', 10_000, () => !up)
  pass('the agent left, and operators hear so')
  op.close()
  other.close()
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
    process.exit(1)
  },
)
