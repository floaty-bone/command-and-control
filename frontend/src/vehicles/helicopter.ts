import { airData, batteryPack, datalink, electricRotor, gauges, navigation, rotorAttitude } from './readings'
import type { VehicleType } from './types'

/**
 * An electric single-rotor helicopter on a 12-cell pack: faster and longer-legged than the quadcopter, and
 * like it able to hover. Its job is ISR, with the best optics in the fleet; its payload goes to supporting ground
 * units, and when that isn't needed, to extra batteries, which is the fit it flies here. A governed main rotor
 * and a tail rotor rather than four motors, so its telemetry is rotor speed, not motor power. Its firmware is
 * `firmware/vehicles/helicopter`.
 */
export const HELICOPTER: VehicleType = {
  id: 'helicopter',
  name: 'Helicopter',
  kind: 'air',
  firmware: 'helicopter',
  power: { source: 'battery', enduranceMin: 130, idleDraw: 0.9 },
  cruiseKnots: 70,
  weather: { windMs: 18, gustMs: 24 },
  sensor: { name: 'EO/IR turret', halfAngleDeg: 180, rangeM: 2400, error: { rangeSigmaM: 3, rangeShare: 0.005, bearingSigmaDeg: 0.15 } },
  // An ISR asset hears as well as it sees.
  rf: { name: 'RF receiver', rangeM: 8000, bearingSigmaDeg: 3, bandMHz: [30, 6000] },
  // The air ISR role asks what it sees in the air.
  iff: { rangeM: 10_000, everyS: 5 },
  // No Engage: in its battery fit it carries nothing to fire.
  orders: ['moveTo', 'hold', 'orbit', 'investigate', 'search', 'returnToBase'],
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
