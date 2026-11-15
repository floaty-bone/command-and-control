// Start the six demo nodes, each unless one is already listening on its port:
//   asset-1 on 7071, where the simulator publishes; ops-1 on 7070, which the browser uses; ops-2
//   on 7072, a second operator linked only to ops-1, which relays for it; gw-1 on 7073, the
//   group's gateway, linked to ops-1, holding everything and keeping its history in
//   node/history/gw-1 as Parquet, and serving the picture to TAK clients as Cursor-on-Target on
//   TCP 8087; asset-2 on 7074 (GOLF-7) and asset-3 on 7075 (ALPHA-1), each linked to asset-1. asset-1 flies BRAVO-2 through the flight controller ensure-mcu.mjs starts. With LATTICE_URL and LATTICE_TOKEN set, gw-1 also mirrors the picture to and from
//   that Lattice environment (`cargo run --example lattice_mock` in node/ serves a stand-in). gw-1 also fetches the
//   outside data sources in node/sources (DATA_SOURCES_PLAN.md) and publishes them to the mesh.
// They find each other over Zenoh on localhost (7447 to 7452), on mutual-TLS links. Each needs
// a key and certificates from the group's CA: `c2-node pki` makes what is missing in node/pki first.
// ops-1, asset-2 and asset-3 run an agent beside them (`--agent`, NODE_AGENT_PLAN steps 1 and 3), all with the
// model scripts/model.mjs picks, sharing one local model server; each node starts, restarts and stops its own,
// keeping its jobs and transcript in node/agent/<node>.
// Restarts a node that stops, after 10 s. Stays alive either way so `concurrently -k` doesn't tear down sim/web.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { agentModel } from './model.mjs'

const EXE = process.platform === 'win32' ? '.exe' : ''
// A drone's build of the node (MESH_DATA_PLAN.md step 7).
const EDGE_BIN = '../node/target/edge/debug/c2-node'

const NODES = [
  // Flies BRAVO-2 through the flight controller ensure-mcu.mjs starts, which must run quadcopter's firmware; its home
  // is where the demo has it, its height above the ellipsoid (5,000 m above sea level; the geoid is 53.4 m there). The
  // controller's reports go to node/logs/mcu-a2.csv.
  { id: 'asset-1', role: 'asset', port: 7071, zenoh: 7447, connect: [], mcu: ['tcp:127.0.0.1:5760', 'a2', '31.0536,-7.9018,5053.4', 'quadcopter'] },
  // Each operator laptop stands by for the perishable sources, fetching them while gw-1 isn't heard (MESH_DATA_PLAN.md
  // step 6): given the folder, it takes only those its certificate may publish.
  { id: 'ops-1', role: 'operator', port: 7070, zenoh: 7448, connect: [7447], agent: true, sources: true },
  // A squad leader's view: positions within 1 km of the western valley only.
  { id: 'ops-2', role: 'operator', port: 7072, zenoh: 7449, connect: [7448], scope: ['1', '31.05,-7.92'], sources: true },
  { id: 'gw-1', role: 'gateway', port: 7073, zenoh: 7450, connect: [7448], history: true, cot: 8087, sources: true, terrainStore: true },
  // A node per vehicle that can carry a model (NODE_AGENT_PLAN step 3), each with its agent: GOLF-7, the helicopter,
  // and ALPHA-1, the delta wing. The simulator publishes them there (`HOME` in vehicles/fleet.ts). The small ones
  // stay together on asset-1, with no agent.
  { id: 'asset-2', role: 'asset', port: 7074, zenoh: 7451, connect: [7447], agent: true },
  { id: 'asset-3', role: 'asset', port: 7075, zenoh: 7452, connect: [7447], agent: true },
]

const listening = (port) =>
  new Promise((resolve) => {
    const s = createConnection({ port, host: '127.0.0.1' })
    s.once('connect', () => (s.destroy(), resolve(true)))
    s.once('error', () => resolve(false))
  })

const toStart = []
for (const n of NODES) {
  if (await listening(n.port)) console.log(`${n.id} already running on port ${n.port}, using it`)
  else toStart.push(n)
}

// While other nodes run they hold c2-node.exe open, and Windows won't let cargo replace it ("Access is
// denied"), so start the missing ones from the binary they already run. Stop them all to pick up a rebuild.
const inUse = toStart.length < NODES.length && existsSync('../node/target/debug/c2-node' + EXE)
if (inUse && toStart.length > 0)
  console.log(`${toStart.map((n) => n.id).join(', ')}: starting from the running nodes' binary, not rebuilding`)

