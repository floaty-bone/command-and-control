// Start the two demo nodes, each unless one is already listening on its port:
//   asset-1 on 7071, where the simulator publishes, and ops-1 on 7070, which the browser uses.
// They find each other over Zenoh on localhost (7447 and 7448).
// Stays alive either way so `concurrently -k` doesn't tear down sim/web.
import { createConnection } from 'node:net'
import { spawn, spawnSync } from 'node:child_process'

const NODES = [
  { id: 'asset-1', role: 'asset', port: 7071, zenoh: 7447, connect: [] },
  { id: 'ops-1', role: 'operator', port: 7070, zenoh: 7448, connect: [7447] },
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

if (toStart.length > 0) {
  const build = spawnSync('cargo', ['build', '-q', '-j', '2', '--manifest-path', '../node/Cargo.toml'], {
    stdio: 'inherit',
    shell: true,
  })
  if (build.status !== 0) process.exit(build.status ?? 1)
}

for (const n of toStart) {
  const args = ['--node-id', n.id, '--role', n.role, '--port', n.port, '--db', `../node/${n.id}.db`]
  args.push('--listen', `tcp/127.0.0.1:${n.zenoh}`)
  for (const p of n.connect) args.push('--connect', `tcp/127.0.0.1:${p}`)
  const child = spawn('../node/target/debug/c2-node', args.map(String), { stdio: 'inherit' })
  child.on('exit', (code) => process.exit(code ?? 1))
}

setInterval(() => {}, 1 << 30)
