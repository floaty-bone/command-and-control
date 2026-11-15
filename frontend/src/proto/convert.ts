import { create, fromBinary, type MessageInitShape } from '@bufbuild/protobuf'
import { timestampFromMs, timestampMs, type Timestamp } from '@bufbuild/protobuf/wkt'
import { AlertLevel as PbAlertLevel, AlertSchema, type Alert as PbAlert } from '../gen/c2/v1alpha/alert_pb'
import { HlcSchema, type Hlc, type Provenance } from '../gen/c2/v1alpha/common_pb'
import {
  AltIdType,
  ConnectionStatus,
  ContingencyAction,
  InterrogationResponse,
  Disposition as PbDisposition,
  EntitySchema,
  Environment,
  HealthStatus,
  OperationalState,
  PlatformType,
  PowerType,
  ProblemLevel,
  SensorType,
  StreamStatus,
  PointState,
  Template,
  ZoneKind as PbZoneKind,
  AltRef as PbAltRef,
  type Aliases as PbAliases,
  type Entity,
  IndicatorsSchema,
  type Indicators,
  type Problem as PbProblem,
  type TransponderCodes,
} from '../gen/c2/v1alpha/entity_pb'
import {
  DeliveryState,
  TaskErrorCode,
  TaskLogKind,
  TaskSchema,
  TaskSpecSchema,
  TaskStatus as PbTaskStatus,
  TaskType as PbTaskType,
  type Task as PbTask,
  type TaskSpec as PbTaskSpec,
  PlanRequestSchema,
  RouteSchema,
  type PlanRequest as PbPlanRequest,
  type Route as PbRoute,
} from '../gen/c2/v1alpha/task_pb'
import type { RouteSettings as PbRouteSettings, Sweep as PbSweep, SweepSchema } from '../gen/c2/v1alpha/api_pb'
import type { Binding, FlightCost, FlightOption, FlightPoint, FlightRoute, OrderCheck, Plan, RouteSetting, RouteTable, SavedPreset, StoredRoute, SweepResult } from '../data/route'
import type { Alert, AlertLevel } from '../data/alerts'
import { movingRuntimeS, runtimeS, type Asset, type AssetKind, type Autopilot, type Contingency, type PowerSource } from '../data/assets'
import type { Platform } from '../data/contacts'
import type { Disposition } from '../data/disposition'
import { FLAG_PATH, isSquawk, type AltId, type AltIdType as AltIdKind, type Flags, type IffReply, type Transponder } from '../data/identity'
import type { Problem } from '../data/attention'
import { KNOT_MS } from '../data/geo'
import { componentsOf, healthOf, type Health } from '../data/health'
import { sensorOf, type SensorState } from '../data/sensors'
import type { Rule } from '../data/rules'
import type { Team } from '../data/teams'
import { BASE, catalogFor, orbitRadiusOf, type Task, type TaskLogEntry, type TaskSpec, type TaskStatus, type TaskType } from '../data/tasks'
import type { Decided, Track } from '../data/tracks'
import { SIGNAL_DROP_S, type Signal } from '../data/signals'
import { POINT_LIFE_S, type Point } from '../data/points'
import type { VehicleTelemetry } from '../data/vehicleTelemetry'
import { vehicleOf } from '../vehicles'
import { isVehicleTypeId } from '../vehicles'
import type { AltRef, Level, Zone, ZoneKind } from '../data/zones'
import { EditionSchema, LayerStyle as PbLayerStyle, SourceShape, SourceState as PbSourceState, SourceTier as PbSourceTier, type FeatureSet, type SignedEdition } from '../gen/c2/v1alpha/source_pb'
import { decodeCoords, type LayerItem, type LayerStyle, type Source, type SourceState, type SourceTier } from '../data/sources'
import { hae, msl } from '../data/geoid'

/**
 * The app's types to schema messages and back: the edge where the simulation meets the wire.
 *
 * Units change here (knots to metres per second) and simulation time becomes wall time: second 0
 * of the demo is `epoch()`. What the simulator alone needs — a contact's ground truth, an
 * aircraft's idle anchor, a search's route — stays behind; `fromEntity` and friends fill those with
 * neutral values.
 */

/**
 * Wall time of simulation second 0. A fixed date by default, which keeps the round-trip check
 * reproducible; the simulator process sets it to now, so what it publishes is in real time and the
 * node's expiry (on the real clock) doesn't sweep it away.
 */
let epochMs = Date.UTC(2026, 0, 1)
export function setEpoch(ms: number) {
  epochMs = ms
}
export const epoch = () => epochMs

/** The node the simulation publishes as, until there are real nodes (phase 2). */
export const SIM_NODE = 'sim'

/** How long a published asset or track lives without a republish: Lattice's heartbeat pattern. */
const EXPIRY_S = 5 * 60

const toTime = (s: number): Timestamp => timestampFromMs(epochMs + s * 1000)
export const fromTime = (t: Timestamp | undefined) => (t ? (timestampMs(t) - epochMs) / 1000 : 0)
const toHlc = (s: number, nodeId = SIM_NODE): Hlc =>
  create(HlcSchema, { physicalMs: BigInt(Math.round(epochMs + s * 1000)), logical: 0, nodeId })
const fromHlc = (h: Hlc | undefined) => (h ? (Number(h.physicalMs) - epochMs) / 1000 : 0)

/** A two-way table between one of our string unions and a schema enum. */
function table<K extends string, V extends number>(pairs: Record<K, V>) {
  const back = new Map<number, K>(Object.entries(pairs).map(([k, v]) => [v as number, k as K]))
  return {
    to: (k: K): V => pairs[k],
    from: (v: number, fallback: K): K => back.get(v) ?? fallback,
  }
}

const DISPOSITION = table<Disposition, PbDisposition>({
  unknown: PbDisposition.UNKNOWN,
  friendly: PbDisposition.FRIENDLY,
  hostile: PbDisposition.HOSTILE,
  suspicious: PbDisposition.SUSPICIOUS,
  assumedFriendly: PbDisposition.ASSUMED_FRIENDLY,
  neutral: PbDisposition.NEUTRAL,
  pending: PbDisposition.PENDING,
})
/** An asset's kind is its domain. */
const ALT_ID = table<AltIdKind, AltIdType>({
  icao: AltIdType.ICAO,
  flightId: AltIdType.FLIGHT_ID,
  takUid: AltIdType.TAK_UID,
  latticeId: AltIdType.LATTICE_ID,
  serial: AltIdType.SERIAL_NUMBER,
  link16: AltIdType.LINK16_TRACK_NUMBER,
})
const IFF = table<IffReply, InterrogationResponse>({
  correct: InterrogationResponse.CORRECT,
  incorrect: InterrogationResponse.INCORRECT,
  none: InterrogationResponse.NO_RESPONSE,
})
const POWER = table<PowerSource, PowerType>({ battery: PowerType.BATTERY, fuel: PowerType.FUEL })
const ENVIRONMENT = table<AssetKind, Environment>({ air: Environment.AIR, sea: Environment.SURFACE, ground: Environment.LAND })
const ASSET_PLATFORM: Record<AssetKind, PlatformType> = {
  air: PlatformType.UAV,
  sea: PlatformType.SURFACE_VESSEL,
  ground: PlatformType.VEHICLE,
}
const PLATFORM = table<Platform, PlatformType>({
  person: PlatformType.PERSON,
  animal: PlatformType.ANIMAL,
  car: PlatformType.CAR,
  vehicle: PlatformType.VEHICLE,
  uav: PlatformType.UAV,
  aircraft: PlatformType.AIRCRAFT,
})
const HEALTH = table<Health, HealthStatus>({
  healthy: HealthStatus.HEALTHY,
  warn: HealthStatus.WARN,
  fail: HealthStatus.FAIL,
  offline: HealthStatus.OFFLINE,
})
const SENSOR_STATE = table<SensorState, OperationalState>({
  operational: OperationalState.OPERATIONAL,
  degraded: OperationalState.DEGRADED,
  off: OperationalState.OFF,
})
const ALT_REF = table<AltRef, PbAltRef>({ msl: PbAltRef.MSL, agl: PbAltRef.AGL })

