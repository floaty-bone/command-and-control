import { create } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { EntitySchema, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { stepAssets, type Asset } from '../src/data/assets'
import { KNOT_MS } from '../src/data/geo'
import { NodeClient } from '../src/lib/nodeClient'
import { assetToEntity, setEpoch } from '../src/proto/convert'
import { simulateTelemetry, type Previous } from '../src/vehicles'
import { setAirframe, setBurnTable } from '../src/vehicles/burn'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { sleep, startMesh, until } from './testMesh'

/**
 * The model refitted from flights, and the simulator burning by it (ROUTE_PLANNING_PLAN step 2.3), on a mesh of its
 * own: an operator and an asset node (ports 7220-7221): `npm run sim:fit`. This check is the simulator: it burns by
 * the asset node's own table through the same code `npm run sim` does, each airframe a known factor off its type,
 * and sends a second's report every 50 ms, stamped a second apart, so a 12-minute flight takes 40 s.
 *
 * HOTEL-8 burns as its type: mid-flight, its node says the charge it reported using is what the model gives along the
 * track it flew. BRAVO-2 burns 8% over the quadcopter's model (its performance factor 1.08): refuelled, its flight is
 * logged and refitted, its factor found, the operator's Performance section reads `Fitted · 1 flight`, and its next
 * flight agrees with the refitted model. GOLF-7 burns 60% over: its refit waits for an operator, who accepts it from
 * the other node. `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

/** How it flies, second by second: hover, climb, cruise at three speeds, descend. */
function flying(t: number): { mps: number; vs: number } {
  const p = t % 720
  if (p < 60) return { mps: 0, vs: 0 }
  if (p < 180) return { mps: 10, vs: 2 }
  if (p < 360) return { mps: 15, vs: 0 }
  if (p < 480) return { mps: 6, vs: 0 }
  if (p < 600) return { mps: 19, vs: 0 }
  return { mps: 12, vs: -2 }
}

async function main() {
  const mesh = await startMesh([
    { id: 'ops-f', role: 'operator', port: 7220, zenoh: 7670 },
    { id: 'asset-f', role: 'asset', port: 7221, zenoh: 7671 },
  ])
  try {
    const fits = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7220/api', { role: ClientRole.OPERATOR, name: 'fit-ops' })
    ops.onEntity = (_t, e) => e.performanceFit && fits.set(e.entityId, e)
    await ops.connect()
    await ops.subscribe({ templates: [Template.FIT, Template.ASSET] })
    const sim = new NodeClient('ws://localhost:7221/api', { role: ClientRole.WORKLOAD, name: 'sim' })
    await sim.connect()

    // Each airframe's burn: its type's model on the asset node, with the airframe's own factor.
    const airframes: [string, number][] = [
      ['q8', 1.0],
      ['a2', 1.08],
      ['h7', 1.6],
    ]
    for (const [id, factor] of airframes) {
      setAirframe(id, factor)
      const vehicle = INITIAL_ASSETS.find((a) => a.id === id)!.type!
      const reply = await sim.query({ body: { case: 'burnTable', value: { vehicle, performanceFactor: factor } } })
      const table = reply.burnTable
      if (!table || table.unit !== 'Wh' || table.rates.length < 1000) throw new Error(`burn table: ${JSON.stringify(table?.unit)} ${table?.rates.length}`)
      setBurnTable(id, table)
    }
    pass(`the asset node serves each airframe's burn: its type's model with its factor (${airframes.map(([id, f]) => `${id} ×${f}`).join(', ')})`)

    const start = Date.now()
    setEpoch(start)
    const base = (id: string): Asset => ({ ...INITIAL_ASSETS.find((a) => a.id === id)!, alt: 800, battery: 95, lastHeard: 0, speed: 0, heading: 90 })
    let fleet = airframes.map(([id]) => base(id))
    const previous = new Map<string, Previous>()
    let t = 0
    /** Flies the fleet `seconds` more, a report a second, `refuel` at the end. */
    const fly = async (seconds: number, refuel = false) => {
      for (let i = 0; i < seconds; i++) {
        t += 1
        const f = flying(t)
        const before = new Map(fleet.map((a) => [a.id, a.alt]))
        fleet = stepAssets(
          fleet.map((a) => ({ ...a, alt: a.alt + f.vs, speed: f.mps / KNOT_MS, heading: (a.heading + 2) % 360 })),
          1,
          t,
          before,
        )
        if (refuel && i === seconds - 1) fleet = fleet.map((a) => ({ ...a, battery: 100 }))
        for (const a of fleet) {
          const telemetry = simulateTelemetry(a, previous.get(a.id), t)
          previous.set(a.id, { heading: a.heading, alt: a.alt, time: t })
          sim.request({ case: 'publishEntity', value: { entity: assetToEntity({ ...a, telemetry }) } }).catch(() => {})
        }
        await sleep(50)
      }
    }

    /** The flight now as the asset node says it agrees with the model in use, once it is `secs` long. */
    const agreement = (id: string, secs: number) =>
      until(`${id} against the model`, 60_000, () => {
        const f = fits.get(`fit-${id}`)?.performanceFit
        return f && f.flightSeconds > secs ? f : undefined
      })
    const within = (got: number, want: number, tol: number) => Math.abs(got / want - 1) <= tol

    await fly(700)
    const mid = await agreement('q8', 500)
    const ratio = mid.flightUsed / mid.flightPredicted
    if (!within(ratio, 1, 0.005)) throw new Error(`used ${mid.flightUsed} against ${mid.flightPredicted}: ×${ratio.toFixed(4)}`)
    pass(`HOTEL-8, burning as its type, reported using ${(mid.flightUsed * 100).toFixed(2)}% against the model's ${(mid.flightPredicted * 100).toFixed(2)}% along the track it flew: ×${ratio.toFixed(4)}`)

    // Refuelled: every flight ends, is logged, and is refitted.
    await fly(80, true)
    await fly(2)
    const fitted = await until('BRAVO-2 refitted', 60_000, () => {
      const f = fits.get('fit-a2')?.performanceFit
      return f && f.flights === 1 ? f : undefined
    })
    const factor = fitted.figures.find((x) => x.key === 'nav.performance_factor')?.value ?? 0
    if (!within(factor, 1.08, 0.01)) throw new Error(`factor ${factor}: ${fitted.note}`)
    pass(`refuelled, BRAVO-2's flight is logged and refitted: factor ${factor.toFixed(3)} for its 1.08 (${fitted.note})`)

    const perf = await ops.query({ body: { case: 'performance', value: { assetId: 'a2' } } })
    if (perf.performance?.source !== 'Fitted · 1 flight' || perf.performance.flights !== 1) throw new Error(`section: ${perf.performance?.source}`)
    pass(`the operator's node plans with it: BRAVO-2's Performance section reads "${perf.performance.source}"`)

    // Its next flight against the refitted model.
    await fly(400)
    const next = await agreement('a2', 300)
    const again = next.flightUsed / next.flightPredicted
    if (!within(again, 1, 0.005)) throw new Error(`next flight ×${again.toFixed(4)}`)
    pass(`BRAVO-2's next flight agrees with its refitted model: ×${again.toFixed(4)}`)

    const waiting = await until("GOLF-7's large refit", 60_000, () => fits.get('fit-h7')?.performanceFit?.pending)
    const proposed = waiting.figures.find((x) => x.key === 'nav.performance_factor')?.value ?? 0
    if (!within(proposed, 1.6, 0.01) || fits.get('fit-h7')!.performanceFit!.figures.length) throw new Error(`proposal ${JSON.stringify(waiting.figures)}`)
    pass(`GOLF-7's refit moves its factor to ${proposed.toFixed(3)}, past 30%: it waits for an operator, the model in use unchanged`)

    await ops.request({
      case: 'overrideEntity',
      value: { entityId: 'fit-h7', fieldPath: 'performance_fit.decision', value: create(EntitySchema, { performanceFit: { decision: `accept:${waiting.id}` } }) },
    })
    const accepted = await until('the accepted refit, from the asset node', 60_000, () => {
      const f = fits.get('fit-h7')?.performanceFit
      return f && !f.pending && f.figures.length ? f : undefined
    })
    if (accepted.figures[0].value !== proposed || !accepted.note.startsWith('Accepted')) throw new Error(`accepted: ${JSON.stringify(accepted)}`)
    pass(`accepted on the operator's node, GOLF-7's node takes it: ${accepted.note}`)

    console.log(`sim:fit: ${step} checks pass (${Math.round((Date.now() - start) / 1000)} s)`)
  } finally {
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e) => {
    console.error('FAIL', e instanceof Error ? e.message : e)
    process.exit(1)
  },
)
