import type { AltId, FlagDecision, Flags, Transponder } from './identity'
import type { Decided } from './tracks'
import type { Problem } from './attention'
import type { Munition } from './supplies'
import type { Disposition } from './disposition'
import { advance, KNOT_MS } from './geo'
import type { VehicleTelemetry } from './vehicleTelemetry'
import { vehicleOf, type VehicleTypeId } from '../vehicles'
import { burnTableOf, lookup } from '../vehicles/burn'
import { gauges, oatDeviation } from '../vehicles/readings'

export type AssetKind = 'air' | 'sea' | 'ground'
export type AssetStatus = 'active' | 'idle' | 'alert'

/** What it runs on (Lattice's `powerState` type): a battery's charge or a tank of fuel. */
export type PowerSource = 'battery' | 'fuel'

/** As a row is labelled: "Battery 82%", "Fuel 64%". */
export const POWER_LABEL: Record<PowerSource, string> = { battery: 'Battery', fuel: 'Fuel' }

/** Lattice's `health.connectionStatus`: whether the platform is still hearing from the asset. */
export type Link = 'online' | 'offline'

export interface Asset {
  id: string
  callsign: string
  /** What vehicle it is (`vehicles/`), which says everything particular to it; none for one from outside. */
  type?: VehicleTypeId
  /** Its domain, which decides how it moves and is drawn. */
  kind: AssetKind
  /** Always friendly today: an asset is ours by definition. Kept on the asset so the map colours it
   * the same way it colours tracks. */
  disposition: Disposition
  status: AssetStatus
  lat: number
  lon: number
  alt: number // metres, above the ellipsoid
  heading: number // degrees clockwise from north
  speed: number // knots
  battery: number // percent of charge or of fuel, as `power` says, falling as it's used
  power: PowerSource
  sensorRange: number // metres, sensor pickup radius
  /**
   * Simulation seconds when an update was last received. Everything else on the asset is as of this
   * moment, not as of now: while it is quiet its position, battery and heading are last-known.
   */
  lastHeard: number
  /** Derived from `lastHeard` each tick, and kept here so anything reading an asset can see it. */
  link: Link
  /** Where an untasked aircraft circles: set the tick it runs out of orders, since it can't stop in the air. */
  anchor?: { lat: number; lon: number }
  /**
   * Where it came from when it isn't ours to run, such as "TAK" for a TAK user a gateway brings in.
   * It tells us only where it is: it takes no orders, and has no battery or sensor we know of.
   */
  source?: string
  /** The node it is published from, its home: where its orders go and whose agent may serve it. */
  node?: string
  /** The flight controller under it, when its node flies it through one (HARDWARE_PLAN.md). The node writes it. */
  autopilot?: Autopilot
  /** Live video from its camera, when it streams one (`sensors[].video`). */
  video?: Video
  /** Its attitude and gauges, when it reports them (`telemetry`): shown on request, read by nothing else. */
  telemetry?: VehicleTelemetry
  /** What is wrong with it, as the node works it out (`problems`); none when healthy. */
  problems?: Problem[]
  /** What it carries to fire (`supplies`), in the order it fires them; absent for one that carries nothing. */
  munitions?: Munition[]
  /** Simulation seconds it is being turned round at home until: refuelled or recharged and rearmed. */
  rearmUntil?: number
  /** Cheap enough to send first where there is risk (`taskCatalog.expendable`). */
  expendable?: boolean
  /** The most wind and gust it flies in, m/s, as its catalog says, tightened by an operator's override. */
  weatherLimits?: { windMs: number; gustMs: number }
  /** Spent on a one-way attack: gone from the picture after its last report. */
  expended?: boolean
  /** Where Return to base takes it (`taskCatalog.home`), for one that says. */
  home?: { lat: number; lon: number }
  /** How long it lasts at cruise, as it says (`powerState.movingRuntimeS`); worked out from its type when it doesn't. */
  movingRuntimeS?: number
  /** How long it lasts doing what it is doing, as it says (`powerState.runtimeS`); worked out when it doesn't. */
  runtimeS?: number
  /** Its own transponder codes (`transponderCodes`), for one fitted with one. */
  transponder?: Transponder
  /** Every other name it goes by (`aliases.alternateIds`). */
  altIds?: AltId[]
  /** Its flags (`indicators`): simulated, exercise, emergency, starred. */
  flags?: Flags
  /** Its NATO symbol id as its publisher gives it (`symbology`), when it gives one: wins over the derived one. */
  sidc?: string
  /** Who set each flag an operator sets, and when (the record of each override). */
  decisions?: Partial<Record<FlagDecision, Decided>>
}

