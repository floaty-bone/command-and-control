import type { Asset } from '../data/assets'
import { KNOT_MS } from '../data/geo'
import type { Attitude, Reading } from '../data/vehicleTelemetry'
import type { Motion } from './types'

// The systems vehicles are made of, as telemetry: each block reports what that system reports on a
// real vehicle, worked out from the asset's state the way the real quantities follow from each other.
// A vehicle's file puts together the blocks it has, so it reports those and nothing else.

const G = 9.81
const DEG = 180 / Math.PI

/** Gauges for one asset at one moment: its slow drift, and the shape a reading is made in. */
export interface Gauges {
  /** Slow wander of about ±amp, different for each asset and each `k`, as a live gauge's is. */
  drift: (amp: number, k: number) => number
  reading: (group: string, id: string, name: string, value: number, unit: string, min: number, max: number, limits?: Partial<Reading>) => Reading
}

export function gauges(a: Asset, time: number): Gauges {
  const seed = [...a.id].reduce((h, c) => h * 31 + c.charCodeAt(0), 7) % 1000
  return {
    drift: (amp, k) => amp * (0.6 * Math.sin(time * 0.07 * k + seed) + 0.4 * Math.sin(time * 0.31 * k + seed * 1.7)),
    reading: (group, id, name, value, unit, min, max, limits = {}) => ({ group, id, name, value, unit, min, max, primary: false, ...limits }),
  }
}

// --- Attitude ------------------------------------------------------------------------------------

/** A coordinated turn's bank, atan(v·ω/g), within the limits an autopilot keeps to. */
const bankFor = (a: Asset, m: Motion) => Math.max(-35, Math.min(35, Math.atan((a.speed * KNOT_MS * m.turn) / DEG / G) * DEG))

/** A wing: banked into its turns, a couple of degrees nose up in cruise, plus its climb angle. */
export function wingAttitude(a: Asset, m: Motion, g: Gauges, cruisePitch = 2.5): Attitude {
  const v = a.speed * KNOT_MS
  return {
    roll: bankFor(a, m) + g.drift(1.2, 1),
    pitch: cruisePitch + (v > 1 ? Math.atan(m.verticalSpeed / v) * DEG : 0) + g.drift(0.8, 2),
    verticalSpeed: m.verticalSpeed,
  }
}

/** A rotorcraft: it tilts its rotor to move, so it flies nose down, more the faster it goes; level in a hover. */
export function rotorAttitude(a: Asset, m: Motion, g: Gauges, degPerKnot = 0.2): Attitude {
  return {
    roll: bankFor(a, m) + g.drift(0.8, 1),
    pitch: -Math.min(20, a.speed * degPerKnot) + g.drift(0.6, 2),
    verticalSpeed: m.verticalSpeed,
  }
}

/** A ground vehicle: pitched and rolled by the ground under it. */
export const groundAttitude = (m: Motion, g: Gauges): Attitude => ({ roll: g.drift(2, 1), pitch: g.drift(1.5, 2), verticalSpeed: m.verticalSpeed })

// --- Propulsion ----------------------------------------------------------------------------------

/**
 * A small turbojet and its fuel: N1 and EGT are the two an operator watches; oil, vibration, fuel and the
 * generator's electrical bus are the rest. `flowKgH` is what it burns, when its model says.
 */
export function turbojet(g: Gauges, load: number, level: number, fuelCapacityKg: number, flowKgH?: number): Reading[] {
  const r = g.reading
  return [
    r('Engine', 'engine.n1', 'N1', 22 + 70 * load + g.drift(0.6, 3), '%', 0, 110, { cautionAbove: 100, warningAbove: 104, primary: true }),
    r('Engine', 'engine.egt', 'EGT', 420 + 330 * load + g.drift(6, 4), '°C', 0, 900, { cautionAbove: 800, warningAbove: 850, primary: true }),
    r('Engine', 'engine.ff', 'Fuel flow', flowKgH ?? 20 + 140 * load + g.drift(2, 6), 'kg/h', 0, 250),
    r('Engine', 'engine.oil-p', 'Oil press', 30 + 40 * load + g.drift(1, 7), 'psi', 0, 100, { cautionBelow: 25, warningBelow: 15 }),
    r('Engine', 'engine.oil-t', 'Oil temp', 70 + 40 * load + g.drift(1.5, 8), '°C', 0, 160, { cautionAbove: 120, warningAbove: 140 }),
    r('Engine', 'engine.vib', 'Vibration', 0.6 + 0.5 * load + g.drift(0.15, 9), 'ips', 0, 5, { cautionAbove: 2.5, warningAbove: 4 }),
    r('Fuel', 'fuel.qty', 'Quantity', (level / 100) * fuelCapacityKg, 'kg', 0, fuelCapacityKg, { cautionBelow: 0.25 * fuelCapacityKg, warningBelow: 0.15 * fuelCapacityKg }),
    r('Fuel', 'fuel.temp', 'Fuel temp', -5 + g.drift(1, 10), '°C', -50, 60, { cautionBelow: -30 }),
    r('Electrical', 'elec.bus', 'Bus', 28 + g.drift(0.15, 11), 'V', 20, 32, { cautionBelow: 25, warningBelow: 23 }),
    r('Electrical', 'elec.gen', 'Generator', 18 + 10 * load + g.drift(0.8, 12), 'A', 0, 60, { cautionAbove: 50 }),
  ]
}

/**
 * Electric motors under one group ("Motors", "Drive"): their power and the hottest one's temperature are
 * what an operator watches, then each motor's speed, the controllers' temperature and the current.
 * `idlePower` is what holding still costs: a hover's lift, or nothing for a wheel.
 */
