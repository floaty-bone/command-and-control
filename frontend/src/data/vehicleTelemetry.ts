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