const ZONE_KIND = table<ZoneKind, PbZoneKind>({
  keepIn: PbZoneKind.KEEP_IN,
  keepOut: PbZoneKind.KEEP_OUT,
  watch: PbZoneKind.WATCH,
  loiter: PbZoneKind.LOITER,
})
export const TASK_TYPE = table<TaskType, PbTaskType>({
  moveTo: PbTaskType.MOVE_TO,
  hold: PbTaskType.HOLD,
  orbit: PbTaskType.ORBIT,
  investigate: PbTaskType.INVESTIGATE,
  engage: PbTaskType.ENGAGE,
  search: PbTaskType.SEARCH,
  returnToBase: PbTaskType.RETURN_TO_BASE,
  job: PbTaskType.JOB,
})
const ALERT_LEVEL = table<AlertLevel, PbAlertLevel>({
  advisory: PbAlertLevel.ADVISORY,
  caution: PbAlertLevel.CAUTION,
  warning: PbAlertLevel.WARNING,
})

/** An operator's classification as the wire carries it. */
export const dispositionToProto = (d: Disposition): PbDisposition => DISPOSITION.to(d)

/** The field an operator's classification overrides. */
export const DISPOSITION_PATH = 'mil_view.disposition'
/** The fields an operator's flags override, one each so two operators' flags don't collide. */
export const THREAT_PATH = 'target_priority.threat'
export const HIGH_VALUE_PATH = 'target_priority.high_value_target'
/** The field an operator's track made from a signal overrides, on the signal. */
export const SIGNAL_TRACK_PATH = 'signal.track_id'
/** The field an operator's threat range overrides. */
export const THREAT_RANGE_PATH = 'target_priority.threat_range_m'
/** The fields an operator's threat ceiling and line of sight override (ROUTE_PLANNING_PLAN step 1.1). */
export const THREAT_CEILING_PATH = 'target_priority.threat_ceiling_m'
export const LINE_OF_SIGHT_PATH = 'target_priority.line_of_sight'
/** The field an operator's antenna height on a threat overrides (ROUTE_PLANNING_PLAN step 3.2). */
export const THREAT_ANTENNA_PATH = 'target_priority.threat_antenna_m'
/** The field a merge or split overrides, on the secondary. */
export const CORRELATION_PATH = 'correlation'
/** The field each operator decision on a track overrides. */
const DECISION_PATH: Record<keyof Track['decisions'], string> = {
  disposition: DISPOSITION_PATH,
  threat: THREAT_PATH,
  highValue: HIGH_VALUE_PATH,
  threatRange: THREAT_RANGE_PATH,
  threatCeiling: THREAT_CEILING_PATH,
  lineOfSight: LINE_OF_SIGHT_PATH,
  threatAntenna: THREAT_ANTENNA_PATH,
  correlation: CORRELATION_PATH,
  ...FLAG_PATH,
}

/**
 * Who made an override, for people: a TAK or Lattice user by the name after the colon
 * ("gw-1/tak:VIPER"), anyone else by their node.
 */
const deciderOf = (p: Provenance | undefined) => {
  const user = p?.integrationName.split(':')[1]
  return user || p?.sourceNodeId || 'unknown'
}

// --- Identity (IDENTITY_PLAN) -------------------------------------------------------------------

/** Its name and every other name it goes by. */
const aliasesOf = (name: string, altIds: AltId[] | undefined): MessageInitShape<typeof EntitySchema>['aliases'] => ({
  name,
  alternateIds: (altIds ?? []).map((a) => ({ id: a.id, type: ALT_ID.to(a.type) })),
})

const altIdsOf = (a: PbAliases | undefined): AltId[] | undefined =>
  a?.alternateIds.length ? a.alternateIds.filter((x) => x.type !== AltIdType.UNSPECIFIED).map((x) => ({ id: x.id, type: ALT_ID.from(x.type, 'serial') })) : undefined

const transponderToPb = (t: Transponder | undefined): MessageInitShape<typeof EntitySchema>['transponderCodes'] =>
  t && {
    mode3: t.mode3 ?? 0,
    mode5: t.mode5 && { mode5PlatformId: t.mode5.platformId, mode5InterrogationResponse: t.mode5.reply ? IFF.to(t.mode5.reply) : InterrogationResponse.UNSPECIFIED },
    modeS: t.modeS && { address: t.modeS.address, id: t.modeS.flightId ?? '' },
    interrogatedTime: t.asked ? toTime(t.asked.at) : undefined,
    interrogatedBy: t.asked?.by ?? '',
  }

/** The codes as the app reads them. A Mode 3/A that isn't four octal digits is malformed, and left out. */
function transponderOf(t: TransponderCodes | undefined): Transponder | undefined {
  if (!t) return undefined
  if (t.mode3 && !isSquawk(t.mode3)) console.warn(`Mode 3/A ${t.mode3} is not an octal code: left out`)
  const reply = t.mode5?.mode5InterrogationResponse
  return {
    ...(t.mode3 && isSquawk(t.mode3) ? { mode3: t.mode3 } : {}),
    ...(t.mode5 ? { mode5: { platformId: t.mode5.mode5PlatformId, ...(reply ? { reply: IFF.from(reply, 'none') } : {}) } } : {}),
    ...(t.modeS ? { modeS: { address: t.modeS.address, ...(t.modeS.id ? { flightId: t.modeS.id } : {}) } } : {}),
    ...(t.interrogatedTime ? { asked: { at: fromTime(t.interrogatedTime), by: t.interrogatedBy } } : {}),
  }
}

const flagsToPb = (f: Flags | undefined): MessageInitShape<typeof EntitySchema>['indicators'] =>
  f && (f.simulated || f.exercise || f.emergency || f.starred)
    ? { simulated: !!f.simulated, exercise: !!f.exercise, emergency: !!f.emergency, starred: !!f.starred }
    : undefined

function flagsOf(i: Indicators | undefined): Flags | undefined {
  if (!i || !(i.simulated || i.exercise || i.emergency || i.starred)) return undefined
  return {
    ...(i.simulated ? { simulated: true } : {}),
    ...(i.exercise ? { exercise: true } : {}),
    ...(i.emergency ? { emergency: true } : {}),
    ...(i.starred ? { starred: true } : {}),
  }
}

/** Marks an entity as made up by a simulator (`indicators.simulated`), as everything the demo publishes is. */
export function simulated(e: Entity): Entity {
  e.indicators = create(IndicatorsSchema, { ...flagsToPb(flagsOf(e.indicators)), simulated: true })
  return e
}

/** Who it is, as the app keeps it: only what it has. */
const identityOf = (e: Entity) => {
  const transponder = transponderOf(e.transponderCodes)
  const altIds = altIdsOf(e.aliases)
  const flags = flagsOf(e.indicators)
  const sidc = e.symbology?.milStd2525c.length === 15 ? e.symbology.milStd2525c : undefined
  return { ...(transponder ? { transponder } : {}), ...(altIds ? { altIds } : {}), ...(flags ? { flags } : {}), ...(sidc ? { sidc } : {}) }
}

/** Each decision as the override that records it. */
function decisionsToPb<K extends string>(decisions: Partial<Record<K, Decided>>, paths: Record<K, string>) {
  return (Object.entries(decisions) as [K, Decided][]).map(([k, d]) => ({
    fieldPath: paths[k],
    provenance: { sourceNodeId: d.by, sourceUpdateTime: toHlc(d.at, d.by), derivedFrom: d.from ? [d.from] : [] },
  }))
}

/** Who made each override on these paths, and when. */
function decisionsOf<K extends string>(e: Entity, paths: Record<K, string>): Partial<Record<K, Decided>> {
  const out: Partial<Record<K, Decided>> = {}
  for (const [k, path] of Object.entries(paths) as [K, string][]) {
    const o = e.overrides?.overrides.find((x) => x.fieldPath === path)
    if (o)
      out[k] = {
        by: deciderOf(o.provenance),
        at: fromHlc(o.provenance?.sourceUpdateTime),
        // Applied from IFF's suggestion (IDENTITY_PLAN step 3).
        ...(o.provenance?.derivedFrom.includes('iff') ? { from: 'iff' as const } : {}),
      }
  }
  return out
}

// --- Assets ------------------------------------------------------------------------------------

