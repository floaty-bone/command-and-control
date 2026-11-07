import { drainRate } from '../data/assets'
import { burnTableOf } from './burn'
import { airData, datalink, gauges, navigation, turbojet, wingAttitude } from './readings'
import type { VehicleType } from './types'

/**
 * A turbojet delta wing that takes off and lands vertically: fast and long-ranged, on jet fuel, flying on
 * its wing between take-off and landing, so it can't hold still and circles instead. It delivers: a 20 kg
 * payload out, home to refuel and reload, and back again on its own. Its firmware is
 * `firmware/vehicles/delta-vtol`.
 */
export const DELTA_VTOL: VehicleType = {
  id: 'delta-vtol',
  name: 'Delta wing',
  kind: 'air',
  firmware: 'delta-vtol',
  power: { source: 'fuel', enduranceMin: 120, idleDraw: 1 },
  cruiseKnots: 110,
  weather: { windMs: 25, gustMs: 32 },
  // It asks what is in the air around it before it goes in to deliver.
  iff: { rangeM: 10_000, everyS: 5 },
  sensor: { name: 'EO/IR turret', halfAngleDeg: 180, rangeM: 2000, error: { rangeSigmaM: 8, rangeShare: 0.01, bearingSigmaDeg: 0.4 } },
  orders: ['moveTo', 'orbit', 'investigate', 'search', 'engage', 'returnToBase'],
  orbitRadiusM: 800,
  // Delivery: a 20 kg payload out, home to refuel and reload, and back, on its own. It still rides on the
  // Engage machinery until a Deliver order replaces it.
  munitions: [{ id: 'payload', name: 'Payload 20 kg', capacity: 1, perEngage: 1, rangeM: 6000 }],
  engage: 'sorties',
  telemetry: (asset, motion, time) => {
    const g = gauges(asset, time)
    // Its tank and its burn as its model gives them, once its node has sent it (ROUTE_PLANNING_PLAN step 2.3).
    const table = burnTableOf(asset.id)
    const capacity = table?.usable ?? 40
    const flow = table ? (drainRate(asset, motion.verticalSpeed, time) / 100) * 3600 * capacity : undefined
    return {
      attitude: wingAttitude(asset, motion, g),
      readings: [...turbojet(g, motion.load, asset.battery, capacity, flow), ...navigation(g), ...datalink(g), ...airData(g, asset.alt)],
    }
  },
}
