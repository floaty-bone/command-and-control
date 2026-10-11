import type { Disposition } from './disposition'
import { advance, KNOT_MS } from './geo'

export type AssetKind = 'air' | 'sea' | 'ground'
export type AssetStatus = 'active' | 'idle' | 'alert'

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
  battery: number // percent, falling as it's used
  sensorRange: number // metres, sensor pickup radius
  /** Where an untasked aircraft circles: set the tick it runs out of orders, since it can't stop in the air. */
  anchor?: { lat: number; lon: number }
}

// Cluster near Imlil, in the High Atlas south of Marrakech — all within ~1 km of each other.
// Ground altitudes match the terrain there (~3000-3950 m on the slopes of the Toubkal massif);
// the map re-samples them from the elevation data as the vehicles move, so these are a starting
// point rather than the source of truth.
export const INITIAL_ASSETS: Asset[] = [
  { id: 'a1', callsign: 'ALPHA-1', kind: 'air', disposition: 'friendly', status: 'active', lat: 31.0509, lon: -7.9123, alt: 5800, heading: 70, speed: 90, battery: 82, sensorRange: 2000 },
  { id: 'a2', callsign: 'BRAVO-2', kind: 'air', disposition: 'friendly', status: 'active', lat: 31.0536, lon: -7.9018, alt: 5300, heading: 200, speed: 110, battery: 64, sensorRange: 1800 },
  { id: 'g3', callsign: 'CHARLIE-3', kind: 'ground', disposition: 'friendly', status: 'active', lat: 31.0599, lon: -7.9070, alt: 3597, heading: 130, speed: 14, battery: 91, sensorRange: 800 },
  { id: 'g4', callsign: 'DELTA-4', kind: 'ground', disposition: 'friendly', status: 'idle', lat: 31.0563, lon: -7.9196, alt: 3939, heading: 0, speed: 0, battery: 76, sensorRange: 500 },
  { id: 'g5', callsign: 'ECHO-5', kind: 'ground', disposition: 'friendly', status: 'alert', lat: 31.0464, lon: -7.9228, alt: 3095, heading: 310, speed: 9, battery: 23, sensorRange: 600 },
  { id: 'g6', callsign: 'FOXTROT-6', kind: 'ground', disposition: 'friendly', status: 'active', lat: 31.0419, lon: -7.9091, alt: 3062, heading: 250, speed: 28, battery: 58, sensorRange: 700 },
]

export const KIND_LABEL: Record<AssetKind, string> = { air: 'Air', sea: 'Sea', ground: 'Ground' }
export const STATUS_LABEL: Record<AssetStatus, string> = { active: 'Active', idle: 'Idle', alert: 'Alert' }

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

/** Advance every moving asset along its heading by dt seconds, and draw down its battery. */
export function stepAssets(assets: Asset[], dt: number): Asset[] {
  return assets.map((a) => {
    const battery = Math.max(0, a.battery - drainRate(a) * dt)
    return a.speed === 0 ? { ...a, battery } : { ...a, battery, ...advance(a.lat, a.lon, a.heading, a.speed * KNOT_MS * dt) }
  })
}