export function assetToEntity(a: Asset): Entity {
  const sensor = sensorOf(a)
  const rf = vehicleOf(a).rf
  return create(EntitySchema, {
    entityId: a.id,
    isLive: true,
    expiryTime: toTime(a.lastHeard + EXPIRY_S),
    // An asset's figures are as of its last report, so that is when the entity last changed.
    provenance: { sourceNodeId: SIM_NODE, integrationName: 'sim', sourceUpdateTime: toHlc(a.lastHeard) },
    // Its vehicle type, so every node and window knows what it is: Lattice's free-text exact model.
    ontology: { template: Template.ASSET, platformType: ASSET_PLATFORM[a.kind], specificType: a.type ?? '' },
    aliases: aliasesOf(a.callsign, a.altIds),
    transponderCodes: transponderToPb(a.transponder),
    indicators: flagsToPb(a.flags),
    symbology: a.sidc ? { milStd2525c: a.sidc } : undefined,
    overrides: a.decisions && Object.keys(a.decisions).length ? { overrides: decisionsToPb(a.decisions, FLAG_PATH) } : undefined,
    milView: { disposition: DISPOSITION.to(a.disposition), environment: ENVIRONMENT.to(a.kind) },
    location: {
      // Above sea level here, above the ellipsoid on the wire (GEODESY_PLAN).
      position: { latDeg: a.lat, lonDeg: a.lon, altHaeM: hae(a.lat, a.lon, a.alt) },
      headingDeg: a.heading,
      speedMps: a.speed * KNOT_MS,
    },
    health: {
      connectionStatus: a.link === 'offline' ? ConnectionStatus.OFFLINE : ConnectionStatus.ONLINE,
      status: HEALTH.to(healthOf(a)),
      components: componentsOf(a).map((c) => ({ id: c.id, name: c.name, health: HEALTH.to(c.health), message: c.message })),
    },
    powerState: { percentRemaining: a.battery, runtimeS: runtimeS(a), movingRuntimeS: movingRuntimeS(a), type: POWER.to(a.power) },
    sensors: {
      sensors: [
        {
          sensorId: sensor.id,
          name: sensor.name,
          type: a.kind === 'sea' ? SensorType.RADAR : SensorType.CAMERA,
          operationalState: SENSOR_STATE.to(sensor.state),
          fieldOfView: { rangeM: sensor.rangeM, maxRangeM: a.sensorRange, halfAngleDeg: sensor.halfAngleDeg, headingDeg: sensor.heading },
          video: a.video ? { url: a.video.url, status: a.video.live ? StreamStatus.LIVE : StreamStatus.INACTIVE } : undefined,
        },
        // Its receiver, for one that takes bearings: all round, as far as it hears.
        ...(rf && !a.source
          ? [
              {
                sensorId: `${a.id}-rf`,
                name: rf.name,
                type: SensorType.RF,
                operationalState: SENSOR_STATE.to(sensor.state === 'off' ? 'off' : 'operational'),
                fieldOfView: { rangeM: sensor.state === 'off' ? 0 : rf.rangeM, maxRangeM: rf.rangeM, halfAngleDeg: 180 },
              },
            ]
          : []),
      ],
    },
    // What it can be given, and how fast it gets there and how wide it circles: what the node judges orders by.
    taskCatalog: a.source
      ? { taskTypes: [] }
      : {
          taskTypes: catalogFor(a).map(TASK_TYPE.to),
          cruiseMps: vehicleOf(a).cruiseKnots * KNOT_MS,
          orbitRadiusM: orbitRadiusOf(a),
          expendable: !!a.expendable,
          // The most wind and gust it flies in (WEATHER_PLAN.md step 6): what its weather is judged against.
          weatherLimits: { windMps: vehicleOf(a).weather.windMs, gustMps: vehicleOf(a).weather.gustMs },
          // Every vehicle of the demo goes home to the one base.
          home: { latDeg: (a.home ?? BASE).lat, lonDeg: (a.home ?? BASE).lon },
        },
    supplies:
      a.munitions || a.rearmUntil !== undefined
        ? {
            munitions: (a.munitions ?? []).map((m) => ({
              id: m.id,
              name: m.name,
              quantity: m.quantity,
              capacity: m.capacity,
              perEngage: m.perEngage,
              rangeM: m.rangeM,
              oneWay: !!m.oneWay,
            })),
            rearmUntil: a.rearmUntil !== undefined ? toTime(a.rearmUntil) : undefined,
          }
        : undefined,
    telemetry: a.telemetry && {
      attitude: { pitchDeg: a.telemetry.attitude.pitch, rollDeg: a.telemetry.attitude.roll, verticalSpeedMps: a.telemetry.attitude.verticalSpeed },
      readings: a.telemetry.readings,
    },
  })
}

/** The entity's telemetry, if it reports any. */
function telemetryOf(e: Entity): VehicleTelemetry | undefined {
  const t = e.telemetry
  if (!t) return undefined
  const at = t.attitude
  return {
    attitude: { pitch: at?.pitchDeg ?? 0, roll: at?.rollDeg ?? 0, verticalSpeed: at?.verticalSpeedMps ?? 0 },
    readings: t.readings.map((r) => ({
      id: r.id,
      group: r.group,
      name: r.name,
      value: r.value,
      unit: r.unit,
      min: r.min,
      max: r.max,
      cautionAbove: r.cautionAbove,
      warningAbove: r.warningAbove,
      cautionBelow: r.cautionBelow,
      warningBelow: r.warningBelow,
      primary: r.primary,
    })),
  }
}

export function entityToAsset(e: Entity): Asset {
  const kind = ENVIRONMENT.from(e.milView?.environment ?? 0, 'ground')
  const p = e.location?.position
  const speed = (e.location?.speedMps ?? 0) / KNOT_MS
  const video = e.sensors?.sensors[0]?.video
  return {
    id: e.entityId,
    callsign: e.aliases?.name ?? '',
    // Its home: the node its publisher is a client of, the first part of the owner key ("asset-1/sim").
    ...(e.provenance?.integrationName.includes('/') ? { node: e.provenance.integrationName.split('/')[0] } : {}),
    ...(e.ontology && isVehicleTypeId(e.ontology.specificType) ? { type: e.ontology.specificType } : {}),
    kind,
    disposition: DISPOSITION.from(e.milView?.disposition ?? 0, 'friendly'),
    // Simulator state: what it was doing is the planner's business, not the wire's.
    status: speed === 0 ? 'idle' : 'active',
    lat: p?.latDeg ?? 0,
    lon: p?.lonDeg ?? 0,
    alt: p ? msl(p.latDeg, p.lonDeg, p.altHaeM) : 0,
    heading: e.location?.headingDeg ?? 0,
    speed,
    battery: e.powerState?.percentRemaining ?? 0,
    // Unspecified is a battery: every source sent one before the type was on the wire.
    power: POWER.from(e.powerState?.type ?? 0, 'battery'),
    sensorRange: e.sensors?.sensors[0]?.fieldOfView?.maxRangeM ?? 0,
    lastHeard: fromHlc(e.provenance?.sourceUpdateTime),
    link: e.health?.connectionStatus === ConnectionStatus.OFFLINE ? 'offline' : 'online',
    // Brought in by a gateway's Cursor-on-Target bridge, as "<gateway>/cot".
    ...(e.provenance?.integrationName.split('/').pop() === 'cot' ? { source: 'TAK' } : {}),
    ...(e.autopilot ? { autopilot: autopilotOf(e) } : {}),
    ...(video?.url ? { video: { url: video.url, live: video.status === StreamStatus.LIVE } } : {}),
    ...(e.telemetry ? { telemetry: telemetryOf(e) } : {}),
    ...(e.problems ? { problems: e.problems.problems.map(problemOf) } : {}),
    ...(e.supplies?.munitions.length
      ? {
          munitions: e.supplies.munitions.map((m) => ({
            id: m.id,
            name: m.name,
            quantity: m.quantity,
            capacity: m.capacity,
            perEngage: m.perEngage,
            rangeM: m.rangeM,
            ...(m.oneWay ? { oneWay: true } : {}),
          })),
        }
      : {}),
    ...(e.supplies?.rearmUntil ? { rearmUntil: fromTime(e.supplies.rearmUntil) } : {}),
    ...(e.taskCatalog?.expendable ? { expendable: true } : {}),
    ...(e.taskCatalog?.weatherLimits?.windMps ? { weatherLimits: { windMs: e.taskCatalog.weatherLimits.windMps, gustMs: e.taskCatalog.weatherLimits.gustMps } } : {}),
    ...(e.taskCatalog?.home ? { home: { lat: e.taskCatalog.home.latDeg, lon: e.taskCatalog.home.lonDeg } } : {}),
    ...(e.powerState?.movingRuntimeS ? { movingRuntimeS: e.powerState.movingRuntimeS } : {}),
    ...(e.powerState?.runtimeS ? { runtimeS: e.powerState.runtimeS } : {}),
    ...identityOf(e),
    ...(Object.keys(decisionsOf(e, FLAG_PATH)).length ? { decisions: decisionsOf(e, FLAG_PATH) } : {}),
  }
}

/** One of the node's problems for an asset, its link problem's time on the app's clock. */
const problemOf = (p: PbProblem): Problem => ({
  id: p.id,
  level: p.level === ProblemLevel.WARNING ? 'warning' : 'caution',
  what: p.what,
  detail: p.detail,
  ...(p.sinceMs ? { since: (Number(p.sinceMs) - epochMs) / 1000 } : {}),
})

