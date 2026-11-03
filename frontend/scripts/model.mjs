// The model for the demo's agents (NODE_AGENT_PLAN step 1): `C2_AGENT_MODEL` if set; otherwise Claude
// (claude:claude-opus-5-5) when `ANTHROPIC_API_KEY` is set, or else the local model (local:qwen3.5:4b) when
// Ollama is on this machine, starting its server if it isn't running (OLLAMA_MODELS and OLLAMA_CONTEXT_LENGTH,
// if set, go with it). Null when there is none: the nodes then run without agents.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'

const OLLAMA_PORT = 11434
const LOCAL_MODEL = 'local:qwen3.5:4b'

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

/** The model spec to give a node's agent, or null for none. */
export async function agentModel() {
  const model =
    process.env.C2_AGENT_MODEL ??
    (process.env.ANTHROPIC_API_KEY ? 'claude:claude-opus-5-5' : (await ollama()) ? LOCAL_MODEL : null)
  // A local model named outright still needs its server.
  if (model?.startsWith('local:') && !process.env.C2_LOCAL_URL) await ollama()
  if (!model || (model.startsWith('claude:') && !process.env.ANTHROPIC_API_KEY)) {
    console.log('agent: no ANTHROPIC_API_KEY and no Ollama running, so no agent (start one, or set C2_AGENT_MODEL, and restart)')
    return null
  }
  console.log(`agent: ${model}`)
  return model
}
