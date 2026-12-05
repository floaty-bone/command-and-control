/**
 * The schema round trip, run headless: `npm run check:schema`.
 *
 * Runs the simulation for ten minutes with every kind of order in play, and every 30 s converts each
 * asset, track, zone, task and alert to its schema message, encodes it to bytes, decodes it and
 * converts it back. Anything an operator can see that doesn't survive is a schema or converter bug.
 * Fields only the simulator has (ground truth, planner state) are left out on purpose.
 */
import { create, fromBinary, toBinary } from '@bufbuild/protobuf'
import { timestampFromMs } from '@bufbuild/protobuf/wkt'
import { EntitySchema, Template } from '../gen/c2/v1alpha/entity_pb'
import { FeatureSetSchema, LayerStyle, SourceRole, SourceShape, SourceState } from '../gen/c2/v1alpha/source_pb'
import { TaskSchema } from '../gen/c2/v1alpha/task_pb'
import { AlertSchema } from '../gen/c2/v1alpha/alert_pb'
import { ClientMessageSchema, QueryReplySchema, RouteSettingsSchema } from '../gen/c2/v1alpha/api_pb'
import * as C from './convert'
import { assignTask, BASE, initialWorld, stepWorld, stopTask, type World } from '../data/tasks'
import { movingRuntimeS, runtimeS } from '../data/assets'
import { vehicleOf } from '../vehicles'
import { INITIAL_ZONES } from '../data/zones'
import { classify } from '../data/tracks'
import { acknowledge } from '../data/alerts'
import { hae, undulation } from '../data/geoid'

/** Fields only the simulator has, which the wire deliberately doesn't carry. */
const SIM_ONLY: Record<string, string[]> = {
  asset: ['status', 'anchor', 'expended'],
  track: ['contactId', 'picture', 'cov', 'wander'],
  task: ['route', 'routeIndex', 'routeLengthM', 'sortie'],
  zone: [],
  alert: [],
}

const normalise = (o: unknown, kind: string): unknown => {
  if (Array.isArray(o)) return o.map((x) => normalise(x, ''))
  if (o && typeof o === 'object') {
    const out: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(o)) {
      if (SIM_ONLY[kind]?.includes(k)) continue
      if (v === undefined || (kind === 'task' && k === 'cancelRequested' && v === false)) continue
      out[k] = normalise(v, '')
    }
    return out
  }
  return o
}

let compared = 0
const diffs: string[] = []
const same = (a: unknown, b: unknown, path: string) => {
  if (typeof a === 'number' && typeof b === 'number') {
    if (Math.abs(a - b) > 1e-6 * Math.max(1, Math.abs(a))) diffs.push(`${path}: ${a} != ${b}`)
    return
  }
  if (a && b && typeof a === 'object' && typeof b === 'object') {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)])
    for (const k of keys) same((a as never)[k], (b as never)[k], `${path}.${k}`)
    return
  }
  if (a !== b) diffs.push(`${path}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`)
}

let bytes = 0
function check(w: World) {
  const round = <T, M>(kind: string, items: T[], to: (x: T) => M, schema: never, from: (m: M) => T, id: (x: T) => string) => {
    for (const x of items) {
      const bin = toBinary(schema, to(x) as never)
      bytes += bin.length
      const back = from(fromBinary(schema, bin) as M)
      same(normalise(x, kind), normalise(back, kind), `t=${w.time} ${kind} ${id(x)}`)
      compared++
    }
  }
  // Cameras that stream, one live and one not.
  w = { ...w, assets: w.assets.map((a, i) => (i < 2 ? { ...a, video: { url: `http://media:8889/${a.callsign}/whep`, live: i === 0 } } : a)) }
  // An asset comes back with what the wire always says of it: the home it returns to, how long it lasts at
  // cruise, worked out from its type when it leaves them unsaid, and its type's weather limits.
  const said = w.assets.map((a) => ({
    ...a,
    home: a.home ?? BASE,
    movingRuntimeS: a.movingRuntimeS ?? movingRuntimeS(a),
    runtimeS: a.runtimeS ?? runtimeS(a),
    ...(a.source ? {} : { weatherLimits: { windMs: vehicleOf(a).weather.windMs, gustMs: vehicleOf(a).weather.gustMs } }),
  }))
  round('asset', said, C.assetToEntity, EntitySchema as never, C.entityToAsset, (a) => a.callsign)
  // On the wire a position is above the ellipsoid: sea level plus the geoid there (GEODESY_PLAN step 3).
  for (const a of said) {
    const wire = C.assetToEntity(a).location!.position!
    if (Math.abs(wire.altHaeM - hae(a.lat, a.lon, a.alt)) > 1e-9 || Math.abs(wire.altHaeM - a.alt - undulation(a.lat, a.lon)) > 1e-9)
      diffs.push(`${a.callsign}: published at ${wire.altHaeM} HAE for ${a.alt} m above sea level`)
  }
  round('track', w.tracks, (t) => C.trackToEntity(t, w.time), EntitySchema as never, C.entityToTrack, (t) => t.name)
  round('zone', w.zones, C.zoneToEntity, EntitySchema as never, C.entityToZone, (z) => z.name)
  round('task', w.tasks, C.taskToProto, TaskSchema as never, C.protoToTask, (t) => t.name)
  round('alert', w.alerts, C.alertToProto, AlertSchema as never, C.protoToAlert, (a) => a.id)
}