export const CONTINGENCY = table<Contingency, ContingencyAction>({
  loiter: ContingencyAction.LOITER,
  return: ContingencyAction.RETURN,
  land: ContingencyAction.LAND,
  route: ContingencyAction.ROUTE,
})

/** The autopilot as the asset's node reports it, with the node's health row for it. */
function autopilotOf(e: Entity): Autopilot {
  const a = e.autopilot!
  const row = e.health?.components.find((c) => c.id === 'autopilot')
  const health = row ? HEALTH.from(row.health, 'healthy') : 'healthy'
  const contingency = (c: ContingencyAction) => (c === ContingencyAction.UNSPECIFIED ? null : CONTINGENCY.from(c, 'return'))
  return {
    connected: a.connected,
    contingency: contingency(a.contingency),
    armed: contingency(a.armed),
    health: health === 'offline' ? 'fail' : health,
    message: row?.message ?? '',
    guarding: a.guarding,
  }
}

// --- Tracks ------------------------------------------------------------------------------------

/**
 * `now` is the simulation time of this publish. It stamps the entity: a track nobody senses has a
 * `lastSeen` that stands still, and updates carrying the same stamp would be refused as stale.
 * `lastSeen` itself travels in `tracked.last_measurement_time`.
 */
export function trackToEntity(t: Track, now: number): Entity {
  return create(EntitySchema, {
    entityId: t.id,
    isLive: true,
    // A track placed by hand has no sensor to lose it: it stays until the operator removes it.
    ...(t.source === 'Operator' ? { noExpiry: true } : { expiryTime: toTime(t.lastSeen + EXPIRY_S) }),
    provenance: { sourceNodeId: SIM_NODE, integrationName: t.source === 'Operator' ? 'operator' : 'sim', sourceUpdateTime: toHlc(now) },
    createdTime: toTime(t.firstSeen),
    ontology: { template: Template.TRACK, platformType: PLATFORM.to(t.platform) },
    aliases: aliasesOf(t.name, t.altIds),
    transponderCodes: transponderToPb(t.transponder),
    indicators: flagsToPb(t.flags),
    symbology: t.sidc ? { milStd2525c: t.sidc } : undefined,
    milView: { disposition: DISPOSITION.to(t.disposition) },
    location: {
      position: { latDeg: t.lat, lonDeg: t.lon, altHaeM: hae(t.lat, t.lon, t.alt) },
      headingDeg: t.heading,
      speedMps: t.speed * KNOT_MS,
    },
    // As of this publish: the sim grows an unseen track's ellipse up to now before sending it.
    locationUncertainty: t.uncertainty ? { positionErrorEllipse: t.uncertainty } : undefined,
    tracked: {
      quality: t.quality,
      sensorHits: t.hits,
      firstSeenTime: toTime(t.firstSeen),
      lastMeasurementTime: toTime(t.lastSeen),
      trackedBy: t.trackedBy,
    },
    targetPriority:
      t.threat || t.highValue || t.threatRangeM || t.threatCeilingM || t.lineOfSight || t.threatAntennaM
        ? { threat: t.threat, highValueTarget: t.highValue, threatRangeM: t.threatRangeM ?? 0, threatCeilingM: t.threatCeilingM ?? 0, threatCeilingRef: t.threatCeilingRef === 'agl' ? PbAltRef.AGL : PbAltRef.UNSPECIFIED, lineOfSight: t.lineOfSight ?? false, threatAntennaM: t.threatAntennaM ?? 0 }
        : undefined,
    media: t.media?.length
      ? {
          items: t.media.map((m) => ({ objectId: m.objectId, contentType: m.contentType, capturedTime: toTime(m.at), caption: m.caption })),
        }
      : undefined,
    correlation:
      t.primaryId || t.decorrelatedFrom
        ? { primaryEntityId: t.primaryId ?? '', decorrelatedFrom: t.decorrelatedFrom ?? '' }
        : undefined,
    overrides: Object.keys(t.decisions).length
      ? {
          overrides: decisionsToPb(t.decisions, DECISION_PATH),
        }
      : undefined,
  })
}

export function entityToTrack(e: Entity): Track {
  const p = e.location?.position
  const ellipse = e.locationUncertainty?.positionErrorEllipse
  const decisions: Track['decisions'] = decisionsOf(e, DECISION_PATH)
  return {
    id: e.entityId,
    name: e.aliases?.name ?? '',
    // Ground truth: which real contact a track is of is something only the simulator knows.
    contactId: '',
    platform: PLATFORM.from(e.ontology?.platformType ?? 0, 'vehicle'),
    disposition: DISPOSITION.from(e.milView?.disposition ?? 0, 'unknown'),
    decisions,
    ...(e.media?.items.length
      ? {
          media: e.media.items.map((m) => ({
            objectId: m.objectId,
            contentType: m.contentType,
            at: fromTime(m.capturedTime),
            caption: m.caption,
          })),
        }
      : {}),
    primaryId: e.correlation?.primaryEntityId || null,
    decorrelatedFrom: e.correlation?.decorrelatedFrom || null,
    threat: e.targetPriority?.threat ?? false,
    highValue: e.targetPriority?.highValueTarget ?? false,
    ...(e.targetPriority?.threatRangeM ? { threatRangeM: e.targetPriority.threatRangeM } : {}),
    ...(e.targetPriority?.threatCeilingM ? { threatCeilingM: e.targetPriority.threatCeilingM } : {}),
    ...(e.targetPriority?.threatCeilingM && e.targetPriority.threatCeilingRef === PbAltRef.AGL ? { threatCeilingRef: 'agl' as const } : {}),
    ...(e.targetPriority?.lineOfSight ? { lineOfSight: true } : {}),
    ...(e.targetPriority?.threatAntennaM ? { threatAntennaM: e.targetPriority.threatAntennaM } : {}),
    lat: p?.latDeg ?? 0,
    lon: p?.lonDeg ?? 0,
    alt: p ? msl(p.latDeg, p.lonDeg, p.altHaeM) : 0,
    heading: e.location?.headingDeg ?? 0,
    speed: (e.location?.speedMps ?? 0) / KNOT_MS,
    firstSeen: fromTime(e.tracked?.firstSeenTime),
    lastSeen: fromTime(e.tracked?.lastMeasurementTime),
    hits: e.tracked?.sensorHits ?? 0,
    quality: e.tracked?.quality ?? 0,
    trackedBy: [...(e.tracked?.trackedBy ?? [])],
    // The ellipse is as of the publish; a reader grows it from then (`uncertaintyAt`).
    ...(ellipse && ellipse.semiMajorM > 0
      ? {
          uncertainty: {
            probability: ellipse.probability || 0.95,
            semiMajorM: ellipse.semiMajorM,
            semiMinorM: ellipse.semiMinorM,
            orientationDeg: ellipse.orientationDeg,
          },
          uncertaintyAt: fromHlc(e.provenance?.sourceUpdateTime),
        }
      : {}),
    // Brought in by a gateway's Lattice adapter, as "<gateway>/lattice".
    ...(e.provenance?.integrationName.split('/').pop() === 'lattice' ? { source: 'Lattice' } : {}),
    // Placed by hand: the node stamps its publisher, "<node>/browser" for an operator's screen (which publishes no
    // other tracks); "operator" is what such a track says of itself before a node has it.
    ...(['operator', 'browser'].includes(e.provenance?.integrationName.split('/').pop() ?? '') ? { source: 'Operator' } : {}),
    ...identityOf(e),
  }
}

// --- Signals -----------------------------------------------------------------------------------

/** A signal as its publisher sends it, as of simulation second `now`. Dropped five minutes unheard. */
export function signalToEntity(s: Signal, now: number): Entity {
  return create(EntitySchema, {
    entityId: s.id,
    isLive: true,
    expiryTime: toTime(s.lastHeard + SIGNAL_DROP_S),
    provenance: { sourceNodeId: SIM_NODE, integrationName: 'sim', sourceUpdateTime: toHlc(now) },
    createdTime: toTime(s.firstHeard),
    ontology: { template: Template.SIGNAL },
    aliases: { name: s.name },
    milView: { disposition: PbDisposition.UNKNOWN },
    ...(s.fixed && s.lat !== undefined && s.lon !== undefined
      ? {
          location: { position: { latDeg: s.lat, lonDeg: s.lon } },
          locationUncertainty: s.uncertainty ? { positionErrorEllipse: s.uncertainty } : undefined,
        }
      : {}),
    // When it was last heard rides in `tracked`, as a track's last measurement does.
    tracked: { firstSeenTime: toTime(s.firstHeard), lastMeasurementTime: toTime(s.lastHeard) },
    signal: {
      frequencyMhz: s.freqMHz,
      rssiDbm: s.rssiDbm,
      fixed: s.fixed,
      trackId: s.trackId ?? '',
      lines: s.lines.map((l) => ({
        assetId: l.assetId,
        origin: { latDeg: l.origin.lat, lonDeg: l.origin.lon },
        bearingDeg: l.bearingDeg,
        sigmaDeg: l.sigmaDeg,
        maxRangeM: l.maxRangeM,
        time: toTime(l.at),
        rssiDbm: l.rssiDbm,
      })),
    },
  })
}

