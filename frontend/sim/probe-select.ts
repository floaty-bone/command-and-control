import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'

/**
 * Read only: how long the operator's node takes to answer what the inspector asks when an asset is selected (its
 * reach outlines, its full reach with the divert table, its performance), each alone and then all at once for every
 * asset, as switching quickly asks them. `npx tsx sim/probe-select.ts`; `C2_NODE_URL` points it at another node.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

const URL = process.env.C2_NODE_URL ?? 'ws://localhost:7070/api'
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

async function main() {
  const op = new NodeClient(URL, { role: ClientRole.OPERATOR, name: 'probe-select' })
  const ids: string[] = []
  op.onEntity = (_type, e) => {
    if (e.ontology?.template === Template.ASSET && !ids.includes(e.entityId)) ids.push(e.entityId)
  }
  await op.connect()
  await op.subscribe({ templates: [] })
  await sleep(1500)
  const timed = async (what: string, ask: () => Promise<unknown>) => {
    const t = performance.now()
    try {
      await ask()
      return `${what} ${Math.round(performance.now() - t)} ms`
    } catch (e) {
      return `${what} failed after ${Math.round(performance.now() - t)} ms (${String(e).slice(0, 60)})`
    }
  }
  const outline = (id: string) => op.query({ body: { case: 'reach', value: { assetId: id, altM: 1000, outlineOnly: true } } })
  const full = (id: string) => op.query({ body: { case: 'reach', value: { assetId: id, altM: 1000, outlineOnly: false } } })
  const perf = (id: string) => op.query({ body: { case: 'performance', value: { assetId: id } } })
  console.log(`${ids.length} assets`)
  for (const id of ids) {
    console.log(id.padEnd(12), await timed('outline', () => outline(id)), '·', await timed('full', () => full(id)), '·', await timed('performance', () => perf(id)))
  }
  // A cheap question asked every 100 ms while one full reach is worked out: how long it waits behind it.
  const big = ids.find((id) => id !== ids[0]) ?? ids[0]
  console.log(`\nperformance of ${ids[0]} every 100 ms while ${big}'s full reach (at a new height, not kept) is worked out:`)
  let done = false
  const t0 = performance.now()
  const reach = op.query({ body: { case: 'reach', value: { assetId: big, altM: 1000 + Math.round(Math.random() * 40) * 25, outlineOnly: false } } }).finally(() => (done = true))
  const waits: string[] = []
  while (!done) {
    const t = performance.now()
    await perf(ids[0]).catch(() => {})
    waits.push(`${Math.round(t - t0)}:${Math.round(performance.now() - t)}`)
    await sleep(100)
  }
  await reach.catch(() => {})
  console.log(`reach ${Math.round(performance.now() - t0)} ms; performance answers (asked at: took ms) ${waits.join(' ')}`)

  console.log('\nall at once:')
  const t = performance.now()
  const all = await Promise.all(ids.flatMap((id) => [timed(`${id} full`, () => full(id)), timed(`${id} outline`, () => outline(id))]))
  console.log(all.join('\n'), `\nall done in ${Math.round(performance.now() - t)} ms`)
  op.close()
  process.exit(0)
}

main().catch((e) => {
  console.error(e)
  process.exit(1)
})