let w = initialWorld(INITIAL_ZONES)
const seen = new Set<string>()
for (let t = 1; t <= 600; t++) {
  w = stepWorld(w, 1)
  if (t === 20) {
    const zone = w.zones[0]
    const track = w.tracks[0]
    w = assignTask(w, 'a1', { type: 'orbit', center: { lat: 31.05, lon: -7.91 }, radiusM: 800 })
    w = assignTask(w, 'a2', { type: 'search', zoneId: zone.id, zoneName: zone.name })
    if (track) w = assignTask(w, 'h7', { type: 'investigate', trackId: track.id, trackName: track.name })
    if (track) w = assignTask(w, 'g4', { type: 'engage', trackId: track.id, trackName: track.name })
    if (track) w = { ...w, tracks: classify(w.tracks, track.id, 'hostile', w.time) }
    if (track) w = { ...w, tracks: w.tracks.map((t) => (t.id === track.id ? { ...t, threat: true, highValue: true, decisions: { ...t.decisions, threat: { by: 'ops-2', at: w.time } } } : t)) }
    // Its reach in three dimensions (ROUTE_PLANNING_PLAN step 1.1): a range, a ceiling, seen by line of sight.
    if (track)
      w = {
        ...w,
        tracks: w.tracks.map((t) =>
          t.id === track.id
            ? { ...t, threatRangeM: 20_000, threatCeilingM: 6000, threatCeilingRef: 'agl', lineOfSight: true, threatAntennaM: 25, decisions: { ...t.decisions, threatRange: { by: 'ops-1', at: w.time }, threatCeiling: { by: 'ops-1', at: w.time }, lineOfSight: { by: 'ops-2', at: w.time }, threatAntenna: { by: 'ops-2', at: w.time } } }
            : t,
        ),
      }
    // Zones with levels, times in force and hostility: every combination the wire carries.
    w = {
      ...w,
      zones: [
        ...w.zones,
        { id: 'z-r12', name: 'R-12', kind: 'keepOut', shape: { circle: { center: { lat: 31.06, lon: -7.9 }, radiusM: 900 } }, floor: { m: 150, ref: 'agl' }, ceiling: { m: 3000, ref: 'msl' }, active: [{ start: w.time + 60, end: w.time + 600 }, { start: w.time + 3600, end: w.time + 7200 }], hostile: true },
        { id: 'z-cap', name: 'CAP', kind: 'keepIn', shape: { polygon: [{ lat: 31.0, lon: -7.9 }, { lat: 31.01, lon: -7.9 }, { lat: 31.01, lon: -7.89 }] }, ceiling: { m: 1200, ref: 'agl' } },
        { id: 'z-hi', name: 'HI', kind: 'watch', shape: { circle: { center: { lat: 31.02, lon: -7.92 }, radiusM: 400 } }, floor: { m: 2000, ref: 'msl' } },
      ],
    }
    // Two stills on the first track.
    if (track) w = { ...w, tracks: w.tracks.map((t) => (t.id === track.id ? { ...t, media: [1, 2].map((n) => ({ objectId: String(n).repeat(64), contentType: 'image/jpeg', at: w.time - n, caption: 'From ALPHA-1' })) } : t)) }
    // Who the first track is (IDENTITY_PLAN): an interrogator's reply, the names it goes by, its flags; and flags on
    // an asset, whose transponder and serial come with the fleet.
    if (track)
      w = {
        ...w,
        tracks: w.tracks.map((t) =>
          t.id === track.id
            ? {
                ...t,
                transponder: { mode3: 7700, mode5: { platformId: 712, reply: 'correct' }, modeS: { address: 0xa1b2c3, flightId: 'CNM482' }, asked: { at: w.time - 3, by: 'h7' } },
                altIds: [{ type: 'icao', id: 'A1B2C3' }, { type: 'latticeId', id: 'lat-9' }],
                flags: { exercise: true, starred: true },
                decisions: { ...t.decisions, exercise: { by: 'ops-1', at: w.time - 1 }, starred: { by: 'ops-2', at: w.time - 1 } },
              }
            : t,
        ),
      }
    w = { ...w, assets: w.assets.map((a) => (a.id === 'a1' ? { ...a, flags: { simulated: true, emergency: true, starred: true }, decisions: { starred: { by: 'ops-1', at: w.time - 4 }, emergency: { by: 'ops-2', at: w.time - 2 } } } : a)) }
    // A merge, and a split: the second and third tracks name the first as primary, and were split from it.
    const [, merged, split] = w.tracks
    if (track && merged && split)
      w = {
        ...w,
        tracks: w.tracks.map((t) =>
          t === merged ? { ...t, primaryId: track.id } : t === split ? { ...t, decorrelatedFrom: track.id } : t,
        ),
      }
  }
  if (t === 100) w = stopTask(w, 'h7')
  if (t === 120) w = assignTask(w, 'g6', { type: 'hold' }) // refused: link down
  if (t === 130 && w.alerts[0]) w = { ...w, alerts: acknowledge(w.alerts, w.alerts[0].id) }
  for (const task of w.tasks) seen.add(`${task.spec.type}:${task.status}`)
  if (t % 30 === 0) check(w)
}
console.log('compared', compared, 'objects,', bytes, 'bytes encoded')
console.log('task type:status seen', [...seen].sort().join(' '))
if (diffs.length) throw new Error(`Round trip lost data:\n${diffs.slice(0, 30).join('\n')}`)
console.log('Round trip: no differences')