export function electricMotors(g: Gauges, load: number, opts: { group: string; count: number; idlePower: number; moving: boolean }): Reading[] {
  const r = g.reading
  // Moving costs more the harder it works, and never less than holding still does (a hover's lift).
  const power = opts.moving ? Math.max(opts.idlePower, 35 + 45 * load) + g.drift(1, 3) : opts.idlePower + (opts.idlePower ? g.drift(1, 3) : 0)
  const motors = Array.from({ length: opts.count }, (_, i) =>
    r(opts.group, `motor.${i + 1}`, `Motor ${i + 1}`, Math.max(0, power + g.drift(1.5, 21 + i)), '%', 0, 100, { cautionAbove: 95 }),
  )
  return [
    r(opts.group, 'motor.power', 'Power', power, '%', 0, 100, { cautionAbove: 95, primary: true }),
    r(opts.group, 'motor.temp', 'Temp', 38 + 35 * Math.max(load, power / 100) + g.drift(1.5, 4), '°C', 0, 130, { cautionAbove: 90, warningAbove: 110, primary: true }),
    ...motors,
    r(opts.group, 'motor.esc', 'ESC temp', 34 + 25 * load + g.drift(1, 5), '°C', 0, 120, { cautionAbove: 85, warningAbove: 100 }),
    r(opts.group, 'motor.current', 'Current', 4 + 40 * Math.max(load, power / 100) + g.drift(1, 6), 'A', 0, 80, { cautionAbove: 65 }),
  ]
}

/**
 * A single main rotor turned by an electric motor, and its tail rotor: rotor speed (held at 100% by the
 * governor) and the motor's temperature are what an operator watches; then the tail, the gearbox, the
 * controller and the current.
 */
export function electricRotor(g: Gauges, load: number): Reading[] {
  const r = g.reading
  return [
    r('Rotor', 'rotor.nr', 'Rotor', 100 + g.drift(0.4, 3), '%', 80, 115, { cautionBelow: 97, warningBelow: 93, cautionAbove: 104, warningAbove: 107, primary: true }),
    r('Rotor', 'rotor.motor-t', 'Motor temp', 45 + 30 * load + g.drift(1.5, 4), '°C', 0, 130, { cautionAbove: 90, warningAbove: 110, primary: true }),
    r('Rotor', 'rotor.tail', 'Tail rotor', 100 + g.drift(0.6, 5), '%', 80, 115, { cautionBelow: 95, warningBelow: 90 }),
    r('Rotor', 'rotor.gearbox', 'Gearbox temp', 40 + 20 * load + g.drift(1, 6), '°C', 0, 120, { cautionAbove: 90, warningAbove: 105 }),
    r('Rotor', 'rotor.esc', 'ESC temp', 36 + 25 * load + g.drift(1, 7), '°C', 0, 120, { cautionAbove: 85, warningAbove: 100 }),
    r('Rotor', 'rotor.current', 'Current', 30 + 50 * load + g.drift(2, 8), 'A', 0, 150, { cautionAbove: 120 }),
  ]
}

/** A lithium pack of `cells` in series: 4.2 V a cell full, 3.3 V empty, sagging under load. */
export function batteryPack(g: Gauges, level: number, load: number, cells: number): Reading[] {
  const r = g.reading
  const cell = 3.3 + 0.9 * (level / 100) - 0.08 * load + g.drift(0.005, 13)
  return [
    r('Battery', 'batt.voltage', 'Voltage', cell * cells, 'V', 3.0 * cells, 4.2 * cells, { cautionBelow: 3.5 * cells, warningBelow: 3.4 * cells }),
    r('Battery', 'batt.cell', 'Lowest cell', cell - 0.01 + g.drift(0.004, 7), 'V', 3.0, 4.2, { cautionBelow: 3.5, warningBelow: 3.4 }),
    r('Battery', 'batt.temp', 'Pack temp', 26 + 14 * load + g.drift(0.8, 8), '°C', -10, 80, { cautionAbove: 55, warningAbove: 65 }),
  ]
}

// --- What every vehicle has ----------------------------------------------------------------------

/** Its satellite fix. */
export const navigation = (g: Gauges): Reading[] => [
  g.reading('Navigation', 'nav.sats', 'Satellites', Math.round(14 + g.drift(2, 14)), '', 0, 24, { cautionBelow: 6, warningBelow: 4 }),
  g.reading('Navigation', 'nav.hdop', 'HDOP', 0.8 + Math.abs(g.drift(0.2, 15)), '', 0, 5, { cautionAbove: 2, warningAbove: 4 }),
]

/** Its radio link to the ground. */
export const datalink = (g: Gauges): Reading[] => [
  g.reading('Datalink', 'link.rssi', 'RSSI', -62 + g.drift(4, 16), 'dBm', -110, -30, { cautionBelow: -85, warningBelow: -95 }),
  g.reading('Datalink', 'link.snr', 'SNR', 24 + g.drift(3, 17), 'dB', 0, 40, { cautionBelow: 10, warningBelow: 5 }),
  g.reading('Datalink', 'link.latency', 'Latency', 45 + Math.abs(g.drift(15, 18)), 'ms', 0, 500, { cautionAbove: 250, warningAbove: 400 }),
]

/** The day's temperature off the standard where it is, K: what its OAT reads, and what it burns in. */
export const oatDeviation = (g: Gauges) => g.drift(1, 19)

/** The air it flies in: the standard atmosphere's lapse rate, give or take the day, and the wind. */
export const airData = (g: Gauges, altM: number): Reading[] => [
  g.reading('Air data', 'air.oat', 'OAT', 15 - 6.5 * (altM / 1000) + oatDeviation(g), '°C', -60, 50, { cautionBelow: -40 }),
  g.reading('Air data', 'air.wind', 'Wind', 12 + g.drift(3, 20), 'kn', 0, 60, { cautionAbove: 35 }),
]