if (toStart.length > 0 && !inUse) {
  const build = spawnSync('cargo', ['build', '-q', '-j', '2', '--manifest-path', '../node/Cargo.toml'], {
    stdio: 'inherit',
    shell: true,
  })
  if (build.status !== 0) process.exit(build.status ?? 1)
  // The asset nodes run a drone's build (MESH_DATA_PLAN.md step 7): no fetchers, no bridges. Its own target folder,
  // as its features differ.
  const edge = spawnSync('cargo', ['build', '-q', '-j', '2', '-p', 'c2-node', '--no-default-features', '--features', 'edge', '--target-dir', '../node/target/edge', '--manifest-path', '../node/Cargo.toml'], {
    stdio: 'inherit',
    shell: true,
  })
  if (edge.status !== 0) process.exit(edge.status ?? 1)
  // gw-1 runs the sources and the terrain store, so it signs their editions (CRITICAL_DATA_PLAN.md step 2): its
  // certificate carries the data right, and is issued again if it doesn't yet. The operators get the perishable and
  // event sources' rights, source by source, to stand by (`--standby`, MESH_DATA_PLAN.md step 6), never terrain's.
  const pki = ['pki', '--dir', '../node/pki', '--standby', '../node/sources', ...NODES.flatMap((n) => ['--node', `${n.id}:${n.role}${n.role === 'gateway' || n.terrainStore ? ':data' : ''}`])]
  const keys = spawnSync('../node/target/debug/c2-node', pki, { stdio: 'inherit' })
  if (keys.status !== 0) process.exit(keys.status ?? 1)
}

const MODEL = toStart.some((n) => n.agent) ? await agentModel() : null

/** A node that stops is started again after this long: the watchdog ARCHITECTURE.md §2.2 gives each node. */
const RESTART_MS = 10_000

for (const n of toStart) start(n)

function start(n) {
  const args = ['--node-id', n.id, '--pki', '../node/pki', '--port', n.port, '--db', `../node/${n.id}.db`]
  args.push('--listen', `tls/127.0.0.1:${n.zenoh}`)
  for (const p of n.connect) args.push('--connect', `tls/127.0.0.1:${p}`)
  // Every node flies its assets' legs through their vehicles' performance models (ROUTE_PLANNING_PLAN step 2.1).
  args.push('--vehicles', '../node/vehicles')
  if (n.history) args.push('--history', '../node/history')
  if (n.cot) args.push('--cot-tcp', n.cot)
  // Outside data (DATA_SOURCES_PLAN.md): every source file in node/sources, fetched by the gateway, the operators
  // standing by.
  if (n.sources) args.push('--sources', '../node/sources')
  // The terrain store (TERRAIN_PLAN.md): Copernicus GLO-30 kept as published, Morocco and Algeria in full. It needs
  // EGM2008 (geodesy/README.md says how to fetch it); without the grid the gateway runs without a store.
  if (n.terrainStore && existsSync('../geodesy/egm2008-1.pgm')) {
    args.push('--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm')
  }
  if (n.agent && MODEL) args.push('--agent', MODEL)
  if (n.role === 'gateway' && process.env.LATTICE_URL) args.push('--lattice-url', process.env.LATTICE_URL)
  if (n.scope) args.push('--scope-km', n.scope[0], '--scope-center', n.scope[1])
  if (n.mcu) {
    args.push('--mcu', n.mcu[0], '--mcu-asset', n.mcu[1], '--mcu-home', n.mcu[2])
    args.push('--mcu-vehicle', n.mcu[3], '--mcu-log', `../node/logs/mcu-${n.mcu[1]}.csv`)
  }
  // Each plan's corridor for the development mesh viewer (dev/mesh.html); unset outside `npm run dev`.
  const env = { ...process.env, C2_MESH_DUMP: process.env.C2_MESH_DUMP ?? 'dev/meshes' }
  // An asset's node on the drone's build, when it is built.
  const bin = n.role === 'asset' && existsSync(EDGE_BIN + EXE) ? EDGE_BIN : '../node/target/debug/c2-node'
  const child = spawn(bin, args.map(String), { stdio: 'inherit', env })
  // It reloads from its database and rejoins the mesh, as after any crash (`npm run sim:contingency` relies on it).
  child.on('exit', (code) => {
    console.warn(`${n.id} stopped (${code}); starting it again in ${RESTART_MS / 1000} s`)
    setTimeout(() => start(n), RESTART_MS)
  })
}

setInterval(() => {}, 1 << 30)
