import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
declare const process: { argv: string[]; exit(c?: number): never }
const port = process.argv[2] ?? '7073'
const secs = Number(process.argv[3] ?? 120)
async function main() {
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'probe' })
  const t0 = Date.now()
  const stamp = new Map<string, string>()
  let changed = 0
  const t = () => `+${Math.round((Date.now() - t0) / 1000)}s`
  c.onPeer = (p: any) => console.log(`${t()} peer ${p.nodeId} ${p.up ? 'up' : 'DOWN'}`)
  c.onEntity = (_x, e: Entity) => {
    if (!/^(metar|lightning|storm|pirep)/.test(e.entityId)) return
    const s = `${e.provenance?.sourceUpdateTime?.physicalMs}`
    const was = stamp.get(e.entityId)
    if (was !== undefined && was !== s) changed++
    stamp.set(e.entityId, s)
  }
  await c.connect()
  await c.subscribe({ templates: [], tasks: false } as any)
  setInterval(() => { if (changed) console.log(`${t()} restamped ${changed}`); changed = 0 }, 1000)
  await new Promise((r) => setTimeout(r, secs * 1000))
  process.exit(0)
}
main()
