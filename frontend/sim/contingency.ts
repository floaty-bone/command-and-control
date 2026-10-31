import { spawnSync } from 'node:child_process'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { ContingencyAction, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { INITIAL_ASSETS } from '../src/vehicles/fleet'
import { metresBetween } from '../src/data/geo'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * The contingency drill (HARDWARE_PLAN.md step 6): with `npm run dev` running, `npm run sim:contingency` sends
 * BRAVO-2 away, kills asset-1 — the node its flight controller answers to — halfway, and checks that the flight
 * controller brought the vehicle home on its own and is holding there, still in its contingency, once the
 * node's watchdog has it back. Then that orders wait for a resume, and that resuming works.
 *
 * It watches from ops-1, the operator's node, which stays up throughout.
 */

declare const process: { env: Record<string, string | undefined>; platform: string; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const HOME = INITIAL_ASSETS.find((a) => a.id === 'a2')!

const assets = new Map<string, Entity>()
const client = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'contingency' })
client.onEntity = (type, e) => {
  if (e.ontology?.template !== Template.ASSET) return
  if (type === EventType.DELETED) assets.delete(e.entityId)
  else assets.set(e.entityId, e)
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
async function until<T>(label: string, ms: number, probe: () => T | undefined | false): Promise<T> {
  const end = Date.now() + ms
  while (Date.now() < end) {
    const v = probe()
    if (v) return v
    await sleep(200)
  }
  throw new Error(`${label}: not seen within ${ms / 1000}s`)
}

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)
const bravo = () => [...assets.values()].find((e) => e.aliases?.name === 'BRAVO-2')
const fromHome = (e: Entity | undefined) => {
  const p = e?.location?.position
  return p ? metresBetween(p.latDeg, p.lonDeg, HOME.lat, HOME.lon) : Infinity
}

/** Kills the node process for asset-1, as a crash would. */
function killAssetNode() {
  const killed =
    process.platform === 'win32'
      ? spawnSync('powershell', [
          '-NoProfile',
          '-Command',
          "Get-CimInstance Win32_Process -Filter \"Name='c2-node.exe'\" | Where-Object { $_.CommandLine -match '--node-id asset-1' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force; $_.ProcessId }",
        ])
      : spawnSync('pkill', ['-9', '-f', '--', '--node-id asset-1'])
  const out = killed.stdout?.toString().trim()
  if (killed.status !== 0 || (process.platform === 'win32' && !out)) throw new Error('could not find asset-1 to kill')
}

async function main() {
  await client.connect()
  await client.subscribe({ templates: [Template.ASSET] })

  // 1. BRAVO-2 is flown and hearing its node, with Return armed.
  let b = await until('BRAVO-2 flown and connected', 60_000, () => {
    const e = bravo()
    return e?.autopilot?.connected ? e : undefined
  })
  if (b.autopilot?.contingency !== ContingencyAction.UNSPECIFIED) {
    await client.request({ case: 'resumeMission', value: { entityId: b.entityId } })
    await until('the last drill resumed', 10_000, () => bravo()?.autopilot?.contingency === ContingencyAction.UNSPECIFIED)
  }
  await client.request({ case: 'setContingency', value: { entityId: b.entityId, action: ContingencyAction.RETURN } })
  await until('Return armed', 10_000, () => bravo()?.autopilot?.armed === ContingencyAction.RETURN)
  pass('BRAVO-2 is flown by its flight controller, Return armed')

  // 2. Sent away, 1.5 km north-east of home.
  const point = { latDeg: HOME.lat + 0.0095, lonDeg: HOME.lon + 0.011 }
  await client.request({ case: 'createTask', value: { assigneeId: b.entityId, spec: { spec: { case: 'moveTo', value: { point } } } } })
  b = await until('BRAVO-2 600 m out', 150_000, () => (fromHome(bravo()) > 600 ? bravo() : undefined))
  pass(`BRAVO-2 on its way, ${Math.round(fromHome(b))} m from home`)

  // 3. Its node dies.
  killAssetNode()
  const killedAt = Date.now()
  pass('asset-1 killed')

  // 4. The node's watchdog brings it back; the flight controller has been flying its contingency meanwhile.
  await until('asset-1 back, hearing BRAVO-2', 90_000, () => {
    const e = bravo()
    return e?.autopilot?.connected && Date.now() - killedAt > 2_000 && (e.provenance?.sourceUpdateTime?.physicalMs ?? 0n) > BigInt(killedAt)
  })
  const back = (Date.now() - killedAt) / 1000
  b = await until('the contingency reported', 10_000, () => (bravo()?.autopilot?.contingency === ContingencyAction.RETURN ? bravo() : undefined))
  pass(`asset-1 back after ${back.toFixed(0)} s; BRAVO-2 is flying its contingency, Return, ${Math.round(fromHome(b))} m from home`)

  // 5. Home, and holding there, still in the contingency.
  await until('BRAVO-2 home', 180_000, () => fromHome(bravo()) < 30)
  await sleep(5_000)
  b = bravo()!
  if (fromHome(b) > 30) throw new Error(`BRAVO-2 drifted to ${Math.round(fromHome(b))} m from home`)
  if (b.autopilot?.contingency !== ContingencyAction.RETURN) throw new Error('the contingency ended by itself')
  pass(`BRAVO-2 home (${Math.round(fromHome(b))} m off) and holding, contingency still active`)

  // 6. Orders wait for a resume.
  try {
    await client.request({ case: 'createTask', value: { assigneeId: b.entityId, spec: { spec: { case: 'moveTo', value: { point } } } } })
    throw new Error('an order was taken during the contingency')
  } catch (e) {
    const m = e instanceof Error ? e.message : String(e)
    if (m !== 'Contingency active: resume first') throw e
  }
  pass('an order is refused: "Contingency active: resume first"')

  // 7. The operator resumes.
  await client.request({ case: 'resumeMission', value: { entityId: b.entityId } })
  await until('the contingency ended', 10_000, () => bravo()?.autopilot?.contingency === ContingencyAction.UNSPECIFIED)
  pass('resumed: BRAVO-2 takes orders again')
}

main()
  .then(() => {
    console.log('contingency drill passed')
    client.close()
    process.exit(0)
  })
  .catch((e) => {
    console.error(`contingency drill FAILED at step ${step + 1}: ${e instanceof Error ? e.message : e}`)
    client.close()
    process.exit(1)
  })
