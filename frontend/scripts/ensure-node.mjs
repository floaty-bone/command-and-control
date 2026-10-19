// Start the node unless one is already listening on its port.
// Stays alive either way so `concurrently -k` doesn't tear down sim/web.
import { createConnection } from 'node:net'
import { spawn } from 'node:child_process'

const PORT = 7070

const listening = await new Promise((resolve) => {
  const s = createConnection({ port: PORT, host: '127.0.0.1' })
  s.once('connect', () => (s.destroy(), resolve(true)))
  s.once('error', () => resolve(false))
})

if (listening) {
  console.log(`node already running on port ${PORT}, using it`)
  setInterval(() => {}, 1 << 30)
} else {
  const child = spawn(
    'cargo',
    ['run', '-q', '-j', '2', '--manifest-path', '../node/Cargo.toml', '--', '--db', '../node/c2-node.db'],
    { stdio: 'inherit', shell: true },
  )
  child.on('exit', (code) => process.exit(code ?? 1))
}
