import { create } from '@bufbuild/protobuf'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from './scratch'
import { join } from 'node:path'
import { ClientRole, type Viewshed } from '../src/gen/c2/v1alpha/api_pb'
import { EntitySchema, Template, type Entity } from '../src/gen/c2/v1alpha/entity_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { entityToTrack, epoch, LINE_OF_SIGHT_PATH, THREAT_ANTENNA_PATH, THREAT_CEILING_PATH, trackToEntity } from '../src/proto/convert'
import type { Track } from '../src/data/tracks'
import { idOf, sleep, startMesh, until } from './testMesh'

/**
 * Terrain masking (ROUTE_PLANNING_PLAN step 3.2) on a mesh of its own (ports 7230-7231): `npm run sim:mask`. The
 * operator node keeps a terrain store (TERRAIN_PLAN.md) and makes the real terrain, Copernicus GLO-30, for the assets'
 * reach (it needs geodesy/egm2008-1.pgm, and the internet for tiles not yet in node/terrain-store); a radar in the High Atlas
 * is made a line-of-sight threat; its antenna height stands through its publisher's reports; its viewshed names the
 * cover toward GOLF-7 and outlines what it sees at a height, nothing over its ceiling; a second ask uses the kept
 * viewshed. Needs the internet. `KEEP=1` leaves the mesh running to look at (`?node=7230`). `C2_NODE_BIN` uses
 * another build.
 */

declare const process: { env: Record<string, string | undefined>; exit(code?: number): never; on(e: string, f: () => void): void }

let step = 0
const pass = (what: string) => console.log(`ok ${++step}  ${what}`)

process.env.C2_ONBOARD_S ??= '3'