// Every status, including the three that unfold into DONE_NOT_OK with an error code.
const statuses = ['created', 'sent', 'wilco', 'executing', 'complete', 'failed', 'rejected', 'cancelled', 'replaced'] as const
let statusDiffs = 0
for (const status of statuses) {
  const error = status === 'failed' || status === 'rejected' || status === 'cancelled' ? { code: status, message: `why ${status}` } : undefined
  const task = { id: 'x', name: 'TASK-X', assetId: 'a1', spec: { type: 'hold' as const }, status, remainingM: null, ...(error ? { error } : {}) }
  const back = C.protoToTask(fromBinary(TaskSchema, toBinary(TaskSchema, C.taskToProto(task as never))) as never)
  if (JSON.stringify(back) !== JSON.stringify(task)) {
    statusDiffs++
    console.log('status mismatch', status, JSON.stringify(back))
  }
}
if (statusDiffs) throw new Error(`${statusDiffs} task statuses did not round-trip`)
console.log(`All ${statuses.length} task statuses round-trip`)

// Outside sources (DATA_SOURCES_PLAN step 1): the gateway publishes them and the browser only reads them, so what is
// checked is that every field it writes arrives as the app reads it, and a snapshot's points come back to a millionth.
{
  const fetched = timestampFromMs(Date.UTC(2026, 10, 4, 3, 0, 0))
  const src = create(EntitySchema, {
    entityId: 'src-ourairports',
    ontology: { template: Template.SOURCE },
    source: {
      name: 'Airfields', group: 'Air', shape: SourceShape.REFERENCE, state: SourceState.UNREACHABLE, error: '502 Bad Gateway',
      fetchedTime: fetched, itemCount: 3, licence: 'Public domain', attribution: 'OurAirports', role: SourceRole.CONTEXT,
      layers: [{ id: 'airports', name: 'Airports', style: LayerStyle.POINT, count: 3, snapshotParts: ['a'.repeat(64)] }],
      everyS: 604_800, format: 'csv', url: 'https://x.org/a.csv', keyEnv: '',
    },
  })
  const s = C.entityToSource(fromBinary(EntitySchema, toBinary(EntitySchema, src)))
  const want = { id: 'src-ourairports', name: 'Airfields', group: 'Air', shape: 'reference', state: 'unreachable', error: '502 Bad Gateway', itemCount: 3, everyS: 604_800, format: 'csv', licence: 'Public domain', attribution: 'OurAirports' }
  for (const [k, v] of Object.entries(want)) if ((s as unknown as Record<string, unknown>)[k] !== v) throw new Error(`source ${k}: ${String((s as unknown as Record<string, unknown>)[k])}`)
  if (s.layers[0].key !== 'src-ourairports/airports' || s.layers[0].parts[0] !== 'a'.repeat(64) || s.fetchedAt !== C.fromTime(fetched)) throw new Error('source layers or time')

  const feature = create(EntitySchema, {
    entityId: 'metar.GMMX',
    ontology: { template: Template.FEATURE },
    aliases: { name: 'GMMX' },
    location: { position: { latDeg: 31.1, lonDeg: -7.95 } },
    feature: { sourceId: 'src-metar', layerId: 'metar', kind: 'VFR', tags: [{ key: 'Wind kt', value: '4.1' }], observedTime: fetched, magnitude: 4.1 },
  })
  const f = C.entityToFeature(fromBinary(EntitySchema, toBinary(EntitySchema, feature)))
  if (f.layer !== 'src-metar/metar' || f.magnitude !== 4.1 || f.coords[0][0] !== 31.1 || f.tags[0][1] !== '4.1' || f.name !== 'GMMX') throw new Error(`feature: ${JSON.stringify(f)}`)

  // The gateway's encoding: millionths of a degree, each the difference from the one before.
  const pts: [number, number][] = [[31.6069, -8.0363], [31.607, -8.0361], [-89.999999, 179.999999]]
  let pl = 0
  let po = 0
  const coords: number[] = []
  for (const [la, lo] of pts) {
    const a = Math.round(la * 1e6)
    const b = Math.round(lo * 1e6)
    coords.push(a - pl, b - po)
    pl = a
    po = b
  }
  const set = create(FeatureSetSchema, { sourceId: 'src-x', shapes: [{ id: 'l1', layerId: 'lines', name: 'L', kind: 'line', style: LayerStyle.LINE, coords, tags: [] }] })
  const items = C.featureSetToItems(fromBinary(FeatureSetSchema, toBinary(FeatureSetSchema, set)))
  if (items[0].id !== 'src-x/l1' || items[0].style !== 'line' || items[0].coords.some(([la, lo], i) => Math.abs(la - pts[i][0]) > 1e-6 || Math.abs(lo - pts[i][1]) > 1e-6)) throw new Error(`snapshot: ${JSON.stringify(items[0])}`)
  console.log('Sources, features and snapshots read back as published')
}

