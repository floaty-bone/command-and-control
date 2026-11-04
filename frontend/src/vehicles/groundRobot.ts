import { batteryPack, datalink, electricMotors, gauges, groundAttitude, navigation } from './readings'
import type { VehicleType } from './types'

/**
 * A four-wheeled electric ground robot on a 12-cell pack: slow, but it lasts, and standing still costs
 * little. It carries a forward camera and stops where it is left. Not flown by a flight controller.
 */
export const GROUND_ROBOT: VehicleType = {
  id: 'ground-robot',
  name: 'Ground robot',
  kind: 'ground',
  power: { source: 'battery', enduranceMin: 360, idleDraw: 1 / 3 },
  cruiseKnots: 25,
  weather: { windMs: 20, gustMs: 28 },
  sensor: { name: 'Forward camera', halfAngleDeg: 45, rangeM: 700, error: { rangeSigmaM: 5, rangeShare: 0.08, bearingSigmaDeg: 0.3 } },
  rf: { name: 'RF receiver', rangeM: 5000, bearingSigmaDeg: 5, bandMHz: [30, 6000] },
  orders: ['moveTo', 'hold', 'investigate', 'engage', 'returnToBase'],
  munitions: [{ id: 'rounds', name: 'Rounds', capacity: 200, perEngage: 20, rangeM: 600 }],
  engage: 'once',
  telemetry: (asset, motion, time) => {
    const g = gauges(asset, time)
    return {
      attitude: groundAttitude(motion, g),
      readings: [
        ...electricMotors(g, motion.load, { group: 'Drive', count: 4, idlePower: 0, moving: asset.speed > 0 }),
        ...batteryPack(g, asset.battery, motion.load, 12),
        ...navigation(g),
        ...datalink(g),
      ],
    }
  },
}