/** Where a browser plays an asset's camera, and whether there is anything to see. */
export interface Video {
  /** A WHEP endpoint on the media server. */
  url: string
  live: boolean
}

/** What a flight controller does on its own when its node goes quiet. */
export type Contingency = 'loiter' | 'return' | 'land' | 'route'

export const CONTINGENCIES: Contingency[] = ['loiter', 'return', 'land']
/** As an operator chooses it: what to do if the link is lost. */
export const CONTINGENCY_LABEL: Record<Contingency, string> = { loiter: 'Loiter', return: 'Return home', land: 'Land', route: 'Fly its route alone' }
/** As the asset is doing it. */
export const CONTINGENCY_ACTIVITY: Record<Contingency, string> = { loiter: 'Loitering', return: 'Returning home', land: 'Landing', route: 'Flying its route alone' }

export interface Autopilot {
  /** The asset's node is hearing its flight controller. */
  connected: boolean
  /** The contingency being flown, if one is: until an operator resumes, it takes no orders. */
  contingency: Contingency | null
  /** The one it will fly if its node goes quiet. */
  armed: Contingency | null
  /** The node's verdict on it, as a health row. */
  health: 'healthy' | 'warn' | 'fail'
  message: string
  /** What its flight controller guards on its own: "route, fences, terrain, fuel to site"; empty for nothing. */
  guarding: string
}

/** What an asset is, in a word or two: its vehicle ("Quadcopter"), or "TAK user" for one from outside. */
export const kindLabel = (a: Asset) => (a.source ? `${a.source} user` : vehicleOf(a).name)
export const STATUS_LABEL: Record<AssetStatus, string> = { active: 'Active', idle: 'Idle', alert: 'Alert' }

/**
 * Below this battery an asset keeps what's left for getting home: it accepts only Return to base,
 * and sheds its sensor to reduced range. One line, so the refusal, the alert and the sensor agree.
 */
export const LOW_BATTERY = 25

/**
 * Whether flying draws the battery or tank down. Off for now (2026-11-09), for testing long routes, with the node's
 * `fuel_limits` setting off: on again with it.
 */
export const FUEL_LIMITS = false

/** Stores it still carries, as the node counts them: its payload, one at most, a one-way attack not. */
const storesOf = (a: Asset) => Math.min(1, (a.munitions ?? []).filter((m) => !m.oneWay).reduce((n, m) => n + m.quantity, 0))

/**
 * Percent of its charge or fuel per second the asset is using right now. An airframe whose model its node has sent
 * (`vehicles/burn.ts`) burns by it: at its height, speed and `vsMps` climb, in the day's air as its gauges report it
 * at `time`. Otherwise its endurance at cruise, less when standing still by as much as its type says (a hover costs
 * nearly as much as flight).
 */
export function drainRate(a: Asset, vsMps = 0, time?: number): number {
  const table = burnTableOf(a.id)
  if (table) {
    const tempDevK = time === undefined ? 0 : oatDeviation(gauges(a, time))
    const flying = { altM: a.alt, tempDevK, airspeedMps: a.speed * KNOT_MS, vsMps }
    return (lookup(table, a.battery / 100, table.stores.length > 1 ? storesOf(a) : 0, flying) * 100) / 3600
  }
  const { enduranceMin, idleDraw } = vehicleOf(a).power
  return (100 / (enduranceMin * 60)) * (a.speed === 0 ? idleDraw : 1)
}

