import type { PowerSource } from '../data/assets'
import { bandOf, type Reading } from '../data/vehicleTelemetry'
import { BATTERY_FAIL, BATTERY_WARN } from '../data/health'
import './Telemetry.css'

/** Inside width of the bar after the pump: the pump and the bar together take the battery's 25px. */
const FUEL_PX = 8

/** Neutral while there is plenty left, amber when low, red when critical: the thresholds of its health. */
const levelOf = (pct: number) => (pct < BATTERY_FAIL ? 'fail' : pct < BATTERY_WARN ? 'warn' : 'ok')

/** Whole pixels of `inside` for a percentage, and never empty-looking while anything is left. */
const pixels = (pct: number, inside: number) => Math.max(pct > 0 ? 1 : 0, Math.round((Math.min(100, pct) / 100) * inside))

/**
 * What it has left, drawn as what it runs on: a battery cell, or a fuel pump and its level. The shape says which,
 * so a column of them reads at a glance without a label. Last-known (an asset gone quiet) is dimmed.
 */
export function PowerBar({ source, pct, stale }: { source: PowerSource; pct: number; stale?: boolean }) {
  return source === 'fuel' ? <FuelGauge pct={pct} stale={stale} /> : <BatteryBar pct={pct} stale={stale} />
}

/** The battery's cells: five, each a fifth of the charge (BRUTALIST_THREAD_PLAN step 4). */
const CELLS = 5

/** Cells lit for a charge: to the nearest fifth, and one while anything is left. */
const cellsLit = (pct: number) => (pct <= 0 ? 0 : Math.max(1, Math.round((Math.min(100, pct) / 100) * CELLS)))

/**
 * A battery: a hairline case with a terminal nub, and five square cells inside, lit or dark like a hardware meter
 * (BRUTALIST_THREAD_PLAN step 4). Read as a count, not a length.
 */
function BatteryBar({ pct, stale }: { pct: number; stale?: boolean }) {
  const lit = cellsLit(pct)
  return (
    <span className={`batt batt--${levelOf(pct)}${stale ? ' batt--stale' : ''}`} aria-hidden="true">
      {Array.from({ length: CELLS }, (_, i) => (
        <span key={i} className={i < lit ? 'batt__cell batt__cell--on' : 'batt__cell'} />
      ))}
    </span>
  )
}

/** Fuel: a pump, as a vehicle's gauge marks it, and a short bar filled to the tank's level. */
function FuelGauge({ pct, stale }: { pct: number; stale?: boolean }) {
  return (
    <span className={`fuel batt--${levelOf(pct)}${stale ? ' batt--stale' : ''}`} aria-hidden="true">
      {/* 1px strokes on half-pixel lines, so it lands on whole pixels. */}
      <svg className="fuel__pump" viewBox="0 0 10 11">
        <path d="M1.5 10.5V1.5h4v9M0 10.5h7M2.5 3.5h2M5.5 5.5h1.5v3.5h1.5V3l-1.5-1.5" />
      </svg>
      <span className="fuel__bar">
        <span className="fuel__fill" style={{ width: pixels(pct, FUEL_PX) }} />
      </span>
    </span>
  )
}

/**
 * A value over the last few minutes, as one quiet line: the window runs from `from` to `to` across the
 * width, and the newest value ends in a small square. Scaled to its own range, or to `min`–`max` when
 * given (a level is always 0 to 100). With fewer than two points there is nothing to draw yet.
 */
export function Sparkline({
  points,
  from,
  to,
  width,
  height,
  min,
  max,
  className,
}: {
  points: readonly { t: number; v: number }[]
  from: number
  to: number
  width: number
  height: number
  min?: number
  max?: number
  className?: string
}) {
  const shown = points.filter((p) => p.t >= from)
  if (shown.length < 2) return <svg className={`spark ${className ?? ''}`} width={width} height={height} aria-hidden="true" />
  const lo = min ?? Math.min(...shown.map((p) => p.v))
  const hi = max ?? Math.max(...shown.map((p) => p.v))
  // A flat line sits in the middle rather than on an edge; 1px in from top and bottom so it isn't clipped.
  const y = (v: number) => (hi === lo ? height / 2 : 1 + (1 - (v - lo) / (hi - lo)) * (height - 2))
  const x = (t: number) => ((t - from) / Math.max(1, to - from)) * (width - 2)
  const line = shown.map((p) => `${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`).join(' ')
  const last = shown[shown.length - 1]
  return (
    <svg className={`spark ${className ?? ''}`} width={width} height={height} viewBox={`0 0 ${width} ${height}`} aria-hidden="true">
      <polyline points={line} />
      <rect x={Math.round(x(last.t)) - 0.5} y={Math.round(y(last.v)) - 1} width="2" height="2" />
    </svg>
  )
}

