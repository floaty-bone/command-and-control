import { airData, batteryPack, datalink, electricMotors, gauges, navigation, rotorAttitude } from './readings'
import type { VehicleType } from './types'

/**
 * An electric quadcopter on a 6-cell pack: slow and short-ranged, but it can hover, so it holds as well as
 * orbits, and a hover costs nearly what flying does. Its firmware is `firmware/vehicles/quadcopter`.
 */
export const QUADCOPTER: VehicleType = {
  id: 'quadcopter',
  name: 'Quadcopter',
  kind: 'air',
  firmware: 'quadcopter',
  power: { source: 'battery', enduranceMin: 90, idleDraw: 0.85 },
  cruiseKnots: 40,
  sensor: { name: 'EO/IR turret', halfAngleDeg: 180, rangeM: 1500, error: { rangeSigmaM: 10, rangeShare: 0.015, bearingSigmaDeg: 0.6 } },
  orders: ['moveTo', 'hold', 'orbit', 'investigate', 'search', 'engage', 'returnToBase'],
  orbitRadiusM: 400,
  telemetry: (asset, motion, time) => {
    const g = gauges(asset, time)
    return {
      attitude: rotorAttitude(asset, motion, g),
      readings: [
        ...electricMotors(g, motion.load, { group: 'Motors', count: 4, idlePower: 55, moving: asset.speed > 0 }),
        ...batteryPack(g, asset.battery, motion.load, 6),
        ...navigation(g),
        ...datalink(g),
        ...airData(g, asset.alt),
      ],
    }
  },
}