// A model's run (WEATHER_PLAN step 1): a grid source with the tiles of the run it holds.
{
  const run = Date.UTC(2026, 10, 4, 0, 0, 0)
  const grid = create(EntitySchema, {
    entityId: 'src-wx-gfs',
    ontology: { template: Template.SOURCE },
    source: {
      name: 'GFS 0.25° (NOAA)', group: 'Weather', shape: SourceShape.GRID, state: SourceState.OK, everyS: 21_600, format: 'gfs-filter',
      weather: {
        model: 'GFS', runTime: timestampFromMs(run), stepHours: [0, 1, 2], fields: ['u', 'v', 'ice'], levelsHpa: [1000, 850], bytes: 123_456n, stepsPending: 2,
        tiles: [
          { lat0: 30, lon0: -10, sizeDeg: 5, firstHour: 0, lastHour: 5, objectId: 'b'.repeat(64), bytes: 61_000, overview: false },
          { lat0: 0, lon0: -90, sizeDeg: 90, firstHour: 0, lastHour: 1, objectId: 'c'.repeat(64), bytes: 400_000, overview: true },
        ],
      },
    },
  })
  const s = C.entityToSource(fromBinary(EntitySchema, toBinary(EntitySchema, grid)))
  const w = s.weather
  if (s.shape !== 'grid' || !w || w.model !== 'GFS' || w.runMs !== run || w.runAt !== C.fromTime(timestampFromMs(run)) || w.steps.join() !== '0,1,2' || w.fields.join() !== 'u,v,ice' || w.levels.join() !== '1000,850' || w.bytes !== 123_456 || w.pending !== 2) throw new Error(`weather run: ${JSON.stringify(w)}`)
  const [fine, world] = w.tiles
  if (fine.lat0 !== 30 || fine.lon0 !== -10 || fine.size !== 5 || fine.lastHour !== 5 || fine.objectId !== 'b'.repeat(64) || fine.overview || !world.overview || world.size !== 90 || world.bytes !== 400_000) throw new Error(`weather tiles: ${JSON.stringify(w.tiles)}`)
  console.log('A model run and its tiles read back as published')
}