/**
 * How fresh the link is, as four bars: all lit while reports arrive on time, one fewer as they age,
 * none once the link has timed out. The same reading as Last heard, at a glance.
 */
export function SignalBars({ age, offline }: { age: number; offline: boolean }) {
  const lit = offline ? 0 : age < 3 ? 4 : age < 10 ? 3 : age < 30 ? 2 : 1
  return (
    <svg className={`signal${offline ? ' signal--off' : ''}`} viewBox="0 0 11 9" aria-hidden="true">
      {[0, 1, 2, 3].map((i) => (
        <rect key={i} className={i < lit ? 'signal__on' : undefined} x={i * 3} y={6 - i * 2} width="2" height={3 + i * 2} />
      ))}
    </svg>
  )
}

/** A heading on a small dial: north tick at the top, the arrow turned to the heading. */
export function Compass({ deg, size = 36 }: { deg: number; size?: number }) {
  const c = size / 2
  const r = c - 1.5
  return (
    <svg className="compass" width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
      <circle cx={c} cy={c} r={r} />
      {[0, 90, 180, 270].map((a) => (
        <line key={a} className={a === 0 ? 'compass__north' : undefined} x1={c} y1={1.5} x2={c} y2={a === 0 ? 6 : 4.5} transform={`rotate(${a} ${c} ${c})`} />
      ))}
      <path className="compass__arrow" d={`M${c} ${c - r + 6} ${c + 4} ${c + r - 8} ${c} ${c + r - 11} ${c - 4} ${c + r - 8}z`} transform={`rotate(${deg} ${c} ${c})`} />
    </svg>
  )
}

/** A plain level: a hairline track filled to `value` of `max`, in whole pixels. */
export function Meter({ value, max, width = 40, warn }: { value: number; max: number; width?: number; warn?: boolean }) {
  const px = Math.round((Math.max(0, Math.min(max, value)) / Math.max(1, max)) * (width - 4))
  return (
    <span className={`meter${warn ? ' meter--warn' : ''}`} style={{ width }} aria-hidden="true">
      <span className="meter__fill" style={{ width: px }} />
    </span>
  )
}

/** Width of a reading's bar gauge, in pixels. */
const GAUGE_W = 56

/**
 * A reading on a slim bar, as a cockpit's secondary engine gauges are: its scale across the bar, the
 * caution and warning zones faintly marked where they lie, and the fill to the value in the quiet grey,
 * or amber or red once it is past a limit.
 */
export function ReadingGauge({ reading }: { reading: Reading }) {
  const { min, max } = reading
  const inner = GAUGE_W - 4
  const x = (v: number) => Math.round(((Math.max(min, Math.min(max, v)) - min) / Math.max(1e-9, max - min)) * inner)
  const zones: { from: number; to: number; level: 'caution' | 'warning' }[] = []
  if (reading.cautionAbove !== undefined) zones.push({ from: x(reading.cautionAbove), to: x(reading.warningAbove ?? max), level: 'caution' })
  if (reading.warningAbove !== undefined) zones.push({ from: x(reading.warningAbove), to: inner, level: 'warning' })
  if (reading.cautionBelow !== undefined) zones.push({ from: x(reading.warningBelow ?? min), to: x(reading.cautionBelow), level: 'caution' })
  if (reading.warningBelow !== undefined) zones.push({ from: 0, to: x(reading.warningBelow), level: 'warning' })
  return (
    <span className={`gauge gauge--${bandOf(reading)}`} style={{ width: GAUGE_W }} aria-hidden="true">
      {zones.map((z) => (
        <span key={z.level + z.from} className={`gauge__zone gauge__zone--${z.level}`} style={{ left: 1 + z.from, width: Math.max(0, z.to - z.from) }} />
      ))}
      <span className="gauge__fill" style={{ width: x(reading.value) }} />
    </span>
  )
}
