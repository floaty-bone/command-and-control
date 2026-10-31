import { CRUISE_KNOTS, type Asset } from './assets'
import { KNOT_MS } from './geo'

/** The vehicle's attitude: nose up, right wing down and climbing are positive. */
export interface Attitude {
  pitch: number
  roll: number
  /** Metres a second. */
  verticalSpeed: number
}

/** One gauge: its value on a scale, amber past its caution limit and red past its warning limit. */
export interface Reading {
  id: string
  group: string
  name: string
  value: number
  unit: string
  min: number
  max: number
  cautionAbove?: number
  warningAbove?: number
  cautionBelow?: number
  warningBelow?: number
  /** Drawn as a dial, as an EICAS draws N1 and EGT. */
  primary: boolean
}

/** What a vehicle reports about itself in detail (the entity's `telemetry`), shown on request. */
export interface VehicleTelemetry {
  attitude: Attitude
  readings: Reading[]
}

export type Band = 'normal' | 'caution' | 'warning'

/** Where a reading sits against its limits: warning outranks caution. */
export function bandOf(r: Reading): Band {
  if ((r.warningAbove !== undefined && r.value > r.warningAbove) || (r.warningBelow !== undefined && r.value < r.warningBelow)) return 'warning'
  if ((r.cautionAbove !== undefined && r.value > r.cautionAbove) || (r.cautionBelow !== undefined && r.value < r.cautionBelow)) return 'caution'
  return 'normal'
}

// --- The simulator's vehicles ------------------------------------------------------------------

const G = 9.81
const DEG = 180 / Math.PI

/** The previous tick's heading and altitude, for the turn and climb the attitude is worked out from. */
export interface Previous {
  heading: number
  alt: number
  time: number
}

/**
 * Plausible telemetry for a simulated asset, worked out from its state the way the real quantities
 * follow from each other: bank from the rate of turn, pitch from the climb, an engine's N1 and EGT from
 * how hard it is working, a battery's voltage from its charge. Each wanders slowly around its value,
 * as a live gauge does, without ever jumping.
 */
