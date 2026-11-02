import { airData, datalink, gauges, navigation, turbojet, wingAttitude } from './readings'
import type { VehicleType } from './types'

/**
 * A turbojet delta wing that takes off and lands vertically: fast and long-ranged, on jet fuel, flying on
 * its wing between take-off and landing, so it can't hold still and circles instead. Its firmware is
 * `firmware/vehicles/delta-vtol`.
 */
export const DELTA_VTOL: VehicleType = {
  id: 'delta-vtol',
  name: 'Delta wing',
  kind: 'air',
  firmware: 'delta-vtol',
  power: { source: 'fuel', enduranceMin: 120, idleDraw: 1 },
  cruiseKnots: 110,
  sensor: { name: 'EO/IR turret', halfAngleDeg: 180, rangeM: 2000, error: { rangeSigmaM: 8, rangeShare: 0.01, bearingSigmaDeg: 0.4 } },
  orders: ['moveTo', 'orbit', 'investigate', 'search', 'engage', 'returnToBase'],
  orbitRadiusM: 800,
  telemetry: (asset, motion, time) => {
    const g = gauges(asset, time)
    return {
      attitude: wingAttitude(asset, motion, g),
      readings: [...turbojet(g, motion.load, asset.battery, 180), ...navigation(g), ...datalink(g), ...airData(g, asset.alt)],
    }
  },
}