export function entityToSignal(e: Entity): Signal {
  const s = e.signal
  const p = e.location?.position
  const ellipse = e.locationUncertainty?.positionErrorEllipse
  return {
    id: e.entityId,
    name: e.aliases?.name ?? '',
    freqMHz: s?.frequencyMhz ?? 0,
    rssiDbm: s?.rssiDbm ?? 0,
    lines: (s?.lines ?? []).map((l) => ({
      assetId: l.assetId,
      origin: { lat: l.origin?.latDeg ?? 0, lon: l.origin?.lonDeg ?? 0 },
      bearingDeg: l.bearingDeg,
      sigmaDeg: l.sigmaDeg,
      maxRangeM: l.maxRangeM,
      at: fromTime(l.time),
      rssiDbm: l.rssiDbm,
    })),
    firstHeard: fromTime(e.tracked?.firstSeenTime),
    lastHeard: fromTime(e.tracked?.lastMeasurementTime),
    fixed: !!s?.fixed,
    ...(s?.fixed && p ? { lat: p.latDeg, lon: p.lonDeg } : {}),
    ...(s?.fixed && ellipse && ellipse.semiMajorM > 0
      ? {
          uncertainty: { probability: ellipse.probability || 0.95, semiMajorM: ellipse.semiMajorM, semiMinorM: ellipse.semiMinorM, orientationDeg: ellipse.orientationDeg },
          uncertaintyAt: fromHlc(e.provenance?.sourceUpdateTime),
        }
      : {}),
    ...(s?.trackId ? { trackId: s.trackId } : {}),
  }
}

// --- Points ------------------------------------------------------------------------------------

/** The fields an operator overrides on a point: dismissing or taking it back, and the track made from it. */
export const POINT_STATE_PATH = 'point_of_interest.state'
export const POINT_TRACK_PATH = 'point_of_interest.track_id'

const POINT_STATE = table<Point['state'], PointState>({ open: PointState.OPEN, tracked: PointState.TRACKED, dismissed: PointState.DISMISSED })

/** A point as its publisher sends it, as of simulation second `now`: a sensor's lives ten minutes, a mark until dismissed. */
export function pointToEntity(p: Point, now: number): Entity {
  return create(EntitySchema, {
    entityId: p.id,
    isLive: true,
    ...(p.kept ? { noExpiry: true } : { expiryTime: toTime(p.at + POINT_LIFE_S) }),
    provenance: { sourceNodeId: SIM_NODE, integrationName: p.kept ? 'operator' : 'sim', sourceUpdateTime: toHlc(now) },
    createdTime: toTime(p.at),
    ontology: { template: Template.POINT },
    aliases: { name: p.name },
    milView: { disposition: PbDisposition.UNKNOWN },
    location: { position: { latDeg: p.lat, lonDeg: p.lon } },
    locationUncertainty: p.uncertainty ? { positionErrorEllipse: p.uncertainty } : undefined,
    pointOfInterest: { note: p.note, state: POINT_STATE.to(p.state), trackId: p.trackId ?? '', markedBy: p.markedBy, landingSite: p.landingSite ?? false },
  })
}

export function entityToPoint(e: Entity): Point {
  const poi = e.pointOfInterest
  const pos = e.location?.position
  const ellipse = e.locationUncertainty?.positionErrorEllipse
  const decided = e.overrides?.overrides.find((o) => o.fieldPath === POINT_STATE_PATH)
  return {
    id: e.entityId,
    name: e.aliases?.name ?? '',
    lat: pos?.latDeg ?? 0,
    lon: pos?.lonDeg ?? 0,
    ...(ellipse && ellipse.semiMajorM > 0
      ? {
          uncertainty: { probability: ellipse.probability || 0.95, semiMajorM: ellipse.semiMajorM, semiMinorM: ellipse.semiMinorM, orientationDeg: ellipse.orientationDeg },
          uncertaintyAt: fromHlc(e.provenance?.sourceUpdateTime),
        }
      : {}),
    note: poi?.note ?? '',
    state: POINT_STATE.from(poi?.state ?? 0, 'open'),
    ...(poi?.trackId ? { trackId: poi.trackId } : {}),
    markedBy: poi?.markedBy ?? '',
    ...(poi?.landingSite ? { landingSite: true } : {}),
    at: fromTime(e.createdTime),
    kept: e.noExpiry,
    ...(decided ? { decided: { by: deciderOf(decided.provenance), at: fromHlc(decided.provenance?.sourceUpdateTime) } } : {}),
  }
}

// --- Zones -------------------------------------------------------------------------------------

export function zoneToEntity(z: Zone): Entity {
  const ll = (p: { lat: number; lon: number }) => ({ latDeg: p.lat, lonDeg: p.lon })
  return create(EntitySchema, {
    entityId: z.id,
    isLive: true,
    noExpiry: true,
    ontology: { template: Template.GEO },
    aliases: { name: z.name },
    geoShape: {
      shape:
        'polygon' in z.shape
          ? { case: 'polygon', value: { points: z.shape.polygon.map(ll) } }
          : { case: 'circle', value: { center: ll(z.shape.circle.center), radiusM: z.shape.circle.radiusM } },
    },
    geoDetails: {
      zoneKind: ZONE_KIND.to(z.kind),
      vertical:
        z.floor || z.ceiling
          ? {
              floorM: z.floor?.m ?? 0,
              floorRef: z.floor ? ALT_REF.to(z.floor.ref) : PbAltRef.UNSPECIFIED,
              ceilingM: z.ceiling?.m ?? 0,
              ceilingRef: z.ceiling ? ALT_REF.to(z.ceiling.ref) : PbAltRef.UNSPECIFIED,
            }
          : undefined,
      active: (z.active ?? []).map((w) => ({ start: toTime(w.start), end: toTime(w.end) })),
      hostile: z.hostile ?? false,
    },
  })
}

// --- Teams -------------------------------------------------------------------------------------

export function teamToEntity(t: Team): Entity {
  return create(EntitySchema, {
    entityId: t.id,
    isLive: true,
    noExpiry: true,
    ontology: { template: Template.TEAM },
    aliases: { name: t.name },
    team: { memberIds: t.memberIds },
  })
}

export function entityToTeam(e: Entity): Team {
  return { id: e.entityId, name: e.aliases?.name ?? '', memberIds: e.team?.memberIds ?? [] }
}

// --- Rules -------------------------------------------------------------------------------------

export function ruleToEntity(r: Rule): Entity {
  return create(EntitySchema, {
    entityId: r.id,
    isLive: true,
    noExpiry: true,
    ontology: { template: Template.RULE },
    rule: { zoneId: r.zoneId, hostileOnly: r.hostileOnly, airOnly: r.airOnly, enabled: r.enabled, response: PbTaskType.INVESTIGATE, responderId: r.responderId },
  })
}

export function entityToRule(e: Entity): Rule {
  const r = e.rule
  return {
    id: e.entityId,
    zoneId: r?.zoneId ?? '',
    hostileOnly: r?.hostileOnly ?? false,
    airOnly: r?.airOnly ?? false,
    enabled: r?.enabled ?? false,
    responderId: r?.responderId ?? '',
  }
}

/** A zone's floor and ceiling, each only when its reference is set. */
function levelsOf(e: Entity): { floor?: Level; ceiling?: Level } {
  const v = e.geoDetails?.vertical
  if (!v) return {}
  return {
    ...(v.floorRef ? { floor: { m: v.floorM, ref: ALT_REF.from(v.floorRef, 'agl') } } : {}),
    ...(v.ceilingRef ? { ceiling: { m: v.ceilingM, ref: ALT_REF.from(v.ceilingRef, 'msl') } } : {}),
  }
}

