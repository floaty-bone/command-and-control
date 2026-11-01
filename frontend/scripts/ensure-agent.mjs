// Start the operator node's agent (docs/plans/AGENT_PLAN.md): `c2-agent` beside ops-1, as a workload,
// never inside the node. It runs only with a model in its slot: `C2_AGENT_MODEL` (default
// claude:claude-opus-5-5) and, for a Claude model, `ANTHROPIC_API_KEY`. Without them the rest runs and
// the agent's panel says no agent serves the node. Its transcript goes to node/agent/ops-1.jsonl.
// Restarts the agent if it stops, after 10 s, as ensure-node does a node; stays alive either way so
// `concurrently -k` doesn't tear down the rest.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'

const NODE_PORT = 7070
const MODEL = process.env.C2_AGENT_MODEL ?? 'claude:claude-opus-5-5'
const BIN = `../node/target/debug/c2-agent${process.platform === 'win32' ? '.exe' : ''}`
const RESTART_MS = 10_000

const listening = (port) =>
  new Promise((resolve) => {
    const s = createConnection({ port, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

if (MODEL.startsWith('claude:') && !process.env.ANTHROPIC_API_KEY) {
  console.log('agent: no ANTHROPIC_API_KEY, so no agent (set it, or C2_AGENT_MODEL, and restart)')
} else {
  const build = spawnSync('cargo', ['build', '-q', '-j', '2', '-p', 'c2-agent', '--manifest-path', '../node/Cargo.toml'], {
    stdio: 'inherit',
    shell: true,
  })
  if (build.status !== 0) console.warn('agent: the build failed, so no agent')
  else {
    while (!(await listening(NODE_PORT))) await sleep(1000)
    start()
  }
}

function start() {
  const args = ['--node', `ws://127.0.0.1:${NODE_PORT}/api`, '--model', MODEL, '--transcript', '../node/agent/ops-1.jsonl']
  const child = spawn(BIN, args, { stdio: 'inherit' })
  child.on('exit', (code) => {
    console.warn(`agent stopped (${code}); starting it again in ${RESTART_MS / 1000} s`)
    setTimeout(start, RESTART_MS)
  })
}

setInterval(() => {}, 1 << 30)
