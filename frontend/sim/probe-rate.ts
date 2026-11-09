import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
declare const process: { argv: string[]; exit(c?: number): never }
const port = process.argv[2] ?? '7070'
const secs = Number(process.argv[3] ?? 20)
const pre = (id: string) => id.replace(/[-_:.]?[0-9a-f]{4,}.*$/i, '').replace(/[0-9]+$/, '').replace(/^metar\..*/, 'metar').slice(0, 24)
const counts = new Map<string, Map<string, number>>()
const stamps = new Map<string, string>()
let sameStamp = 0, newStamp = 0
const gapsBy = new Map<string, number[]>()
const lastAt = new Map<string, number>()
let first = 0, last = 0, total = 0
async function main() {
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'probe' })
  let phase = 0
  const seen = new Set<string>()
  c.onEntity = (_t, e: Entity) => {
    if (phase === 0) { stamps.set(e.entityId, JSON.stringify([e.provenance?.sourceUpdateTime?.physicalMs?.toString(), e.provenance?.sourceUpdateTime?.logical, e.provenance?.sourceUpdateTime?.nodeId, e.expiryTime?.seconds?.toString()])); lastAt.set(e.entityId, Date.now()) }
    if (phase === 0) { if (!seen.has(e.entityId)) { seen.add(e.entityId); last = Date.now() } return }
    total++
    const st = JSON.stringify([e.provenance?.sourceUpdateTime?.physicalMs?.toString(), e.provenance?.sourceUpdateTime?.logical, e.provenance?.sourceUpdateTime?.nodeId, e.expiryTime?.seconds?.toString()])
    if (stamps.has(e.entityId)) { if (stamps.get(e.entityId) === st) sameStamp++; else newStamp++ }
    stamps.set(e.entityId, st)
    const la = lastAt.get(e.entityId); if (la) { const k2 = pre(e.entityId); (gapsBy.get(k2) ?? gapsBy.set(k2, []).get(k2)!).push(Date.now() - la) }
    lastAt.set(e.entityId, Date.now())
    const k = pre(e.entityId)
    const m = counts.get(k) ?? counts.set(k, new Map()).get(k)!
    m.set(e.entityId, (m.get(e.entityId) ?? 0) + 1)
  }
  await c.connect()
  first = Date.now()
  await c.subscribe({ templates: [], tasks: false } as any)
  // Wait for the snapshot replay to go quiet-ish: 10 s
  while (Date.now() - last < 4000 || seen.size < 100) await new Promise((r) => setTimeout(r, 500))
  console.log(`snapshot: ${seen.size} entities, last at +${last - first} ms`)
  phase = 1
  await new Promise((r) => setTimeout(r, secs * 1000))
  for (const [k, m] of [...counts].sort((a, b) => [...b[1].values()].reduce((x, y) => x + y) - [...a[1].values()].reduce((x, y) => x + y)).slice(0, 15)) {
    const n = [...m.values()].reduce((x, y) => x + y)
    const fresh = [...m.keys()].filter((id) => !seen.has(id)).length
    console.log(`${k.padEnd(16)} ${(n / secs).toFixed(1)}/s  ids ${m.size}  new ${fresh}  max/id ${Math.max(...m.values())}`)
  }
  console.log(`same stamp ${sameStamp}  changed stamp ${newStamp}`)
  for (const [k, g] of gapsBy) if (g.length > 50) { g.sort((a, b) => a - b); console.log(`gap ${k} median ${g[g.length >> 1]} ms`) }
  console.log(`total ${(total / secs).toFixed(1)}/s`)
  process.exit(0)
}
main()
