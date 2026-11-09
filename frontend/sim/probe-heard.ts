import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
declare const process: { argv: string[]; exit(c?: number): never }
const port = process.argv[2] ?? '7070'
const secs = Number(process.argv[3] ?? 60)
const last = new Map<string, { arrive: number; src: number }>()
const gaps = new Map<string, number[]>()
const names = new Map<string, string>()
async function main() {
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'probe' })
  c.onEntity = (_t, e: Entity) => {
    const pu = e.provenance?.sourceUpdateTime as any
    const src = pu ? Number(pu.wallMs ?? pu.physicalMs ?? pu.ms ?? 0) || JSON.stringify(pu) : 0
    names.set(e.entityId, (e.aliases as any)?.name ?? e.entityId)
    const now = Date.now()
    const p = last.get(e.entityId)
    if (p) {
      const g = now - p.arrive
      ;(gaps.get(e.entityId) ?? gaps.set(e.entityId, []).get(e.entityId)!).push(g)
      if (g > 3000) console.log(`${new Date().toISOString()} ${names.get(e.entityId)} gap ${g} ms  lag(src) ${typeof src === 'number' ? now - src : src}`)
    }
    last.set(e.entityId, { arrive: now, src: typeof src === 'number' ? src : 0 })
  }
  await c.connect()
  await c.subscribe({ templates: [Template.ASSET], tasks: false })
  await new Promise((r) => setTimeout(r, secs * 1000))
  for (const [id, g] of gaps) {
    g.sort((a, b) => a - b)
    console.log(`${names.get(id)}  n=${g.length} median ${g[g.length >> 1]} max ${g[g.length - 1]} >2s ${g.filter((x) => x > 2000).length}`)
  }
  process.exit(0)
}
main()
