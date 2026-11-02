// Start the operator node's agent (docs/plans/AGENT_PLAN.md): `c2-agent` beside ops-1, as a workload,
// never inside the node. The model in its slot is `C2_AGENT_MODEL` if set; otherwise Claude
// (claude:claude-opus-5-5) when `ANTHROPIC_API_KEY` is set, or else the local model (local:qwen3.5:4b)
// when Ollama is on this machine, starting its server if it isn't running (OLLAMA_MODELS and
// OLLAMA_CONTEXT_LENGTH, if set, go with it). With none of them the rest runs and the agent's panel says
// no agent serves the node. Its transcript goes to node/agent/ops-1.jsonl, and its jobs to node/agent/ops-1-jobs,
// one file a conversation, so a restart carries them on. What it may do comes from its model's card in
// node/c2-agent/cards (AGENT_PLAN step 6): no card, and it only looks.
// Restarts the agent if it stops, after 10 s, as ensure-node does a node; stays alive either way so
// `concurrently -k` doesn't tear down the rest.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'

const NODE_PORT = 7070
const OLLAMA_PORT = 11434
const LOCAL_MODEL = 'local:qwen3.5:4b'
const BIN = `../node/target/debug/c2-agent${process.platform === 'win32' ? '.exe' : ''}`
const RESTART_MS = 10_000

const listening = (port) =>
  new Promise((resolve) => {
    const s = createConnection({ port, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

/** Ollama's server, already running or started here if Ollama is installed. */
async function ollama() {
  if (await listening(OLLAMA_PORT)) return true
  const installed = spawnSync('ollama', ['--version'], { shell: true, stdio: 'ignore' }).status === 0
  if (!installed) return false
  console.log("agent: starting Ollama's server")
  spawn('ollama', ['serve'], { shell: true, stdio: 'ignore' })
  for (let i = 0; i < 30; i++) {
    if (await listening(OLLAMA_PORT)) return true
    await sleep(1000)
  }
  return false
}

const MODEL =
  process.env.C2_AGENT_MODEL ??
  (process.env.ANTHROPIC_API_KEY ? 'claude:claude-opus-5-5' : (await ollama()) ? LOCAL_MODEL : null)

// A local model named outright still needs its server.
if (MODEL?.startsWith('local:') && !process.env.C2_LOCAL_URL) await ollama()

if (!MODEL || (MODEL.startsWith('claude:') && !process.env.ANTHROPIC_API_KEY)) {
  console.log('agent: no ANTHROPIC_API_KEY and no Ollama running, so no agent (start one, or set C2_AGENT_MODEL, and restart)')
} else {
  console.log(`agent: ${MODEL}`)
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
  const args = ['--node', `ws://127.0.0.1:${NODE_PORT}/api`, '--model', MODEL, '--transcript', '../node/agent/ops-1.jsonl', '--jobs', '../node/agent/ops-1-jobs', '--cards', '../node/c2-agent/cards']
  const child = spawn(BIN, args, { stdio: 'inherit' })
  child.on('exit', (code) => {
    console.warn(`agent stopped (${code}); starting it again in ${RESTART_MS / 1000} s`)
    setTimeout(start, RESTART_MS)
  })
}

setInterval(() => {}, 1 << 30)
