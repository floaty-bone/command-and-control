import type { Asset, AssetKind } from '../data/assets'
import type { VehicleTelemetry } from '../data/vehicleTelemetry'
import { DELTA_VTOL } from './deltaVtol'
import { GROUND_ROBOT } from './groundRobot'
import { HELICOPTER } from './helicopter'
import { QUADCOPTER } from './quadcopter'
import type { VehicleType, VehicleTypeId } from './types'

export type { Motion, VehicleType, VehicleTypeId } from './types'

/** Every vehicle type there is. A new one is a file of its own, added here. */
export const VEHICLES: Record<VehicleTypeId, VehicleType> = {
  'delta-vtol': DELTA_VTOL,
  quadcopter: QUADCOPTER,
  helicopter: HELICOPTER,
  'ground-robot': GROUND_ROBOT,
}

export const isVehicleTypeId = (id: string): id is VehicleTypeId => id in VEHICLES

/**
 * For an asset whose type isn't one of ours (from outside, or from a newer node): what its domain alone
 * says, named after the domain. Nothing is simulated or ordered with these; they only answer questions.
 */
const BY_DOMAIN: Record<AssetKind, VehicleType> = {
  air: { ...DELTA_VTOL, name: 'Air', firmware: undefined, munitions: undefined, engage: undefined },
  ground: { ...GROUND_ROBOT, name: 'Ground', munitions: undefined, engage: undefined, rf: undefined },
  sea: { ...GROUND_ROBOT, name: 'Sea', kind: 'sea', sensor: { name: 'Surface radar', halfAngleDeg: 180, rangeM: 3000, error: { rangeSigmaM: 5, rangeShare: 0, bearingSigmaDeg: 1.5 } }, orders: ['moveTo', 'hold', 'returnToBase'], munitions: undefined, engage: undefined, rf: undefined },
}

/** The asset's vehicle type: its own, or its domain's when it has none we know. */
export const vehicleOf = (a: Asset): VehicleType => (a.type && VEHICLES[a.type]) || BY_DOMAIN[a.kind]

/** The previous report's heading and altitude, for the turn and climb its attitude is worked out from. */
export interface Previous {
  heading: number
  alt: number
  time: number
}

/**
 * A simulated asset's telemetry: how it is moving, from its last two reports, handed to its type's model,
 * which reports the systems that type has and nothing else.
 */
export function simulateTelemetry(a: Asset, prev: Previous | undefined, time: number): VehicleTelemetry {
  const vehicle = vehicleOf(a)
  const dt = prev ? Math.max(0.1, time - prev.time) : 1
  return vehicle.telemetry(
    a,
    {
      turn: prev ? (((a.heading - prev.heading + 540) % 360) - 180) / dt : 0,
      verticalSpeed: prev ? (a.alt - prev.alt) / dt : 0,
      load: Math.min(1.2, a.speed / vehicle.cruiseKnots),
    },
    time,
  )
}
