import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
declare const process: { argv: string[]; exit(c?: number): never }
const port = process.argv[2] ?? '7071'
const secs = Number(process.argv[3] ?? 120)
async function main() {
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name: 'probe' })
  await c.connect()
  const id = INITIAL_ASSETS.find((a) => a.callsign === 'BRAVO-2')!.id
  const rtts: number[] = []
  const end = Date.now() + secs * 1000
  while (Date.now() < end) {
    const t = performance.now()
    await c.query({ body: { case: 'performance', value: { assetId: id } } }).catch(() => {})
    const r = performance.now() - t
    rtts.push(r)
    if (r > 300) console.log(`${new Date().toISOString()} slow ${Math.round(r)} ms`)
    await new Promise((res) => setTimeout(res, 100))
  }
  rtts.sort((a, b) => a - b)
  const q = (p: number) => Math.round(rtts[Math.floor(p * (rtts.length - 1))])
  console.log(`n=${rtts.length} median ${q(0.5)} ms  p99 ${q(0.99)} ms  max ${q(1)} ms  >500ms ${rtts.filter((x) => x > 500).length}`)
  process.exit(0)
}
main()
