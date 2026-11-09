import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { startMesh, sleep } from './testMesh'
declare const process: { env: Record<string, string | undefined>; exit(c?: number): never }
// A gateway with the demo's source files and an operator: once the gateway holds more live items than the event
// channel (4096), count how often the operator is sent each one again.
async function main() {
  const mesh = await startMesh([
    { id: 'gw-r', role: 'gateway', port: 7260, zenoh: 7682, args: ['--vehicles', '../node/vehicles', '--sources', '../node/sources'] },
    { id: 'ops-r', role: 'operator', port: 7261, zenoh: 7683, args: ['--vehicles', '../node/vehicles'] },
  ])
  try {
    const stamp = new Map<string, string>()
    let resent = 0, changed = 0, counting = false
    const c = new NodeClient('ws://localhost:7261/api', { role: ClientRole.OPERATOR, name: 'probe' })
    c.onEntity = (_t, e: Entity) => {
      if (!e.entityId.startsWith('metar') && !e.entityId.startsWith('lightning')) return
      const s = `${e.provenance?.sourceUpdateTime?.physicalMs}`
      const was = stamp.get(e.entityId)
      if (counting && was !== undefined) { resent++; if (was !== s) changed++ }
      stamp.set(e.entityId, s)
    }
    await c.connect()
    await c.subscribe({ templates: [], tasks: false } as any)
    const t0 = Date.now()
    while (stamp.size < 5000 && Date.now() - t0 < 240_000) await sleep(2000)
    console.log(`operator holds ${stamp.size} metar/lightning items after ${Math.round((Date.now() - t0) / 1000)} s`)
    await sleep(15_000)
    counting = true
    const secs = 60
    await sleep(secs * 1000)
    console.log(`over ${secs} s: ${resent} items sent again (${(resent / secs).toFixed(1)}/s), ${changed} with a new stamp`)
  } finally {
    await mesh.stop()
  }
  process.exit(0)
}
main()
