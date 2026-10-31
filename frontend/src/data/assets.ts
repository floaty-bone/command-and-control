import type { Disposition } from './disposition'
import { advance, KNOT_MS } from './geo'
import type { VehicleTelemetry } from './vehicleTelemetry'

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
  /** The flight controller under it, when its node flies it through one (HARDWARE_PLAN.md). The node writes it. */
  autopilot?: Autopilot
  /** Live video from its camera, when it streams one (`sensors[].video`). */
  video?: Video
  /** Its attitude and gauges, when it reports them (`telemetry`): shown on request, read by nothing else. */
  telemetry?: VehicleTelemetry
}

/** Where a browser plays an asset's camera, and whether there is anything to see. */
export interface Video {
  /** A WHEP endpoint on the media server. */
  url: string
  live: boolean
}

/** What a flight controller does on its own when its node goes quiet. */
export type Contingency = 'loiter' | 'return' | 'land'

export const CONTINGENCIES: Contingency[] = ['loiter', 'return', 'land']
/** As an operator chooses it: what to do if the link is lost. */
export const CONTINGENCY_LABEL: Record<Contingency, string> = { loiter: 'Loiter', return: 'Return home', land: 'Land' }
/** As the asset is doing it. */
export const CONTINGENCY_ACTIVITY: Record<Contingency, string> = { loiter: 'Loitering', return: 'Returning home', land: 'Landing' }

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
}

// Cluster near Imlil, in the High Atlas south of Marrakech — all within ~1 km of each other.
// Ground altitudes match the terrain there (~3000-3950 m on the slopes of the Toubkal massif);
// the map re-samples them from the elevation data as the vehicles move, so these are a starting
// point rather than the source of truth.
export const INITIAL_ASSETS: Asset[] = [
  { id: 'a1', callsign: 'ALPHA-1', kind: 'air', disposition: 'friendly', status: 'active', lat: 31.0509, lon: -7.9123, alt: 5800, heading: 70, speed: 90, battery: 82, power: 'fuel', sensorRange: 2000, lastHeard: 0, link: 'online' },
  { id: 'a2', callsign: 'BRAVO-2', kind: 'air', disposition: 'friendly', status: 'active', lat: 31.0536, lon: -7.9018, alt: 5300, heading: 200, speed: 110, battery: 64, power: 'battery', sensorRange: 1800, lastHeard: 0, link: 'online' },
  { id: 'g3', callsign: 'CHARLIE-3', kind: 'ground', disposition: 'friendly', status: 'active', lat: 31.0599, lon: -7.9070, alt: 3597, heading: 130, speed: 14, battery: 91, power: 'battery', sensorRange: 800, lastHeard: 0, link: 'online' },
  { id: 'g4', callsign: 'DELTA-4', kind: 'ground', disposition: 'friendly', status: 'idle', lat: 31.0563, lon: -7.9196, alt: 3939, heading: 0, speed: 0, battery: 76, power: 'battery', sensorRange: 500, lastHeard: 0, link: 'online' },
  { id: 'g5', callsign: 'ECHO-5', kind: 'ground', disposition: 'friendly', status: 'alert', lat: 31.0464, lon: -7.9228, alt: 3095, heading: 310, speed: 9, battery: 23, power: 'battery', sensorRange: 600, lastHeard: 0, link: 'online' },
  { id: 'g6', callsign: 'FOXTROT-6', kind: 'ground', disposition: 'friendly', status: 'active', lat: 31.0419, lon: -7.9091, alt: 3062, heading: 250, speed: 28, battery: 58, power: 'battery', sensorRange: 700, lastHeard: 0, link: 'online' },
]

export const KIND_LABEL: Record<AssetKind, string> = { air: 'Air', sea: 'Sea', ground: 'Ground' }

/** What an asset is, in a word or two: its kind, or "TAK user" for one from outside. */
export const kindLabel = (a: Asset) => (a.source ? `${a.source} user` : KIND_LABEL[a.kind])
export const STATUS_LABEL: Record<AssetStatus, string> = { active: 'Active', idle: 'Idle', alert: 'Alert' }

/**
 * Below this battery an asset keeps what's left for getting home: it accepts only Return to base,
 * and sheds its sensor to reduced range. One line, so the refusal, the alert and the sensor agree.
 */
export const LOW_BATTERY = 25

/** Speed to get a standing asset moving when it is given somewhere to be. */
export const CRUISE_KNOTS: Record<AssetKind, number> = { air: 100, sea: 20, ground: 25 }

/**
 * Battery used per second, as a percentage, while moving: demo-scale, so a full aircraft battery
 * lasts 90 minutes and a ground vehicle's six hours. Quick enough to watch, slow enough that a
 * session doesn't empty the fleet.
 */
const DRAIN_PCT_PER_S: Record<AssetKind, number> = { air: 100 / (90 * 60), sea: 100 / (240 * 60), ground: 100 / (360 * 60) }

/** A vehicle standing still draws a third of what it does moving. */
const STILL_DRAIN = 1 / 3

/** Percent per second the asset is using right now. */
export const drainRate = (a: Asset) => DRAIN_PCT_PER_S[a.kind] * (a.speed === 0 ? STILL_DRAIN : 1)

/** Seconds of battery left at the rate it's using now (Lattice's `remainingRuntimeS`). */
export const runtimeS = (a: Asset) => a.battery / drainRate(a)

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
export function stepAssets(assets: Asset[], dt: number, time: number): Asset[] {
  return assets.map((a) => {
    if (isSilent(a.id, time)) {
      const link: Link = time - a.lastHeard > LINK_TIMEOUT_S ? 'offline' : 'online'
      return a.link === link ? a : { ...a, link }
    }
    // An update arrived: it is online again from this tick, whatever it was before.
    const heard = { lastHeard: time, link: 'online' as const }
    const battery = Math.max(0, a.battery - drainRate(a) * dt)
    return a.speed === 0
      ? { ...a, ...heard, battery }
      : { ...a, ...heard, battery, ...advance(a.lat, a.lon, a.heading, a.speed * KNOT_MS * dt) }
  })
}
