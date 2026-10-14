import { LOW_BATTERY, type Asset, type AssetKind } from './assets'
import { bearingTo, metresBetween } from './geo'

/**
 * Lattice's `sensors[].operationalState`, without the states nothing here can reach: working,
 * working at reduced range, or producing nothing.
 */
export type SensorState = 'operational' | 'degraded' | 'off'

export const SENSOR_STATE_LABEL: Record<SensorState, string> = {
  operational: 'Operational',
  degraded: 'Degraded',
  off: 'Off',
}

/**
 * One sensor and the ground it covers right now: Lattice's `sensors[]` entry with a single field of
 * view. The shape is a wedge of ground `rangeM` out, `halfAngleDeg` either side of `heading`; a
 * half angle of 180 is all the way round.
 */
export interface Sensor {
  id: string
  name: string
  state: SensorState
  /** How far it sees in its current state, in metres; 0 when off. */
  rangeM: number
  halfAngleDeg: number
  heading: number
}

/**
 * What each kind carries. Aircraft look straight down, so their footprint is the disc of ground
 * under them; vehicles carry a forward camera that sees a 90° wedge ahead; vessels a mast radar
 * that sees all round.
 */
const FIT: Record<AssetKind, { name: string; halfAngleDeg: number }> = {
  air: { name: 'EO/IR turret', halfAngleDeg: 180 },
  sea: { name: 'Surface radar', halfAngleDeg: 180 },
  ground: { name: 'Forward camera', halfAngleDeg: 45 },
}

/** What a degraded sensor still reaches, as a share of its full range. */
const DEGRADED_RANGE = 0.6

/**
 * The asset's sensor, worked out from its state. Off once the link has timed out: nothing it sees
 * reaches us, which for the picture is the same as not seeing.
 */
export function sensorOf(asset: Asset): Sensor {
  const { name, halfAngleDeg } = FIT[asset.kind]
  const state: SensorState =
    asset.link === 'offline' ? 'off' : asset.battery < LOW_BATTERY ? 'degraded' : 'operational'
  const rangeM = state === 'off' ? 0 : state === 'degraded' ? asset.sensorRange * DEGRADED_RANGE : asset.sensorRange
  return { id: `${asset.id}-sensor`, name, state, rangeM, halfAngleDeg, heading: asset.heading }
}

/** Whether a point on the ground is inside the asset's field of view. Horizontal distance only. */
export function covers(asset: Asset, lat: number, lon: number): boolean {
  const s = sensorOf(asset)
  if (metresBetween(asset.lat, asset.lon, lat, lon) > s.rangeM) return false
  if (s.halfAngleDeg >= 180) return true
  const off = Math.abs(((bearingTo(asset.lat, asset.lon, lat, lon) - s.heading + 540) % 360) - 180)
  return off <= s.halfAngleDeg
}
