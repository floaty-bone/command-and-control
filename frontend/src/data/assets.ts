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
  battery: number // percent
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

/** Advance every moving asset along its heading by dt seconds. */
export function stepAssets(assets: Asset[], dt: number): Asset[] {
  return assets.map((a) =>
    a.speed === 0 ? a : { ...a, ...advance(a.lat, a.lon, a.heading, a.speed * KNOT_MS * dt) },
  )
}
