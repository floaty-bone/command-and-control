import { create } from '@bufbuild/protobuf'
import { ClientRole } from '../src/gen/c2/v1alpha/api_pb'
import { EntitySchema, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToTrack, entityToZone, epoch, LINE_OF_SIGHT_PATH, THREAT_CEILING_PATH, trackToEntity, zoneToEntity } from '../src/proto/convert'
import type { Track } from '../src/data/tracks'
import type { Zone } from '../src/data/zones'
import { startMesh, until } from './testMesh'

/**
 * Zones and threats in three dimensions and time (ROUTE_PLANNING_PLAN step 1.1), across two operators on two nodes
 * of a mesh of its own (ports 7200-7201): `npm run sim:zones`. One draws a zone with a floor, a ceiling, times in force
 * and hostility, and the other sees all of it; each then edits a different field at once, and both edits stand on
 * both; a floor above the ceiling is refused with the reason; a threat's ceiling and line of sight set on one are
 * seen on the other. `C2_NODE_BIN` uses another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never }

/** A value as JSON with its keys in order, so two objects with the same fields compare equal. */
const canon = (v: unknown): string =>
  JSON.stringify(v, (_k, x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([p], [q]) => p.localeCompare(q))) : x))

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

async function operator(port: number, name: string) {
  const entities = new Map<string, Entity>()
  const c = new NodeClient(`ws://localhost:${port}/api`, { role: ClientRole.OPERATOR, name })
  c.onEntity = (_type, e) => entities.set(e.entityId, e)
  await c.connect()
  await c.subscribe({ templates: [Template.GEO, Template.TRACK] })
  const zone = (id: string) => {
    const e = entities.get(id)
    return e ? entityToZone(e) : undefined
  }
  const track = (id: string) => {
    const e = entities.get(id)
    return e ? entityToTrack(e) : undefined
  }
  return { c, zone, track }
}

async function main() {
  const mesh = await startMesh([
    { id: 'ops-a', role: 'operator', port: 7200, zenoh: 7650 },
    { id: 'ops-b', role: 'operator', port: 7201, zenoh: 7651 },
  ])
  try {
    const a = await operator(7200, 'zones-a')
    const b = await operator(7201, 'zones-b')
    const now = Date.now() / 1000 - epoch() / 1000

    // One draws R-12: 150 m above the ground to 3,000 m above sea level, two windows, hostile.
    const r12: Zone = {
      id: 'z-r12-check',
      name: 'R-12',
      kind: 'keepOut',
      shape: { circle: { center: { lat: 31.06, lon: -7.9 }, radiusM: 900 } },
      floor: { m: 150, ref: 'agl' },
      ceiling: { m: 3000, ref: 'msl' },
      active: [
        { start: Math.round(now + 600), end: Math.round(now + 1800) },
        { start: Math.round(now + 3600), end: Math.round(now + 7200) },
      ],
      hostile: true,
    }
    await a.c.request({ case: 'publishEntity', value: { entity: zoneToEntity(r12) } })
    const seen = await until('R-12 on the other operator', 20_000, () => {
      const z = b.zone(r12.id)
      return z?.ceiling && z.active?.length === 2 ? z : undefined
    })
    if (canon(seen) !== canon(r12)) throw new Error(`R-12 read back as ${JSON.stringify(seen)}`)
    pass('a zone drawn on one operator has its floor, ceiling, windows and hostility on the other')

    // At once: A moves the ceiling, B takes a window off and the hostility. Both stand, on both.
    const fromA = { ...r12, ceiling: { m: 4500, ref: 'msl' as const } }
    const fromB = { ...seen, active: seen.active!.slice(0, 1), hostile: false }
    await Promise.all([
      a.c.request({ case: 'publishEntity', value: { entity: zoneToEntity(fromA) } }),
      b.c.request({ case: 'publishEntity', value: { entity: zoneToEntity(fromB) } }),
    ])
    const merged = (z: Zone | undefined) => z?.ceiling?.m === 4500 && z.active?.length === 1 && !z.hostile && z.floor?.m === 150
    await until('both edits on A', 20_000, () => merged(a.zone(r12.id)))
    await until('both edits on B', 20_000, () => merged(b.zone(r12.id)))
    pass('edits to different fields at once both stand, on both operators')

    // A floor above the ceiling is refused, with the reason, and changes nothing.
    const refused = await b.c
      .request({ case: 'publishEntity', value: { entity: zoneToEntity({ ...r12, floor: { m: 5000, ref: 'msl' }, ceiling: { m: 4500, ref: 'msl' } }) } })
      .then(
        () => null,
        (e: unknown) => String(e),
      )
    if (!refused?.includes('Floor 5000 m is not below the ceiling 4500 m')) throw new Error(`inverted levels: ${refused ?? 'accepted'}`)
    if (a.zone(r12.id)?.floor?.m !== 150) throw new Error('a refused edit changed the zone')
    pass(`inverted levels are refused: "${refused.replace(/^.*?(Floor)/, '$1')}"`)

    // A threat: a workload's track, its ceiling set on A and line of sight on B, both seen on both.
    const sim = new NodeClient('ws://localhost:7200/api', { role: ClientRole.WORKLOAD, name: 'sim' })
    await sim.connect()
    const radar: Track = {
      id: 'trk-sam-check',
      name: 'SAM-1',
      contactId: '',
      platform: 'vehicle',
      disposition: 'hostile',
      decisions: {},
      threat: true,
      highValue: false,
      threatRangeM: 20_000,
      lat: 31.1,
      lon: -7.95,
      alt: 900,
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
    const beat = setInterval(() => sim.request({ case: 'publishEntity', value: { entity: trackToEntity({ ...radar, lastSeen: (Date.now() - epoch()) / 1000 }, now) } }).catch(() => {}), 1000)
    try {
      await until('the track on B', 20_000, () => b.track(radar.id))
      await a.c.request({
        case: 'overrideEntity',
        value: { entityId: radar.id, fieldPath: THREAT_CEILING_PATH, value: create(EntitySchema, { targetPriority: { threatCeilingM: 6000 } }) },
      })
      await b.c.request({
        case: 'overrideEntity',
        value: { entityId: radar.id, fieldPath: LINE_OF_SIGHT_PATH, value: create(EntitySchema, { targetPriority: { lineOfSight: true } }) },
      })
      const both = (t: Track | undefined) => t?.threatCeilingM === 6000 && t.lineOfSight === true && t.threatRangeM === 20_000
      await until('ceiling and line of sight on A', 20_000, () => both(a.track(radar.id)))
      await until('ceiling and line of sight on B', 20_000, () => both(b.track(radar.id)))
      // And they outlast the publisher's next reports, which know nothing of them.
      await new Promise((r) => setTimeout(r, 3000))
      if (!both(a.track(radar.id)) || !both(b.track(radar.id))) throw new Error('a report undid the threat fields')
      pass("a threat's ceiling set on one operator and line of sight on the other stand on both, through the next reports")
    } finally {
      clearInterval(beat)
    }
    console.log(`sim:zones: ${step} checks pass`)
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