export function entityToZone(e: Entity): Zone {
  const ll = (p: { latDeg: number; lonDeg: number } | undefined) => ({ lat: p?.latDeg ?? 0, lon: p?.lonDeg ?? 0 })
  const shape = e.geoShape?.shape
  return {
    id: e.entityId,
    name: e.aliases?.name ?? '',
    kind: ZONE_KIND.from(e.geoDetails?.zoneKind ?? 0, 'watch'),
    ...levelsOf(e),
    ...(e.geoDetails?.active.length ? { active: e.geoDetails.active.map((w) => ({ start: fromTime(w.start), end: fromTime(w.end) })) } : {}),
    ...(e.geoDetails?.hostile ? { hostile: true } : {}),
    shape:
      shape?.case === 'circle'
        ? { circle: { center: ll(shape.value.center), radiusM: shape.value.radiusM } }
        : { polygon: (shape?.case === 'polygon' ? shape.value.points : []).map(ll) },
  }
}

// --- Tasks -------------------------------------------------------------------------------------

/** Our statuses fold Lattice's DONE_NOT_OK and its error code into one word; here they unfold. */
type NotOk = 'failed' | 'rejected' | 'cancelled'
const DONE_NOT_OK: Partial<Record<TaskStatus, TaskErrorCode>> = {
  failed: TaskErrorCode.FAILED,
  rejected: TaskErrorCode.REJECTED,
  cancelled: TaskErrorCode.CANCELLED,
}
const STATUS = table<Exclude<TaskStatus, NotOk>, PbTaskStatus>({
  scheduled: PbTaskStatus.SCHEDULED,
  created: PbTaskStatus.CREATED,
  sent: PbTaskStatus.SENT,
  wilco: PbTaskStatus.WILCO,
  executing: PbTaskStatus.EXECUTING,
  complete: PbTaskStatus.DONE_OK,
  replaced: PbTaskStatus.REPLACED,
})
const ERROR_CODE = table<NotOk, TaskErrorCode>({
  failed: TaskErrorCode.FAILED,
  rejected: TaskErrorCode.REJECTED,
  cancelled: TaskErrorCode.CANCELLED,
})

export function specToProto(spec: TaskSpec): MessageInitShape<typeof TaskSpecSchema>['spec'] {
  const ll = (p: { lat: number; lon: number }) => ({ latDeg: p.lat, lonDeg: p.lon })
  switch (spec.type) {
    case 'moveTo':
      return { case: 'moveTo', value: { point: ll(spec.point) } }
    case 'hold':
      return { case: 'hold', value: {} }
    case 'returnToBase':
      return { case: 'returnToBase', value: {} }
    case 'orbit':
      return { case: 'orbit', value: { center: ll(spec.center), radiusM: spec.radiusM, phaseDeg: spec.phaseDeg ?? 0, lapS: spec.lapS ?? 0 } }
    case 'investigate':
      return { case: 'investigate', value: { trackId: spec.trackId, trackName: spec.trackName } }
    case 'engage':
      return { case: 'engage', value: { trackId: spec.trackId, trackName: spec.trackName, oneWay: !!spec.oneWay } }
    case 'search':
      return { case: 'search', value: { zoneId: spec.zoneId, zoneName: spec.zoneName, lane: spec.lane ?? 0, lanes: spec.lanes ?? 0 } }
    case 'job': {
      const { intent, assetIds, areaId, maxOrders, untilMs, onItsOwn, holdAtEnd } = spec
      return { case: 'job', value: { intent, assetIds, areaId, maxOrders, untilMs: BigInt(Math.round(untilMs)), onItsOwn, holdAtEnd } }
    }
  }
}

export function specFromProto(spec: PbTaskSpec['spec'] | undefined): TaskSpec {
  const ll = (p: { latDeg: number; lonDeg: number } | undefined) => ({ lat: p?.latDeg ?? 0, lon: p?.lonDeg ?? 0 })
  switch (spec?.case) {
    case 'moveTo':
      return { type: 'moveTo', point: ll(spec.value.point) }
    case 'orbit': {
      const { phaseDeg, lapS } = spec.value
      return { type: 'orbit', center: ll(spec.value.center), radiusM: spec.value.radiusM, ...(lapS ? { phaseDeg, lapS } : {}) }
    }
    case 'investigate':
      return { type: 'investigate', trackId: spec.value.trackId, trackName: spec.value.trackName }
    case 'engage':
      return { type: 'engage', trackId: spec.value.trackId, trackName: spec.value.trackName, ...(spec.value.oneWay ? { oneWay: true } : {}) }
    case 'search': {
      const { lane, lanes } = spec.value
      return { type: 'search', zoneId: spec.value.zoneId, zoneName: spec.value.zoneName, ...(lanes > 1 ? { lane, lanes } : {}) }
    }
    case 'returnToBase':
      return { type: 'returnToBase' }
    case 'job': {
      const { intent, assetIds, areaId, maxOrders, untilMs, onItsOwn, holdAtEnd, succession } = spec.value
      return { type: 'job', intent, assetIds, areaId, maxOrders, untilMs: Number(untilMs), onItsOwn, holdAtEnd, ...(succession.length ? { succession } : {}) }
    }
    default:
      return { type: 'hold' }
  }
}

export function taskToProto(t: Task): PbTask {
  const code = DONE_NOT_OK[t.status]
  return create(TaskSchema, {
    taskId: t.id,
    name: t.name,
    assigneeId: t.assetId,
    spec: { spec: specToProto(t.spec) },
    status: code === undefined ? STATUS.to(t.status as Exclude<TaskStatus, NotOk>) : PbTaskStatus.DONE_NOT_OK,
    error: t.error ? { code: ERROR_CODE.to(t.error.code), message: t.error.message } : undefined,
    cancelRequested: t.cancelRequested ?? false,
    note: t.note ?? '',
    progress: { remainingM: t.remainingM ?? undefined, fraction: t.progress, point: t.flightIndex },
    parentTaskId: t.parentId ?? '',
    teamId: t.teamId ?? '',
    plan: t.plan ? planToProto(t.plan) : undefined,
    route: t.flight ? flightToProto(t.flight) : undefined,
    proposal: t.proposal
      ? { id: t.proposal.id, kind: t.proposal.kind, label: t.proposal.label, saving: t.proposal.saving, route: flightToProto(t.proposal.route), cutOff: t.proposal.cutOff ?? false }
      : undefined,
  })
}

export function protoToTask(p: PbTask): Task {
  const error = p.error ? { code: ERROR_CODE.from(p.error.code, 'failed'), message: p.error.message } : undefined
  const status: TaskStatus = p.status === PbTaskStatus.DONE_NOT_OK ? (error?.code ?? 'failed') : STATUS.from(p.status, 'created')
  const task: Task = {
    id: p.taskId,
    name: p.name,
    assetId: p.assigneeId,
    spec: specFromProto(p.spec?.spec),
    status,
    remainingM: p.progress?.remainingM ?? null,
  }
  // Optional fields stay absent rather than present-and-empty, as the simulator leaves them.
  if (error) task.error = error
  if (p.cancelRequested) task.cancelRequested = true
  if (p.note) task.note = p.note
  if (p.progress?.fraction !== undefined) task.progress = p.progress.fraction
  if (p.progress?.point !== undefined) task.flightIndex = p.progress.point
  if (p.deliveryState === DeliveryState.PENDING && p.status === PbTaskStatus.CREATED) task.pending = true
  if (p.parentTaskId) task.parentId = p.parentTaskId
  if (p.teamId) task.teamId = p.teamId
  if (p.startTime) task.startAt = fromTime(p.startTime)
  if (p.completeBefore) task.endAt = fromTime(p.completeBefore)
  if (p.plan) task.plan = planFromProto(p.plan)
  if (p.route?.points.length) task.flight = flightFromProto(p.route)
  if (p.proposal?.route?.points.length) {
    const q = p.proposal
    task.proposal = { id: q.id, kind: q.kind, label: q.label, saving: q.saving, route: flightFromProto(q.route!) }
    if (q.cutOff) task.proposal.cutOff = true
  }
  if (p.history.length) {
    task.history = p.history.map((e): TaskLogEntry => {
      const entry: TaskLogEntry = { kind: LOG_KIND[e.kind] ?? 'status', by: e.by, at: fromHlc(e.time) }
      if (e.kind === TaskLogKind.STATUS) {
        // An entry says only that it ended badly; how (failed, refused, stopped) is the order's own, and only
        // its ending can be that.
        entry.status = e.status === PbTaskStatus.DONE_NOT_OK ? (error?.code ?? 'failed') : STATUS.from(e.status, 'created')
      }
      if (e.detail) entry.detail = e.detail
      if (e.cutOff) entry.cutOff = true
      return entry
    })
    const given = task.history.find((e) => e.kind === 'created' || e.kind === 'held')
    if (given) task.by = given.by
  }
  return task
}

