import { spawn, spawnSync, type ChildProcess } from 'node:child_process'
import { mkdtempSync, openSync, rmSync } from 'node:fs'
import { createConnection } from 'node:net'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { assetToEntity, setEpoch } from '../src/proto/convert'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'

/**
 * A mesh of its own for a check (`sim:lead`, `sim:qualify --role asset`): nodes on ports nothing else uses, linked
 * to the first, each publishing its demo assets in real time every 2 s, in a temp folder removed at the end. Beside
 * `npm run dev`, never in its way. `C2_NODE_BIN` and `C2_AGENT_BIN` use other builds.
 */

declare const process: { env: Record<string, string | undefined>; platform: string }

const EXE = process.platform === 'win32' ? '.exe' : ''
export const NODE_BIN = process.env.C2_NODE_BIN ?? `../node/target/debug/c2-node${EXE}`
export const AGENT_BIN = process.env.C2_AGENT_BIN ?? `../node/target/debug/c2-agent${EXE}`

export interface MeshNode {
  id: string
  role: 'operator' | 'asset' | 'gateway'
  port: number
  zenoh: number
  /** The demo assets it is home to, by callsign. */
  assets?: string[]
  /** More arguments for its node, such as a gateway's `--sources`. */
  args?: string[]
  /** Not started with the rest: `Mesh.start` starts it when the check wants it. */
  later?: boolean
  /** The Zenoh port it links to; the first node's by default. */
  connect?: number
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
export async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(250)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}
export const listening = (port: number) =>
  new Promise<boolean>((resolve) => {
    const s = createConnection({ port, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })

/** A demo asset's id from its callsign. */
export const idOf = (callsign: string) => INITIAL_ASSETS.find((a) => a.callsign === callsign)!.id

export interface Mesh {
  dir: string
  /** Starts an agent beside a node: scripted or a real model, with full authority to be qualified. */
  agent: (node: MeshNode, model: string, role: string, extra?: string[]) => ChildProcess
  /** Starts a node given as `later`, and waits for it to listen. */
  start: (id: string) => Promise<void>
  /** Stops one node, as if it had failed. */
  kill: (id: string) => void
  stop: () => Promise<void>
}

/** Builds (unless given binaries), makes certificates, starts the nodes and waits for each to listen. */
export async function startMesh(nodes: MeshNode[]): Promise<Mesh> {
  for (const n of nodes) if (await listening(n.port)) throw new Error(`port ${n.port} is in use: is this check already running?`)
  if (!process.env.C2_NODE_BIN) {
    const build = spawnSync('cargo', ['build', '-q', '-j', '2', '-p', 'c2-node', '-p', 'c2-agent', '--manifest-path', '../node/Cargo.toml'], { stdio: 'inherit', shell: true })
    if (build.status !== 0) throw new Error('the node did not build')
  }
  const dir = mkdtempSync(join(tmpdir(), 'c2-mesh-'))
  const children: ChildProcess[] = []
  // A gateway, or any node with a terrain store, signs their editions (CRITICAL_DATA_PLAN.md step 2).
  // An operator given --sources stands by with its source-by-source rights, never `data` (MESH_DATA_PLAN.md step 6).
  const signs = (n: MeshNode) => n.role === 'gateway' || (n.args ?? []).includes('--terrain-store')
  // Operators get the perishable sources' rights, to stand by (MESH_DATA_PLAN.md step 6).
  const pki = spawnSync(NODE_BIN, ['pki', '--dir', join(dir, 'pki'), '--standby', '../node/sources', ...nodes.flatMap((n) => ['--node', `${n.id}:${n.role}${signs(n) ? ':data' : ''}`])], { stdio: 'ignore' })
  if (pki.status !== 0) throw new Error('no certificates')
  const byId = new Map<string, ChildProcess>()
  const run = (n: MeshNode) => {
    const args = ['--node-id', n.id, '--pki', join(dir, 'pki'), '--port', n.port, '--db', join(dir, `${n.id}.db`), '--listen', `tls/127.0.0.1:${n.zenoh}`]
    if (n !== nodes[0]) args.push('--connect', `tls/127.0.0.1:${n.connect ?? nodes[0].zenoh}`)
    args.push(...(n.args ?? []))
    // `C2_MESH_LOGS=1` prints every node's log here; `C2_MESH_LOG_DIR=<dir>` writes each to `<dir>/<node>.log`.
    const logDir = process.env.C2_MESH_LOG_DIR
    const out = logDir ? openSync(join(logDir, `${n.id}.log`), 'w') : process.env.C2_MESH_LOGS ? 'inherit' : 'ignore'
    // `C2_EDGE_BIN`: an asset's node on a drone's build (MESH_DATA_PLAN.md step 7).
    const bin = n.role === 'asset' && process.env.C2_EDGE_BIN ? process.env.C2_EDGE_BIN : NODE_BIN
    const child = spawn(bin, args.map(String), { stdio: ['ignore', out, out] })
    children.push(child)
    byId.set(n.id, child)
  }
  const ready = async (n: MeshNode) => {
    const end = Date.now() + 30_000
    while (!(await listening(n.port))) {
      if (Date.now() > end) throw new Error(`${n.id} didn't start`)
      await sleep(250)
    }
  }
  for (const n of nodes.filter((n) => !n.later)) run(n)
  for (const n of nodes.filter((n) => !n.later)) await ready(n)
  // Every asset on its node, heard now and every 2 s, in real time.
  const started = Date.now()
  setEpoch(started)
  const publishers = await Promise.all(
    nodes
      .filter((n) => n.assets?.length)
      .map(async (n) => {
        const c = new NodeClient(`ws://localhost:${n.port}/api`, { role: ClientRole.WORKLOAD, name: 'sim' })
        await c.connect()
        return { c, assets: n.assets!.map((cs) => INITIAL_ASSETS.find((a) => a.callsign === cs)!) }
      }),
  )
  const publish = () => {
    for (const { c, assets } of publishers)
      for (const a of assets) c.request({ case: 'publishEntity', value: { entity: assetToEntity({ ...a, lastHeard: (Date.now() - started) / 1000 }) } }).catch(() => {})
  }
  publish()
  const beat = setInterval(publish, 2000)
  return {
    dir,
    agent: (node, model, role, extra = []) => {
      const args = ['--node', `ws://localhost:${node.port}/api`, '--model', model, '--jobs', join(dir, `jobs-${node.id}`), '--role', role, '--qualify', ...extra]
      const child = spawn(AGENT_BIN, args, { stdio: 'ignore' })
      children.push(child)
      return child
    },
    start: async (id) => {
      const n = nodes.find((x) => x.id === id)!
      run(n)
      await ready(n)
    },
    kill: (id) => {
      byId.get(id)?.kill()
    },
    stop: async () => {
      clearInterval(beat)
      for (const c of children) c.kill()
      await sleep(500)
      try {
        rmSync(dir, { recursive: true, force: true })
      } catch {
        // A node's database may still be held for a moment on Windows; the temp folder is the OS's to clear.
      }
    },
  }
}