// What an operator looks at with weather drawn (WEATHER_PLAN step 2): the browser's request, and the node's entity.
{
  const boxes = [{ south: 36, west: 12, north: 39, east: 16 }, { south: -18, west: 178, north: -16, east: -178 }]
  const ask = fromBinary(ClientMessageSchema, toBinary(ClientMessageSchema, create(ClientMessageSchema, { body: { case: 'weatherView', value: { boxes } } })))
  const asked = ask.body.case === 'weatherView' ? ask.body.value.boxes : []
  const view = fromBinary(EntitySchema, toBinary(EntitySchema, create(EntitySchema, { entityId: 'wxview-ops-1', weatherWanted: { boxes } })))
  const same = (got: { south: number; west: number; north: number; east: number }[]) =>
    got.length === 2 && got.every((b, k) => b.south === boxes[k].south && b.west === boxes[k].west && b.north === boxes[k].north && b.east === boxes[k].east)
  if (!same(asked) || !same(view.weatherWanted?.boxes ?? [])) throw new Error(`weather view: ${JSON.stringify(asked)} ${JSON.stringify(view.weatherWanted)}`)
  console.log('A weather view reads back as asked and as published')
}

// Routes (ROUTE_PLANNING_PLAN step 1.2): an order's plan and route, a saved preset, and the settings table.
{
  const plan = { preset: 'contested', settings: { floor: 120, arrive_at: 1_793_000_000_000 }, choices: { icing_tolerance: 'trace', bands: '1500,3000', max_time_to_divert: 'off' } }
  const flight = {
    preset: 'contested',
    modelSource: 'None yet: the direct line at cruise',
    points: [
      { lat: 31.05, lon: -7.9, altM: 5800, timeMs: 1_793_000_000_000, airspeedMps: 56.6, why: 'From here', fuelLeft: 30, visible: true },
      { lat: 31.055, lon: -7.93, altM: 6000, timeMs: 1_793_000_050_000, airspeedMps: 60.2, why: 'Climbs to 6,000 m: 9 kt more tailwind', fuelLeft: 29.6, minSafeAltM: 2400, exposed: true },
      { lat: 31.06, lon: -7.95, altM: 6000, timeMs: 1_793_000_090_000, airspeedMps: 56.6, why: 'Arrives', fuelLeft: 29.2 },
    ],
    // Step 4.2: its cost, options (one with no route, saying why), note, forecast, when and with what.
    cost: { total: 0.9, terms: { fuel: 0.8, time: 0.1 }, timeS: 90, fuelUsed: 0.8, reserveAtB: 73, exposedS: 12, visibleS: 30, hiddenShare: 0.75 },
    // Step 4.4: the limits it presses against, on the route and on an option.
    binding: [{ setting: 'reserve_at_b', value: 10, margin: 0.4, where: 'at B' }, { setting: 'threat_buffer', value: 2000, margin: 120, where: 'SAM-1, leg 7' }],
    options: [
      { label: 'ci 1.0', settings: { cost_index: 1 }, cost: { total: 1.2, terms: { fuel: 0.85, time: 0.35 }, timeS: 80, fuelUsed: 0.85, reserveAtB: 72.9, exposedS: 0, visibleS: 0, hiddenShare: 1 }, points: [{ lat: 31.05, lon: -7.9, altM: 5800, timeMs: 1_793_000_000_000, airspeedMps: 70, why: 'From here' }], binding: [{ setting: 'ceiling', value: 6000, margin: 0, where: 'legs 3–5' }] },
      { label: 'Direct', settings: {}, points: [], note: 'keep-out R-12' },
    ],
    note: 'Holds 4 min to arrive on time',
    forecastRun: 'GFS 06Z',
    // CRITICAL_DATA_PLAN.md step 2: the edition it was planned on.
    dataUsed: [{ sourceId: 'src-terrain', version: 'GLO-30 · EGM96 v1', revision: 3, madeBy: 'gw-1' }],
    plannedAt: 120,
    settingsUsed: { cost_index: 0.05, floor: 120 },
    // Step 4.3c: its ways out from B, one found and one not.
    stored: [
      { kind: 'back', to: 'Home', points: [{ lat: 31.06, lon: -7.95, altM: 6000, timeMs: 1_793_000_090_000, airspeedMps: 56.6, why: 'From here', fuelLeft: 29.2 }, { lat: 31.04, lon: -7.93, altM: 6000, timeMs: 1_793_000_140_000, airspeedMps: 56.6, why: 'Arrives', fuelLeft: 28.8 }], cost: { total: 0.4, terms: { fuel: 0.4 }, timeS: 50, fuelUsed: 0.4, reserveAtB: 72, exposedS: 0, visibleS: 0, hiddenShare: 1 } },
      { kind: 'lost_link', to: 'LS-1', points: [], note: 'No route: keep-out R-12' },
    ],
  }
  const task = { id: 'x', name: 'TASK-X', assetId: 'a1', spec: { type: 'moveTo' as const, point: { lat: 31.06, lon: -7.95 } }, status: 'executing' as const, remainingM: 4000, plan, flight }
  const back = C.protoToTask(fromBinary(TaskSchema, toBinary(TaskSchema, C.taskToProto(task as never))))
  same(normalise(task, 'task'), normalise(back, 'task'), 'task with a route')
  // Step 6.1: a proposal on it, found cut off, and the operator's decision on it.
  const routeProposal = { id: 'x-1', kind: 'direct', label: 'Direct to B', saving: '6 min faster, 9% less fuel', route: { ...flight, options: undefined, stored: undefined }, cutOff: true }
  const proposed = { ...task, proposal: routeProposal }
  same(normalise(proposed, 'task'), normalise(C.protoToTask(fromBinary(TaskSchema, toBinary(TaskSchema, C.taskToProto(proposed as never)))), 'task'), 'task with a proposal')
  const decided = fromBinary(ClientMessageSchema, toBinary(ClientMessageSchema, create(ClientMessageSchema, { body: { case: 'decideRoute', value: { taskId: 'x', proposalId: 'x-1', use: true } } })))
  if (decided.body.case !== 'decideRoute' || decided.body.value.proposalId !== 'x-1' || !decided.body.value.use) throw new Error(`decide route: ${JSON.stringify(decided.body)}`)
  const order = fromBinary(ClientMessageSchema, toBinary(ClientMessageSchema, create(ClientMessageSchema, { body: { case: 'createTask', value: { assigneeId: 'a1', plan: C.planToProto(plan) } } })))
  if (order.body.case !== 'createTask' || !order.body.value.plan) throw new Error('an order lost its plan')
  same(plan, C.planFromProto(order.body.value.plan), 'order plan')
  // A sweep (step 4.4): asked, and answered with the routes kept and the rest.
  const ask = fromBinary(ClientMessageSchema, toBinary(ClientMessageSchema, create(ClientMessageSchema, { body: { case: 'query', value: { body: { case: 'planSweep', value: { assetId: 'a1', to: { latDeg: 31.06, lonDeg: -7.95 }, plan: C.planToProto(plan), axes: [{ setting: 'cost_index', from: 0, to: 5, steps: 6 }, { setting: 'floor', from: 60, to: 300, steps: 4 }] } } } } })))
  const q = ask.body.case === 'query' && ask.body.value.body.case === 'planSweep' ? ask.body.value.body.value : null
  if (!q || q.axes.length !== 2 || q.axes[1].setting !== 'floor' || q.axes[1].steps !== 4 || q.axes[0].to !== 5 || q.to?.lonDeg !== -7.95) throw new Error(`sweep asked: ${JSON.stringify(q)}`)
  const swept = { routes: [flight.options[0]], dominated: [{ label: 'cost_index 0', settings: { cost_index: 0 }, cost: flight.cost, points: [] }], points: 6, failed: 1, note: '1 of 6 with no route: keep-out R-12', ms: 840 }
  const sw = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { sweep: C.sweepToProto(swept as never) })))
  same(normalise(swept, 'sweep'), normalise(C.sweepFromProto(sw.sweep!), 'sweep'), 'sweep')
  // The agent's (step 5.2): a route asked without an order, judged route by route against its authority.
  const routeAsked = fromBinary(ClientMessageSchema, toBinary(ClientMessageSchema, create(ClientMessageSchema, { body: { case: 'query', value: { body: { case: 'planRoute', value: { assetId: 'a1', to: { latDeg: 31.06, lonDeg: -7.95 }, plan: C.planToProto(plan), taskId: 'x' } } } } })))
  const pr = routeAsked.body.case === 'query' && routeAsked.body.value.body.case === 'planRoute' ? routeAsked.body.value.body.value : null
  if (!pr || pr.taskId !== 'x' || pr.assetId !== 'a1' || !pr.plan) throw new Error(`plan route asked: ${JSON.stringify(pr)}`)
  const judged = { ...flight, authority: "floor: 100 m AGL loosens the order's 300 m AGL; an agent may only tighten it", options: flight.options.map((o: object) => ({ ...o, authority: "exposure_allowance_s is a person's to set" })) }
  const routed = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { route: C.flightToProto(judged as never) })))
  same(normalise(judged, 'judged'), normalise(C.flightFromProto(routed.route!), 'judged'), 'a route judged for an agent')
  const saved = { id: 'preset-1', name: 'Night low', base: 'contested', settings: { floor: 45 }, choices: { models: 'ecmwf' } }
  same(saved, C.entityToPreset(fromBinary(EntitySchema, toBinary(EntitySchema, C.presetToEntity(saved)))), 'preset')
  const table = create(RouteSettingsSchema, {
    settings: [{ key: 'floor', group: 'limits', unit: 'm AGL', kind: 'number', min: 0, max: 5000, tighter: 'higher', agent: 'tighten', meaning: 'Lowest', numberDefaults: { range: 300, contested: 60 } }],
    presets: [{ id: 'range', name: 'Range', meaning: 'Far' }],
  })
  const t = C.routeTableFromProto(fromBinary(RouteSettingsSchema, toBinary(RouteSettingsSchema, table)))
  if (t.settings[0].numbers.contested !== 60 || t.settings[0].unit !== 'm AGL' || t.presets[0].name !== 'Range') throw new Error(`route table: ${JSON.stringify(t)}`)
  // The Performance section (step 2.1), as the node answers it.
  // Refitted (step 2.3): its flights, the note, this flight against the model.
  const perf = { vehicle: 'delta-vtol', name: 'Delta wing', source: 'Fitted · 14 flights', figures: 97, placeholders: 80, missing: ['aero.k'], massKg: 85.5, maxTakeoffKg: 106, left: 20, unit: 'kg', hoverPerMin: 1.4, hoverRefused: '', cruiseMps: 56.6, turnRadiusM: 188.5, maxBankDeg: 60, bestRangeMps: 63.8, rangePerUnitM: 9860, altM: 5800, ceilingM: 6000, bestAltM: 6000, flights: 14, fitNote: 'Factor 1.050 from 14 flights', flightUsed: 0.12, flightPredicted: 0.115, flightSeconds: 1800, limits: { ceiling: 6000, wind_limit: 18 }, limitTexts: { icing_tolerance: 'trace' } }
  const reply = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { performance: perf })))
  const { $typeName: _, rangeByAltitude: noRows, fitted: noFigures, pendingFit: noProposal, ...p } = reply.performance!
  same(perf, p, 'performance')
  if (noFigures.length || noProposal) throw new Error('a fit from nowhere')
  // A fit waiting for an operator, and the figures in use, every one back.
  const proposal = { id: '42', figures: [{ key: 'nav.performance_factor', value: 1.45, was: 1 }], flights: 3, rmsBefore: 0.3, rmsAfter: 0.01 }
  const fitted = [{ key: 'aero.cd0', value: 0.025, was: 0.022 }]
  const asked = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { performance: { ...perf, pendingFit: proposal, fitted } })))
  const { $typeName: _p, figures: pf, ...pp } = asked.performance!.pendingFit!
  same({ ...proposal, figures: undefined }, { ...pp, figures: undefined }, 'pending fit')
  same(proposal.figures, pf.map(({ $typeName: _f, ...f }) => f), 'pending figures')
  same(fitted, asked.performance!.fitted.map(({ $typeName: _f, ...f }) => f), 'fitted figures')
  // The fit's entity, and the operator's answer as an override's value.
  const fit = fromBinary(EntitySchema, toBinary(EntitySchema, create(EntitySchema, { entityId: 'fit-a1', performanceFit: { assetId: 'a1', flights: 3, pending: proposal, decision: 'accept:42' } })))
  if (fit.performanceFit?.pending?.id !== '42' || fit.performanceFit.decision !== 'accept:42') throw new Error(`fit entity: ${JSON.stringify(fit.performanceFit)}`)
  // A vehicle's burn table, its rates as floats.
  const burn = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { burnTable: { vehicle: 'quadcopter', hash: 'ab', unit: 'Wh', usable: 650, shares: [0, 1], stores: [0], tempDevsK: [0], altsM: [0], airspeedsMps: [0], vsMps: [0], rates: [0.5, 0.75] } })))
  if (burn.burnTable?.rates.join() !== '0.5,0.75' || burn.burnTable.usable !== 650) throw new Error(`burn table: ${JSON.stringify(burn.burnTable)}`)
  // Its chart (step 2.2): range against altitude, every row back.
  const rows = [{ altM: 0, rangePerUnitM: 9860, airspeedMps: 63.8 }, { altM: 6000, rangePerUnitM: 18200, airspeedMps: 76 }]
  const charted = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { performance: { ...perf, rangeByAltitude: rows } })))
  same(rows, charted.performance!.rangeByAltitude.map(({ $typeName: _t, ...r }) => r), 'range by altitude')
  if (noRows.length) throw new Error('rows from nowhere')
  if (diffs.length) throw new Error(`Route round trip lost data:\n${diffs.join('\n')}`)
  console.log('Plans, routes, presets, the settings table and the Performance section read back as sent')
}