const LOG_KIND: Partial<Record<TaskLogKind, TaskLogEntry['kind']>> = {
  [TaskLogKind.CREATED]: 'created',
  [TaskLogKind.HELD]: 'held',
  [TaskLogKind.DELIVERED]: 'delivered',
  [TaskLogKind.STATUS]: 'status',
  [TaskLogKind.CANCEL_REQUESTED]: 'cancelRequested',
  [TaskLogKind.RESCHEDULED]: 'rescheduled',
  [TaskLogKind.REPORT]: 'report',
  [TaskLogKind.ROUTE]: 'route',
}

// --- Alerts ------------------------------------------------------------------------------------

export function alertToProto(a: Alert): PbAlert {
  return create(AlertSchema, {
    alertId: a.id,
    level: ALERT_LEVEL.to(a.level),
    zoneId: a.zoneId ?? '',
    subjectId: a.subjectId,
    subjectName: a.subject,
    rule: a.rule,
    detail: a.detail,
    raisedTime: toTime(a.raisedAt),
    clearedTime: a.clearedAt === null ? undefined : toTime(a.clearedAt),
    acknowledged: a.acknowledged,
  })
}

export function protoToAlert(p: PbAlert): Alert {
  return {
    id: p.alertId,
    level: ALERT_LEVEL.from(p.level, 'advisory'),
    zoneId: p.zoneId || null,
    subjectId: p.subjectId,
    subject: p.subjectName,
    rule: p.rule,
    detail: p.detail,
    raisedAt: fromTime(p.raisedTime),
    clearedAt: p.clearedTime ? fromTime(p.clearedTime) : null,
    acknowledged: p.acknowledged,
  }
}

// --- Sources -----------------------------------------------------------------------------------

const SOURCE_STATE = table<Exclude<SourceState, 'stale'>, PbSourceState>({
  ok: PbSourceState.OK,
  unreachable: PbSourceState.UNREACHABLE,
  needsKey: PbSourceState.NEEDS_KEY,
  refused: PbSourceState.REFUSED,
  starting: PbSourceState.STARTING,
})
const SOURCE_TIER = table<SourceTier, PbSourceTier>({
  static: PbSourceTier.STATIC,
  cycled: PbSourceTier.CYCLED,
  updated: PbSourceTier.UPDATED,
  event: PbSourceTier.EVENT,
  perishable: PbSourceTier.PERISHABLE,
})
const LAYER_STYLE = table<LayerStyle, PbLayerStyle>({ point: PbLayerStyle.POINT, line: PbLayerStyle.LINE, area: PbLayerStyle.AREA })

/**
 * The edition in force of those a source carries (CRITICAL_DATA_PLAN.md step 2), read without checking: the node
 * checked each signature when it took it. The one no other replaces: a higher revision of the same version and maker,
 * else the later made.
 */
function editionOf(signed: readonly SignedEdition[]): { edition: NonNullable<Source['edition']> } | null {
  const all = signed.flatMap((s) => {
    try {
      const e = fromBinary(EditionSchema, s.edition)
      return [{ version: e.version, revision: e.revision, madeBy: e.madeBy, madeMs: e.madeTime ? timestampMs(e.madeTime) : 0, sheets: e.sheets.length, inputs: e.inputs.length }]
    } catch {
      return []
    }
  })
  const replaces = (a: (typeof all)[0], b: (typeof all)[0]) => (a.version === b.version && a.madeBy === b.madeBy ? a.revision > b.revision : a.madeMs > b.madeMs)
  const current = all.find((e) => !all.some((o) => replaces(o, e)))
  return current ? { edition: current } : null
}

/** An outside source a gateway fetches, as the Layers menu and its inspector read it. */
export function entityToSource(e: Entity): Source {
  const s = e.source
  return {
    id: e.entityId,
    name: s?.name || e.aliases?.name || e.entityId,
    group: s?.group || 'Other',
    shape: s?.shape === SourceShape.REFERENCE ? 'reference' : s?.shape === SourceShape.GRID ? 'grid' : 'live',
    state: SOURCE_STATE.from(s?.state ?? 0, 'starting'),
    error: s?.error ?? '',
    fetchedAt: s?.fetchedTime ? fromTime(s.fetchedTime) : 0,
    everyS: s?.everyS ?? 0,
    itemCount: s?.itemCount ?? 0,
    licence: s?.licence ?? '',
    attribution: s?.attribution ?? '',
    format: s?.format ?? '',
    url: s?.url ?? '',
    keyEnv: s?.keyEnv ?? '',
    onboard: [...(s?.onboard ?? [])],
    onboardOff: s?.onboardOff ?? false,
    fetcher: s?.fetcher ?? '',
    leaseUntil: s?.leaseUntil ? fromTime(s.leaseUntil) : 0,
    fetchRank: s?.fetchRank ?? 0,
    standbySince: s?.standbySince ? fromTime(s.standbySince) : 0,
    tier: s?.tier ? SOURCE_TIER.from(s.tier, 'perishable') : null,
    staleAfterS: s?.staleAfterS ?? 0,
    maxAgeS: s?.maxAgeS ?? 0,
    ...(editionOf(s?.editions ?? []) ?? {}),
    ...(s?.terrain
      ? {
          terrain: {
            squares: s.terrain.tiles.length,
            bytes: Number(s.terrain.bytes),
            spacingDeg: s.terrain.spacingDeg,
            ...(s.terrain.store
              ? {
                  store: {
                    regions: s.terrain.store.regions.map((r) => ({ name: r.name, held: r.held, wanted: r.wanted, bytes: Number(r.bytes) })),
                    otherTiles: s.terrain.store.otherTiles,
                    otherBytes: Number(s.terrain.store.otherBytes),
                  },
                }
              : {}),
          },
        }
      : {}),
    layers: (s?.layers ?? []).map((l) => ({
      key: `${e.entityId}/${l.id}`,
      id: l.id,
      name: l.name,
      style: LAYER_STYLE.from(l.style, 'point'),
      count: l.count,
      parts: l.snapshotParts,
    })),
    ...(s?.weather?.runTime
      ? {
          weather: {
            model: s.weather.model,
            runMs: timestampMs(s.weather.runTime),
            runAt: fromTime(s.weather.runTime),
            steps: [...s.weather.stepHours],
            fields: [...s.weather.fields],
            levels: [...s.weather.levelsHpa],
            tiles: s.weather.tiles.map((t) => ({
              lat0: t.lat0,
              lon0: t.lon0,
              size: t.sizeDeg,
              firstHour: t.firstHour,
              lastHour: t.lastHour,
              objectId: t.objectId,
              bytes: t.bytes,
              overview: t.overview,
            })),
            bytes: Number(s.weather.bytes),
            pending: s.weather.stepsPending,
          },
        }
      : {}),
  }
}

/** One item of a live source. A hazard with an area is drawn as its outline. */
export function entityToFeature(e: Entity): LayerItem {
  const f = e.feature
  const p = e.location?.position
  const h = f?.hazard
  const area = h && h.area.length >= 3 ? h.area.map((q) => [q.latDeg, q.lonDeg] as [number, number]) : null
  return {
    id: e.entityId,
    sourceId: f?.sourceId ?? '',
    layer: `${f?.sourceId ?? ''}/${f?.layerId ?? ''}`,
    name: e.aliases?.name ?? '',
    kind: f?.kind ?? '',
    style: area ? 'area' : 'point',
    coords: area ?? (p ? [[p.latDeg, p.lonDeg]] : []),
    tags: (f?.tags ?? []).map((t) => [t.key, t.value]),
    at: f?.observedTime ? fromTime(f.observedTime) : 0,
    magnitude: f?.magnitude ?? 0,
    ...(h
      ? {
          hazard: {
            kind: h.kind,
            severity: h.severity,
            baseM: h.baseM,
            topM: h.topM,
            from: fromTime(h.validFrom),
            to: fromTime(h.validTo),
            toMs: h.validTo ? timestampMs(h.validTo) : 0,
            movingToDeg: h.movingToDeg,
            speedMps: h.speedMps,
            product: h.product,
            issuer: h.issuer,
          },
        }
      : {}),
  }
}

/** A reference layer's snapshot part, as items. */
export function featureSetToItems(set: FeatureSet): LayerItem[] {
  return set.shapes.map((s) => ({
    id: `${set.sourceId}/${s.id}`,
    sourceId: set.sourceId,
    layer: `${set.sourceId}/${s.layerId}`,
    name: s.name,
    kind: s.kind,
    style: LAYER_STYLE.from(s.style, 'point'),
    coords: decodeCoords(s.coords),
    tags: s.tags.map((t) => [t.key, t.value]),
    at: 0,
    magnitude: 0,
  }))
}