/** Seconds of battery left at the rate it's using now (Lattice's `remainingRuntimeS`), as it says when it does. */
export const runtimeS = (a: Asset) => a.runtimeS ?? a.battery / drainRate(a)

/** Seconds it lasts going somewhere at cruise, level where it is, whatever it is doing now: what its reach is judged on. */
export function movingRuntimeS(a: Asset): number {
  if (a.movingRuntimeS !== undefined) return a.movingRuntimeS
  if (burnTableOf(a.id)) return a.battery / drainRate({ ...a, speed: vehicleOf(a).cruiseKnots })
  return (a.battery / 100) * vehicleOf(a).power.enduranceMin * 60
}

/**
 * How far it can go on what it has left at cruise, and where home is; null for one that doesn't say (from
 * outside). The node judges orders by the same (`capable::reach`).
 */
export function reachOf(a: Asset): { metres: number; home: { lat: number; lon: number } } | null {
  if (a.source || !a.home) return null
  return { metres: movingRuntimeS(a) * vehicleOf(a).cruiseKnots * KNOT_MS, home: a.home }
}

/** "1 h 08 min", "42 min": how an operator says how long is left. */
export function formatRuntime(seconds: number): string {
  const minutes = Math.max(0, Math.round(seconds / 60))
  return minutes >= 60 ? `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')} min` : `${minutes} min`
}

/**
 * Silence this long and the asset is offline — Lattice's one-minute connection timeout. It is a
 * timeout rather than a flag because that is what a ground station actually knows: not that the
 * link is down, only that nothing has arrived for a while.
 */
export const LINK_TIMEOUT_S = 60

/**
 * Silence this long and the asset is quiet: its figures are shown as last-known and its sensor
 * coverage is no longer drawn, well before the formal timeout above. Two seconds is a couple of
 * missed updates, past any jitter in a link that is still up.
 */
export const QUIET_S = 2

/**
 * Scripted radio silence in the demo: FOXTROT-6 goes quiet 90 seconds in, for two minutes — long
 * enough to time out, be read as offline, and come back by itself while the operator watches. It is
 * still driving at 90 s (its opening order runs to about two minutes), so the position freezing
 * where it was last heard is visible on the map rather than inferred from the panel.
 */
const DROPOUTS: { assetId: string; fromS: number; toS: number }[] = [{ assetId: 'g6', fromS: 90, toS: 210 }]

/** Whether the asset is sending nothing at this moment in the demo. */
export const isSilent = (assetId: string, time: number) =>
  DROPOUTS.some((d) => d.assetId === assetId && time >= d.fromS && time < d.toS)

export const isOffline = (a: Asset) => a.link === 'offline'

/** How many of the fleet's links are down, for the top bar (Lattice's P2 data-link indicator). */
export const linksDown = (assets: Asset[]) => assets.filter(isOffline).length

/**
 * Advance every moving asset along its heading by dt seconds, and draw down its battery.
 *
 * An asset that is sending nothing is left exactly as it was: the operator is looking at the last
 * report, so it must not drift or drain on screen. Only its link state moves, once the silence
 * passes the timeout.
 */
export function stepAssets(assets: Asset[], dt: number, time: number, altBefore?: Map<string, number>): Asset[] {
  return assets.map((a) => {
    if (isSilent(a.id, time)) {
      const link: Link = time - a.lastHeard > LINK_TIMEOUT_S ? 'offline' : 'online'
      return a.link === link ? a : { ...a, link }
    }
    // An update arrived: it is online again from this tick, whatever it was before.
    const heard = { lastHeard: time, link: 'online' as const }
    const before = altBefore?.get(a.id)
    const vs = before !== undefined && dt > 0 ? (a.alt - before) / dt : 0
    const battery = FUEL_LIMITS ? Math.max(0, a.battery - drainRate(a, vs, time) * dt) : a.battery
    return a.speed === 0
      ? { ...a, ...heard, battery }
      : { ...a, ...heard, battery, ...advance(a.lat, a.lon, a.heading, a.speed * KNOT_MS * dt) }
  })
}