// Step 3.3: an operator's landing site reads back as one, and the reach with its divert table as sent.
{
  const site = { id: 'poi-1', name: 'LS-001', lat: 31.1, lon: -7.9, note: '', state: 'open' as const, markedBy: 'Operator', at: 12, kept: true, landingSite: true }
  const back = C.entityToPoint(fromBinary(EntitySchema, toBinary(EntitySchema, C.pointToEntity(site, 12))))
  if (!back.landingSite || back.name !== 'LS-001') throw new Error(`landing site: ${JSON.stringify(back)}`)
  const plain = C.entityToPoint(fromBinary(EntitySchema, toBinary(EntitySchema, C.pointToEntity({ ...site, landingSite: undefined }, 12))))
  if ('landingSite' in plain) throw new Error('a plain point read back as a landing site')
  const divert = { siteId: 'home', name: 'Home', kind: 'home', distanceM: 6000, bearingDeg: 270, timeS: 427, left: 259, leftPercent: 39.9, windMps: 4, gustMps: 6, why: '' }
  const reach = fromBinary(QueryReplySchema, toBinary(QueryReplySchema, create(QueryReplySchema, { reach: { outline: { points: [{ latDeg: 31, lonDeg: -7 }] }, returns: true, altM: 400, unit: 'Wh', diverts: [divert, { ...divert, siteId: 'GMMX', why: 'Behind Keep-out R-12' }], windHeld: true, reserveAtB: 15, reserveAtDivert: 5, radiusM: 20000 } })))
  const r = reach.reach!
  if (r.diverts.length !== 2 || r.diverts[1].why !== 'Behind Keep-out R-12' || r.diverts[0].leftPercent !== 39.9 || !r.returns || r.outline?.points.length !== 1) throw new Error(`reach: ${JSON.stringify(r)}`)
  console.log('A landing site and a reach with its diverts read back as sent')
}