// --- Routes (ROUTE_PLANNING_PLAN step 1.2) ------------------------------------------------------

export function planToProto(p: Plan): MessageInitShape<typeof PlanRequestSchema> {
  return { preset: p.preset, settings: { ...p.settings }, choices: { ...p.choices } }
}

export function planFromProto(p: PbPlanRequest): Plan {
  return { preset: p.preset || 'auto', settings: { ...p.settings }, choices: { ...p.choices } }
}

const pointToProto = (x: FlightPoint) => ({
  at: { latDeg: x.lat, lonDeg: x.lon, altM: x.altM, timeMs: BigInt(x.timeMs) },
  airspeedMps: x.airspeedMps,
  why: x.why,
  fuelLeft: x.fuelLeft ?? 0,
  minSafeAltM: x.minSafeAltM ?? 0,
  exposed: x.exposed ?? false,
  visible: x.visible ?? false,
})

const pointFromProto = (x: PbRoute['points'][number]): FlightPoint => {
  const p: FlightPoint = {
    lat: x.at?.latDeg ?? 0,
    lon: x.at?.lonDeg ?? 0,
    altM: x.at?.altM ?? 0,
    timeMs: Number(x.at?.timeMs ?? 0n),
    airspeedMps: x.airspeedMps,
    why: x.why,
  }
  if (x.fuelLeft) p.fuelLeft = x.fuelLeft
  if (x.minSafeAltM) p.minSafeAltM = x.minSafeAltM
  if (x.exposed) p.exposed = true
  if (x.visible) p.visible = true
  return p
}

const costToProto = (c: FlightCost) => ({ total: c.total, terms: { ...c.terms }, timeS: c.timeS, fuelUsed: c.fuelUsed, reserveAtB: c.reserveAtB, exposedS: c.exposedS, visibleS: c.visibleS, hiddenShare: c.hiddenShare })

const costFromProto = (c: NonNullable<PbRoute['cost']>): FlightCost => ({
  total: c.total,
  terms: { ...c.terms },
  timeS: c.timeS,
  fuelUsed: c.fuelUsed,
  reserveAtB: c.reserveAtB,
  exposedS: c.exposedS,
  visibleS: c.visibleS,
  hiddenShare: c.hiddenShare,
})

export function flightToProto(f: FlightRoute): MessageInitShape<typeof RouteSchema> {
  return {
    preset: f.preset,
    modelSource: f.modelSource,
    points: f.points.map(pointToProto),
    cost: f.cost ? costToProto(f.cost) : undefined,
    binding: (f.binding ?? []).map(bindingToProto),
    options: (f.options ?? []).map(optionToProto),
    note: f.note ?? '',
    forecastRun: f.forecastRun ?? '',
    plannedAt: f.plannedAt !== undefined ? toTime(f.plannedAt) : undefined,
    settingsUsed: { ...(f.settingsUsed ?? {}) },
    stored: (f.stored ?? []).map((r) => ({ kind: r.kind, to: r.to, points: r.points.map(pointToProto), cost: r.cost ? costToProto(r.cost) : undefined, note: r.note ?? '' })),
    authority: f.authority ?? '',
    dataUsed: (f.dataUsed ?? []).map((d) => ({ sourceId: d.sourceId, version: d.version, revision: d.revision, madeBy: d.madeBy })),
  }
}

const bindingToProto = (b: Binding) => ({ setting: b.setting, value: b.value, margin: b.margin, where: b.where })
const bindingFromProto = (b: PbRoute['binding'][number]): Binding => ({ setting: b.setting, value: b.value, margin: b.margin, where: b.where })

const optionToProto = (o: FlightOption) => ({
  label: o.label,
  settings: { ...o.settings },
  cost: o.cost ? costToProto(o.cost) : undefined,
  points: o.points.map(pointToProto),
  note: o.note ?? '',
  binding: (o.binding ?? []).map(bindingToProto),
  authority: o.authority ?? '',
})

function optionFromProto(o: PbRoute['options'][number]): FlightOption {
  const out: FlightOption = { label: o.label, settings: { ...o.settings }, points: o.points.map(pointFromProto) }
  if (o.cost) out.cost = costFromProto(o.cost)
  if (o.note) out.note = o.note
  if (o.binding.length) out.binding = o.binding.map(bindingFromProto)
  if (o.authority) out.authority = o.authority
  return out
}

/** A sweep's answer (step 4.4). */
export function sweepFromProto(s: PbSweep): SweepResult {
  return { routes: s.routes.map(optionFromProto), dominated: s.dominated.map(optionFromProto), points: s.points, failed: s.failed, note: s.note, ms: s.ms }
}

/** For the round trip: a sweep's answer on the wire. */
export const sweepToProto = (s: SweepResult): MessageInitShape<typeof SweepSchema> => ({
  routes: s.routes.map(optionToProto),
  dominated: s.dominated.map(optionToProto),
  points: s.points,
  failed: s.failed,
  note: s.note,
  ms: s.ms,
})

export function flightFromProto(r: PbRoute): FlightRoute {
  const f: FlightRoute = { preset: r.preset, modelSource: r.modelSource, points: r.points.map(pointFromProto) }
  if (r.cost) f.cost = costFromProto(r.cost)
  if (r.binding.length) f.binding = r.binding.map(bindingFromProto)
  if (r.options.length) f.options = r.options.map(optionFromProto)
  if (r.note) f.note = r.note
  if (r.forecastRun) f.forecastRun = r.forecastRun
  if (r.plannedAt) f.plannedAt = fromTime(r.plannedAt)
  if (Object.keys(r.settingsUsed).length) f.settingsUsed = { ...r.settingsUsed }
  if (r.authority) f.authority = r.authority
  if (r.dataUsed.length) f.dataUsed = r.dataUsed.map((d) => ({ sourceId: d.sourceId, version: d.version, revision: d.revision, madeBy: d.madeBy }))
  if (r.stored.length) {
    f.stored = r.stored.map((x) => {
      const out: StoredRoute = { kind: x.kind === 'lost_link' ? 'lost_link' : 'back', to: x.to, points: x.points.map(pointFromProto) }
      if (x.cost) out.cost = costFromProto(x.cost)
      if (x.note) out.note = x.note
      return out
    })
  }
  return f
}

export function routeTableFromProto(t: PbRouteSettings): RouteTable {
  return {
    settings: t.settings.map(
      (s): RouteSetting => ({
        key: s.key,
        group: s.group as RouteSetting['group'],
        unit: s.unit,
        kind: s.kind as RouteSetting['kind'],
        min: s.min,
        max: s.max,
        options: [...s.options],
        none: s.none,
        agent: s.agent as RouteSetting['agent'],
        meaning: s.meaning,
        numbers: { ...s.numberDefaults },
        texts: { ...s.choiceDefaults },
      }),
    ),
    presets: t.presets.map((p) => ({ id: p.id, name: p.name, meaning: p.meaning })),
  }
}

export function presetToEntity(p: SavedPreset): Entity {
  return create(EntitySchema, {
    entityId: p.id,
    isLive: true,
    noExpiry: true,
    ontology: { template: Template.PRESET },
    aliases: { name: p.name },
    routePreset: { name: p.name, base: p.base, settings: { ...p.settings }, choices: { ...p.choices } },
  })
}

/** An asset's `check-` entity as one check per order (ROUTE_PLANNING_PLAN step 3.4). */
/** `ReadyState` by its number on the wire. */
const READY_STATES: ('ok' | 'short' | 'old' | 'bad')[] = ['ok', 'ok', 'short', 'old', 'bad']

export function entityToChecks(e: Entity): OrderCheck[] {
  const r = e.routeCheck
  if (!r) return []
  return r.orders.map((o) => ({
    taskId: o.taskId,
    live: o.live,
    findings: o.findings.map((f) => ({ id: f.id, hard: f.hard, what: f.what, detail: f.detail })),
    note: r.note,
    forecast: r.forecast,
    ready: o.ready.map((l) => ({
      sourceId: l.sourceId,
      name: l.name,
      held: l.held,
      wanted: l.wanted,
      state: READY_STATES[l.state] ?? 'ok',
      critical: l.critical,
      model: l.model,
      madeMs: l.madeTime ? timestampMs(l.madeTime) : 0,
      madeAt: fromTime(l.madeTime),
    })),
  }))
}

export function entityToPreset(e: Entity): SavedPreset {
  const p = e.routePreset
  return { id: e.entityId, name: p?.name ?? e.aliases?.name ?? '', base: p?.base ?? 'range', settings: { ...p?.settings }, choices: { ...p?.choices } }
}
