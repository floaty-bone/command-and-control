import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import type { Candidate } from '../src/gen/c2/v1alpha/api_pb'
import { Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskType } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { epoch, trackToEntity } from '../src/proto/convert'
import type { Track } from '../src/data/tracks'
import { idOf, startMesh, until } from './testMesh'

/**
 * Fleet coordination (FLEET_PLAN): `npm run sim:fleet`, on a mesh of its own (ports 7300-7303): an operator and three
 * asset nodes, GOLF-7's, ALPHA-1's, and one for BRAVO-2, HOTEL-8 and the two ground robots, each with the vehicle models.
 *
 * Step 1, bids: who can investigate a track near Imlil is asked priced, and each asset's own node prices it. The bids
 * come within the budget; each that its node could plan matches a route planned for the same asset to the same place;
 * the ground robots, with no performance model, are priced rough; the list is in score order; and with fuel limits on
 * again, a point far past every aircraft's reach is refused for it.
 *
 * `C2_NODE_BIN` uses another build; `KEEP=1` leaves the mesh up afterwards.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

const line = (c: Candidate) => {
  const b = c.bid
  if (!b) return `${c.callsign}: ${c.why || 'no bid'}`
  if (b.refused || c.why) return `${c.callsign}: can't (${b.refused || c.why})`
  const t = b.rough ? '~' : ''
  return `${c.callsign} ${c.score.toFixed(1)}: ${t}${Math.round(b.timeS / 60)} min, ${t}${b.leftAfter.toFixed(0)}% left, stay ${t}${Math.round(b.stayS / 60)} min`
}

async function main() {
  const vehicles = ['--vehicles', '../node/vehicles']
  const mesh = await startMesh([
    { id: 'ops-f', role: 'operator', port: 7300, zenoh: 7700, args: vehicles },
    { id: 'asset-f2', role: 'asset', port: 7301, zenoh: 7701, assets: ['GOLF-7'], args: vehicles },
    { id: 'asset-f3', role: 'asset', port: 7302, zenoh: 7702, assets: ['ALPHA-1'], args: vehicles },
    { id: 'asset-f1', role: 'asset', port: 7303, zenoh: 7703, assets: ['BRAVO-2', 'HOTEL-8', 'DELTA-4', 'FOXTROT-6'], args: vehicles },
  ])
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7300/api', { role: ClientRole.OPERATOR, name: 'fleet' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    await ops.connect()
    await ops.subscribe({ templates: [Template.ASSET, Template.TRACK], tasks: true })
    const fleet = ['GOLF-7', 'ALPHA-1', 'BRAVO-2', 'HOTEL-8', 'DELTA-4', 'FOXTROT-6']
    await until('the fleet on the operator', 30_000, () => fleet.every((cs) => entities.get(idOf(cs))))

    // A vehicle on the ground 2 km north-east of GOLF-7, published by a sensor on the operator's node.
    const sim = new NodeClient('ws://localhost:7300/api', { role: ClientRole.WORKLOAD, name: 'fleet-sim' })
    await sim.connect()
    const now = (Date.now() - epoch()) / 1000
    const track: Track = {
      id: 'trk-fleet-1',
      name: 'TRK-F1',
      contactId: '',
      platform: 'vehicle',
      disposition: 'hostile',
      decisions: {},
      threat: false,
      highValue: false,
      threatRangeM: 0,
      lat: 31.078,
      lon: -7.905,
      alt: 0,
      heading: 0,
      speed: 0,
      quality: 10,
      hits: 5,
      firstSeen: now,
      lastSeen: now,
      trackedBy: [],
      primaryId: null,
      decorrelatedFrom: null,
    }
    const beat = setInterval(() => {
      void sim.request({ case: 'publishEntity', value: { entity: trackToEntity({ ...track, lastSeen: (Date.now() - epoch()) / 1000 }, now) } }).catch(() => {})
    }, 1000)
    try {
      await until('the track on the operator', 20_000, () => entities.get(track.id))

      // 1. Priced by each asset's own node, within the budget (10 s by default, plus the ask there and back).
      const began = Date.now()
      const priced = await ops.whoCan({ taskType: TaskType.INVESTIGATE, trackId: track.id, priced: true })
      const took = (Date.now() - began) / 1000
      const able = priced.filter((c) => !c.why)
      console.log(priced.map(line).map((l) => `      ${l}`).join('\n'))
      if (took > 16) throw new Error(`the bids took ${took.toFixed(1)} s`)
      if (!able.length || !able.every((c) => c.bid && !c.bid.refused)) throw new Error(`bids: ${priced.map(line).join('; ')}`)
      pass(`who can investigate ${track.name}, priced in ${took.toFixed(1)} s: ${able.length} bids from their own nodes`)

      // 2. Planned bids for the aircraft; rough ones for the ground robots, which have no performance model.
      const air = ['GOLF-7', 'BRAVO-2', 'HOTEL-8'].map(idOf)
      const ground = ['DELTA-4', 'FOXTROT-6'].map(idOf)
      const bidOf = (id: string) => able.find((c) => c.assetId === id)?.bid
      const planned = air.filter((id) => bidOf(id) && !bidOf(id)!.rough)
      if (planned.length < 2) throw new Error(`planned bids for ${planned.length} aircraft: ${priced.map(line).join('; ')}`)
      const rough = ground.filter((id) => bidOf(id)?.rough)
      if (!rough.length) throw new Error(`no rough bid for a ground robot: ${priced.map(line).join('; ')}`)
      pass(`aircraft priced by their planners (${planned.length}), ground robots rough (${rough.length}: "${bidOf(rough[0])!.whyRough}")`)

      // 3. Each planned bid is what a route planned for the same asset to the same place costs.
      for (const id of planned) {
        const b = bidOf(id)!
        const reply = await ops.query({ body: { case: 'planRoute', value: { assetId: id, to: { latDeg: track.lat, lonDeg: track.lon } } } })
        const cost = reply.route?.cost
        if (!cost) throw new Error(`no route for ${id}: ${reply.route?.note}`)
        const off = Math.abs(cost.timeS - b.timeS) / Math.max(cost.timeS, 1)
        if (off > 0.1 || Math.abs(cost.reserveAtB - b.leftAfter) > 2) {
          throw new Error(`${id}: bid ${b.timeS.toFixed(0)} s ${b.leftAfter.toFixed(1)}%, route ${cost.timeS.toFixed(0)} s ${cost.reserveAtB.toFixed(1)}%`)
        }
        if (!(b.stayS > 0) || !b.model) throw new Error(`${id}: stay ${b.stayS}, model "${b.model}"`)
      }
      pass(`each planned bid matches a route planned for its asset to the track (time within 10%, left within 2 points)`)

      // 4. Best first: by score, a rough bid after a planned one at the same score.
      const scores = able.map((c) => c.score)
      if (!scores.every((s, i) => i === 0 || s >= scores[i - 1] - 1e-9)) throw new Error(`not in score order: ${scores}`)
      // Soonest, the default: the first is on station within a minute of the soonest.
      const soonest = Math.min(...able.map((c) => c.bid!.timeS))
      if (able[0].bid!.timeS > soonest + 60) throw new Error(`soonest picked ${able[0].callsign} at ${able[0].bid!.timeS.toFixed(0)} s, the soonest is ${soonest.toFixed(0)} s`)
      pass(`best first, soonest by default: ${able[0].callsign} (${able[0].score.toFixed(1)}), then ${able.slice(1).map((c) => c.callsign).join(', ')}`)

      // 5. Fuel limits on again: a point 1,000 km away is past every aircraft's reach.
      const far = await ops.whoCan({ taskType: TaskType.MOVE_TO, point: { latDeg: 40.0, lonDeg: -7.9 }, priced: true })
      const refused = far.filter((c) => air.includes(c.assetId) && /Can't get there and back|No route/.test(c.why))
      if (refused.length !== air.length) throw new Error(`far point: ${far.map(line).join('; ')}`)
      pass(`a point 1,000 km away is refused for every rotorcraft, fuel limits on: "${refused[0].why}"`)
      if (process.env.KEEP) {
        console.log('KEEP=1: the mesh stays up (ops-f on 7300), the track still published; Ctrl+C to stop')
        await new Promise(() => {})
      }
    } finally {
      clearInterval(beat)
    }
  } finally {
    await mesh.stop()
  }
}

main().then(
  () => process.exit(0),
  (e: unknown) => {
    console.error(`FAIL  ${e instanceof Error ? e.message : String(e)}`)
    process.exit(1)
  },
)
