import { airData, batteryPack, datalink, electricRotor, gauges, navigation, rotorAttitude } from './readings'
import type { VehicleType } from './types'

/**
 * An electric single-rotor helicopter on a 12-cell pack: faster and longer-legged than the quadcopter, and
 * like it able to hover. A governed main rotor and a tail rotor rather than four motors, so its telemetry
 * is rotor speed, not motor power. Its firmware is `firmware/vehicles/helicopter`.
 */
export const HELICOPTER: VehicleType = {
  id: 'helicopter',
  name: 'Helicopter',
  kind: 'air',
  firmware: 'helicopter',
  power: { source: 'battery', enduranceMin: 90, idleDraw: 0.9 },
  cruiseKnots: 70,
  sensor: { name: 'EO/IR turret', halfAngleDeg: 180, rangeM: 1800 },
  orders: ['moveTo', 'hold', 'orbit', 'investigate', 'search', 'engage', 'returnToBase'],
  orbitRadiusM: 600,
  telemetry: (asset, motion, time) => {
    const g = gauges(asset, time)
    // The rotor works hard just to hover: its load never falls far below that.
    const load = Math.max(0.6, motion.load)
    return {
      attitude: rotorAttitude(asset, motion, g, 0.12),
      readings: [...electricRotor(g, load), ...batteryPack(g, asset.battery, load, 12), ...navigation(g), ...datalink(g), ...airData(g, asset.alt)],
    }
  },
}