export function simulateTelemetry(a: Asset, prev: Previous | undefined, time: number): VehicleTelemetry {
  const seed = [...a.id].reduce((h, c) => h * 31 + c.charCodeAt(0), 7) % 1000
  /** Slow drift of about ±amp, different for each asset and gauge. */
  const drift = (amp: number, k: number) => amp * (0.6 * Math.sin(time * 0.07 * k + seed) + 0.4 * Math.sin(time * 0.31 * k + seed * 1.7))
  const dt = prev ? Math.max(0.1, time - prev.time) : 1
  const turn = prev ? (((a.heading - prev.heading + 540) % 360) - 180) / dt : 0
  const verticalSpeed = prev ? (a.alt - prev.alt) / dt : 0
  const v = a.speed * KNOT_MS
  // How hard it is working: 0 standing still, about 1 at cruise.
  const load = Math.min(1.2, a.speed / CRUISE_KNOTS[a.kind])

  const attitude: Attitude =
    a.kind === 'air'
      ? {
          // A coordinated turn banks by atan(v·ω/g).
          roll: Math.max(-35, Math.min(35, Math.atan((v * turn) / DEG / G) * DEG)) + drift(1.2, 1),
          // Cruise attitude a couple of degrees nose up, plus the climb angle.
          pitch: 2.5 + (v > 1 ? Math.atan(verticalSpeed / v) * DEG : 0) + drift(0.8, 2),
          verticalSpeed,
        }
      : { roll: drift(2, 1), pitch: drift(1.5, 2), verticalSpeed }

  const r = (group: string, id: string, name: string, value: number, unit: string, min: number, max: number, limits: Partial<Reading> = {}): Reading => ({
    group,
    id,
    name,
    value,
    unit,
    min,
    max,
    primary: false,
    ...limits,
  })
  const level = a.battery
  const readings: Reading[] = []

  if (a.power === 'fuel') {
    // A small turbine: N1 and EGT are the two an operator watches.
    readings.push(
      r('Engine', 'engine.n1', 'N1', 22 + 70 * load + drift(0.6, 3), '%', 0, 110, { cautionAbove: 100, warningAbove: 104, primary: true }),
      r('Engine', 'engine.egt', 'EGT', 420 + 330 * load + drift(6, 4), '°C', 0, 900, { cautionAbove: 800, warningAbove: 850, primary: true }),
      r('Engine', 'engine.n2', 'N2', 55 + 40 * load + drift(0.5, 5), '%', 0, 110, { cautionAbove: 102, warningAbove: 105 }),
      r('Engine', 'engine.ff', 'Fuel flow', 20 + 140 * load + drift(2, 6), 'kg/h', 0, 250),
      r('Engine', 'engine.oil-p', 'Oil press', 30 + 40 * load + drift(1, 7), 'psi', 0, 100, { cautionBelow: 25, warningBelow: 15 }),
      r('Engine', 'engine.oil-t', 'Oil temp', 70 + 40 * load + drift(1.5, 8), '°C', 0, 160, { cautionAbove: 120, warningAbove: 140 }),
      r('Engine', 'engine.vib', 'Vibration', 0.6 + 0.5 * load + drift(0.15, 9), 'ips', 0, 5, { cautionAbove: 2.5, warningAbove: 4 }),
      r('Fuel', 'fuel.qty', 'Quantity', (level / 100) * 180, 'kg', 0, 180, { cautionBelow: 0.25 * 180, warningBelow: 0.15 * 180 }),
      r('Fuel', 'fuel.temp', 'Fuel temp', -5 + drift(1, 10), '°C', -50, 60, { cautionBelow: -30 }),
      r('Electrical', 'elec.bus', 'Bus', 28 + drift(0.15, 11), 'V', 20, 32, { cautionBelow: 25, warningBelow: 23 }),
      r('Electrical', 'elec.gen', 'Generator', 18 + 10 * load + drift(0.8, 12), 'A', 0, 60, { cautionAbove: 50 }),
    )
  } else {
    const what = a.kind === 'air' ? 'Motors' : 'Drive'
    const cells = a.kind === 'air' ? 6 : 12
    // Lithium cells: 4.2 V full, 3.3 V empty, sagging under load.
    const cell = 3.3 + 0.9 * (level / 100) - 0.08 * load + drift(0.005, 13)
    readings.push(
      r(what, 'motor.power', 'Power', a.speed === 0 ? (a.kind === 'air' ? 32 : 0) : 35 + 45 * load + drift(1, 3), '%', 0, 100, { cautionAbove: 95, primary: true }),
      r(what, 'motor.temp', 'Motor temp', 38 + 35 * load + drift(1.5, 4), '°C', 0, 130, { cautionAbove: 90, warningAbove: 110, primary: true }),
      r(what, 'motor.esc', 'ESC temp', 34 + 25 * load + drift(1, 5), '°C', 0, 120, { cautionAbove: 85, warningAbove: 100 }),
      r(what, 'motor.current', 'Current', 4 + 40 * load + drift(1, 6), 'A', 0, 80, { cautionAbove: 65 }),
      r('Battery', 'batt.voltage', 'Voltage', cell * cells, 'V', 3.0 * cells, 4.2 * cells, { cautionBelow: 3.5 * cells, warningBelow: 3.4 * cells }),
      r('Battery', 'batt.cell', 'Lowest cell', cell - 0.01 + drift(0.004, 7), 'V', 3.0, 4.2, { cautionBelow: 3.5, warningBelow: 3.4 }),
      r('Battery', 'batt.temp', 'Pack temp', 26 + 14 * load + drift(0.8, 8), '°C', -10, 80, { cautionAbove: 55, warningAbove: 65 }),
    )
  }

  readings.push(
    r('Navigation', 'nav.sats', 'Satellites', Math.round(14 + drift(2, 14)), '', 0, 24, { cautionBelow: 6, warningBelow: 4 }),
    r('Navigation', 'nav.hdop', 'HDOP', 0.8 + Math.abs(drift(0.2, 15)), '', 0, 5, { cautionAbove: 2, warningAbove: 4 }),
    r('Datalink', 'link.rssi', 'RSSI', -62 + drift(4, 16), 'dBm', -110, -30, { cautionBelow: -85, warningBelow: -95 }),
    r('Datalink', 'link.snr', 'SNR', 24 + drift(3, 17), 'dB', 0, 40, { cautionBelow: 10, warningBelow: 5 }),
    r('Datalink', 'link.latency', 'Latency', 45 + Math.abs(drift(15, 18)), 'ms', 0, 500, { cautionAbove: 250, warningAbove: 400 }),
  )
  if (a.kind === 'air') {
    // The standard atmosphere's lapse rate, give or take the day.
    readings.push(r('Air data', 'air.oat', 'OAT', 15 - 6.5 * (a.alt / 1000) + drift(1, 19), '°C', -60, 50, { cautionBelow: -40 }))
    readings.push(r('Air data', 'air.wind', 'Wind', 12 + drift(3, 20), 'kn', 0, 60, { cautionAbove: 35 }))
  }
  return { attitude, readings }
}