async function main() {
  // The terrain source alone, so the operator node fetches nothing else.
  const sources = mkdtempSync(join(tmpdir(), 'c2-mask-src-'))
  writeFileSync(join(sources, 'terrain.toml'), readFileSync('../node/sources/terrain.toml'))
  const mesh = await startMesh([
    {
      id: 'ops-m',
      role: 'operator',
      port: 7230,
      zenoh: 7660,
      args: ['--sources', sources, '--terrain-store', '../node/terrain-store', '--egm2008', '../geodesy/egm2008-1.pgm'],
    },
    { id: 'asset-m', role: 'asset', port: 7231, zenoh: 7661, assets: ['GOLF-7', 'BRAVO-2'] },
  ])
  const stop = async () => {
    if (!process.env.KEEP) await mesh.stop()
  }
  try {
    const entities = new Map<string, Entity>()
    const ops = new NodeClient('ws://localhost:7230/api', { role: ClientRole.OPERATOR, name: 'mask' })
    ops.onEntity = (_t, e) => entities.set(e.entityId, e)
    await ops.connect()
    await ops.subscribe({ templates: [Template.TRACK, Template.ASSET] })
    const sim = new NodeClient('ws://localhost:7230/api', { role: ClientRole.WORKLOAD, name: 'sim' })
    await sim.connect()
    const now = (Date.now() - epoch()) / 1000
    // A radar on the Atlas's north flank, south-west of Marrakesh, with the range a short-range one has.
    const radar: Track = {
      id: 'trk-radar-mask',
      name: 'RADAR-1',
      contactId: '',
      platform: 'vehicle',
      disposition: 'hostile',
      decisions: {},
      threat: true,
      highValue: false,
      threatRangeM: 25_000,
      lat: 31.2,
      lon: -7.85,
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
    const beat = setInterval(() => sim.request({ case: 'publishEntity', value: { entity: trackToEntity({ ...radar, lastSeen: (Date.now() - epoch()) / 1000 }, now) } }).catch(() => {}), 1000)
    process.on('SIGINT', () => clearInterval(beat))
    const track = () => {
      const e = entities.get(radar.id)
      return e ? entityToTrack(e) : undefined
    }
    const set = (path: string, tp: Record<string, unknown>) =>
      ops.request({ case: 'overrideEntity', value: { entityId: radar.id, fieldPath: path, value: create(EntitySchema, { targetPriority: tp }) } })
    await until('the radar on the operator node', 20_000, () => track())
    await set(LINE_OF_SIGHT_PATH, { lineOfSight: true })
    await set(THREAT_ANTENNA_PATH, { threatAntennaM: 15 })
    await sleep(3000)
    const t = track()
    if (!t?.lineOfSight || t.threatAntennaM !== 15 || t.decisions.threatAntenna?.by !== 'ops-m') throw new Error(`antenna: ${JSON.stringify(t)}`)
    pass('a threat’s antenna height is an override of its own, credited, through its publisher’s reports')

    const golf = await until('GOLF-7', 20_000, () => entities.get(idOf('GOLF-7'))?.location?.position)
    const toward = { latDeg: golf.latDeg, lonDeg: golf.lonDeg }
    const ask = async (altM: number) => (await ops.query({ body: { case: 'viewshed', value: { trackId: radar.id, altM, toward } } })).viewshed!
    // The terrain comes in square by square: asked until the cover is named and stays the same twice running.
    // One question at a time: the next goes when the last is answered, so they don't pile up on the node.
    let last: Viewshed | null = null
    let asking = false
    const shed = await until('the cover named from held terrain', 240_000, () => {
      if (!asking) {
        asking = true
        void ask(2500)
          .then((v) => (last = v))
          .finally(() => (asking = false))
      }
      const v = last as Viewshed | null
      return v?.terrainHeld && v.masked.startsWith('Hidden') ? v : undefined
    }).catch((e: Error) => {
      const v = last as Viewshed | null
      throw new Error(`${e.message}; last answer: ${v ? `held ${v.terrainHeld}, "${v.masked}"` : 'none'}`)
    })
    if (!/^Hidden below [\d,]+ m AGL behind the ridge, \d+(\.\d)? km (N|NE|E|SE|S|SW|W|NW)$/.test(shed.masked)) throw new Error(`the line reads "${shed.masked}"`)
    if (shed.antennaM !== 15) throw new Error(`worked out from a ${shed.antennaM} m antenna`)
    pass(`toward GOLF-7: "${shed.masked}"`)

    const lines = shed.outlines.length
    const points = shed.outlines.reduce((n, l) => n + l.points.length, 0)
    if (!lines) throw new Error('no outline at 2,500 m')
    const far = Math.max(...shed.outlines.flatMap((l) => l.points.map((p) => Math.hypot(p.latDeg - radar.lat, (p.lonDeg - radar.lon) * Math.cos((radar.lat * Math.PI) / 180)) * 111_195)))
    if (far > radar.threatRangeM! + 500) throw new Error(`an outline point ${Math.round(far)} m out, past its range`)
    pass(`at 2,500 m MSL: ${lines} lines, ${points} points, all within its range`)

    const t0 = performance.now()
    await ask(2500)
    const again = performance.now() - t0
    pass(`asked again: ${Math.round(again)} ms, from the kept viewshed`)

    await set(THREAT_CEILING_PATH, { threatCeilingM: 2000 })
    await until('the ceiling', 10_000, () => track()?.threatCeilingM === 2000)
    const over = await ask(2500)
    if (over.outlines.length) throw new Error('an outline over its ceiling')
    if (!over.masked.startsWith('Hidden')) throw new Error(`over the ceiling the cover reads "${over.masked}"`)
    pass('over its ceiling nothing is outlined; the cover line still stands')
    await set(THREAT_CEILING_PATH, { threatCeilingM: 0 })

    // Anywhere round it: no heading, the deepest cover.
    const any = (await ops.query({ body: { case: 'viewshed', value: { trackId: radar.id } } })).viewshed!
    if (!any.masked.startsWith('Hidden') || any.outlines.length) throw new Error(`with no heading: "${any.masked}", ${any.outlines.length} lines`)
    pass(`anywhere round it: "${any.masked}"`)

    if (!process.env.KEEP) clearInterval(beat)
    console.log(`sim:mask: ${step} checks pass${process.env.KEEP ? '; KEEP=1: the mesh stays up on 7230-7231' : ''}`)
  } finally {
    await stop()
  }
}

main().then(
  () => !process.env.KEEP && process.exit(0),
  (e) => {
    console.error('FAIL', e instanceof Error ? e.message : e)
    process.exit(1)
  },
)