// Step 3.4: an asset's route check reads back as one check per order, every finding as sent.
{
  const zone = { id: 'zone-z1', hard: true, what: 'Enters R-12', detail: 'in 12 min · 30 km ahead · active 14:00–16:30Z' }
  const exposure = { id: 'exposure-t1', hard: false, what: '3 min inside T-0412’s reach', detail: 'in 4 min · 15 km ahead' }
  const e = create(EntitySchema, {
    entityId: 'check-a1',
    ontology: { template: Template.ROUTE_CHECK },
    routeCheck: {
      assetId: 'a1',
      orders: [
        { taskId: 't1', live: true, findings: [{ ...zone, at: { latDeg: 31, lonDeg: -7, altM: 1200, timeMs: 5n }, alongM: 30000 }, exposure] },
        { taskId: 't2', live: false, findings: [] },
      ],
      forecast: 'GFS 06Z · ECMWF 00Z',
      note: '',
    },
  })
  const back = C.entityToChecks(fromBinary(EntitySchema, toBinary(EntitySchema, e)))
  const want = [
    { taskId: 't1', live: true, findings: [zone, exposure], note: '', forecast: 'GFS 06Z · ECMWF 00Z', ready: [] },
    { taskId: 't2', live: false, findings: [], note: '', forecast: 'GFS 06Z · ECMWF 00Z', ready: [] },
  ]
  if (JSON.stringify(back) !== JSON.stringify(want)) throw new Error(`route check: ${JSON.stringify(back)}`)
  const raw = fromBinary(EntitySchema, toBinary(EntitySchema, e)).routeCheck!.orders[0].findings[0]
  if (raw.at?.altM !== 1200 || raw.alongM !== 30000) throw new Error(`a finding's place: ${JSON.stringify(raw.at)}`)
  console.log('A route check reads back as one check per order, every finding as sent')
}
