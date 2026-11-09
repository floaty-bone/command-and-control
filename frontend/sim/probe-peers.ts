import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { NodeClient } from '../src/lib/nodeClient'
declare const process: { argv: string[]; exit(c?: number): never }
const port = process.argv[2] ?? '7073'
const secs = Number(process.argv[3] ?? 90)
async function main() {
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'probe' })
  const t0 = Date.now()
  c.onPeer = (p: any) => console.log(`+${((Date.now() - t0) / 1000).toFixed(1)}s ${JSON.stringify(p, (_k, v) => (typeof v === 'bigint' ? v.toString() : v))}`)
  c.onEntity = () => {}
  await c.connect()
  await c.subscribe({ templates: [], tasks: false } as any)
  await new Promise((r) => setTimeout(r, secs * 1000))
  process.exit(0)
}
main()
