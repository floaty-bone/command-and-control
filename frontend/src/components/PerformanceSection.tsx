import { type MouseEvent, useState } from 'react'
import type { Performance, RangeAtAltitude } from '../gen/c2/v1alpha/api_pb'
import { Prop, Section } from './Inspector'
import './PerformanceSection.css'

const KT = 1 / 0.514444

/** Fuel in kg, energy in Wh (kWh past 1,000). */
function amount(v: number, unit: string, digits = 1): string {
  if (unit === 'Wh') return v >= 1000 ? `${(v / 1000).toFixed(2)} kWh` : `${Math.round(v)} Wh`
  return `${v.toFixed(digits)} kg`
}

/** How far a unit takes it: km per kg of fuel, or km per kWh of energy (a Wh's metres). */
function per(rangePerUnitM: number, unit: string): string {
  return unit === 'Wh' ? `${Math.round(rangePerUnitM)} km/kWh` : `${(rangePerUnitM / 1000).toFixed(1)} km/kg`
}

/**
 * The asset's performance model (ROUTE_PLANNING_PLAN step 2.1), folded: where its figures come from, and what the
 * model gives where it is now. Placeholders are guesses, so the source says how many are left.
 */
export default function PerformanceSection({ perf }: { perf: Performance }) {
  const [at, setAt] = useState<number | null>(null)
  const rows = perf.rangeByAltitude
  const best = rows.find((r) => r.altM === perf.bestAltM) ?? null
  const shown = at != null ? rows[at] : best
  const guesses = perf.placeholders > 0 && perf.source !== 'Placeholder' ? ` · ${perf.placeholders} of ${perf.figures} placeholders` : ''
  const missing = perf.missing.length > 0 ? `Left out of its file, so placeholders: ${perf.missing.join(', ')}` : undefined
  return (
    <Section title="Performance" closed>
      <Prop label="Model" tone={perf.source === 'Placeholder' ? 'quiet' : undefined}>
        <span className="prop-text" title={missing ?? `${perf.name}: ${perf.figures} figures, ${perf.placeholders} placeholders`}>
          {perf.source}
          {guesses}
          {perf.missing.length > 0 && ` · ${perf.missing.length} missing`}
        </span>
      </Prop>
      {/* Its model goes no higher: the figures below are its ceiling's. */}
      {perf.altM > perf.ceilingM + 0.5 && (
        <Prop label="Ceiling" tone="warn">
          <span className="prop-text" title={`Flying ${Math.round(perf.altM)} m MSL, above the model's ${Math.round(perf.ceilingM)} m: the figures below are at ${Math.round(perf.ceilingM)} m`}>
            {Math.round(perf.ceilingM).toLocaleString('en-GB')} m · flying {Math.round(perf.altM).toLocaleString('en-GB')} m
          </span>
        </Prop>
      )}
      <Prop label="Mass">
        {perf.massKg.toFixed(1)} kg <span className="prop-dim">of {perf.maxTakeoffKg.toFixed(0)}</span>
      </Prop>
      <Prop label={perf.unit === 'Wh' ? 'Energy' : 'Fuel'}>{amount(perf.left, perf.unit)}</Prop>
      <Prop label="Hover" tone={perf.hoverRefused ? 'quiet' : undefined}>
        {perf.hoverRefused ? (
          <span className="prop-text" title={perf.hoverRefused}>
            Not here
          </span>
        ) : (
          `${amount(perf.hoverPerMin, perf.unit, 2)}/min`
        )}
      </Prop>
      {perf.cruiseMps > 0 && (
        <Prop label="Turn">
          {Math.round(perf.turnRadiusM)} m <span className="prop-dim">at {Math.round(perf.cruiseMps * KT)} kt, {Math.round(perf.maxBankDeg)}°</span>
        </Prop>
      )}
      {perf.bestRangeMps > 0 && (
        <Prop label="Best range">
          {Math.round(perf.bestRangeMps * KT)} kt{' '}
          <span className="prop-dim">{per(perf.rangePerUnitM, perf.unit)}</span>
        </Prop>
      )}
      {shown && (
        <Prop label={at != null ? 'At' : 'Best altitude'}>
          <span className="prop-text" title={`Best range there at ${Math.round(shown.airspeedMps * KT)} kt true, in still air`}>
            {Math.round(shown.altM).toLocaleString('en-GB')} m <span className="prop-dim">{per(shown.rangePerUnitM, perf.unit)}</span>
          </span>
        </Prop>
      )}
      {rows.length > 1 && <RangeChart rows={rows} best={perf.bestAltM} now={perf.altM} ceiling={perf.ceilingM} unit={perf.unit} onAt={setAt} />}
    </Section>
  )
}

/**
 * Specific range against altitude at its mass now, in still air (ROUTE_PLANNING_PLAN step 2.2): altitude along,
 * range up, the best altitude a dot and where it flies a hairline. Pointing reads any altitude in the row above.
 */
function RangeChart({ rows, best, now, ceiling, unit, onAt }: { rows: RangeAtAltitude[]; best: number; now: number; ceiling: number; unit: string; onAt: (i: number | null) => void }) {
  const W = 100
  // One unit a pixel down: the plot is 24 px tall.
  const H = 24
  const top = Math.max(...rows.map((r) => r.rangePerUnitM))
  const bottom = Math.min(...rows.map((r) => r.rangePerUnitM))
  // From a little under the least, so the curve's shape shows; never from below zero.
  const floor = Math.max(0, bottom - (top - bottom) * 0.25)
  const x = (alt: number) => (Math.min(alt, ceiling) / ceiling) * W
  const y = (v: number) => H - 2 - ((v - floor) / Math.max(top - floor, 1e-9)) * (H - 4)
  const d = rows.map((r, i) => `${i === 0 ? 'M' : 'L'}${x(r.altM).toFixed(2)} ${y(r.rangePerUnitM).toFixed(2)}`).join(' ')
  const peak = rows.find((r) => r.altM === best)
  const pick = (e: MouseEvent<SVGSVGElement>) => {
    const box = e.currentTarget.getBoundingClientRect()
    const alt = ((e.clientX - box.left) / box.width) * ceiling
    let i = 0
    rows.forEach((r, k) => Math.abs(r.altM - alt) < Math.abs(rows[i].altM - alt) && (i = k))
    onAt(i)
  }
  return (
    <div className="prop perf-chart" title={`Specific range (${unit === 'Wh' ? 'km/kWh' : 'km/kg'}) against altitude, sea level to ${Math.round(ceiling).toLocaleString('en-GB')} m, at its mass now in still air`}>
      <span className="prop__label">By altitude</span>
      <span className="perf-chart__body">
        <svg className="perf-chart__plot" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" onMouseMove={pick} onMouseLeave={() => onAt(null)} aria-hidden>
          {now > 0 && now <= ceiling && <line className="perf-chart__now" x1={x(now)} x2={x(now)} y1="0" y2={H} vectorEffect="non-scaling-stroke" />}
          <path className="perf-chart__line" d={d} vectorEffect="non-scaling-stroke" />
        </svg>
        {/* The dot is drawn over the plot in pixels, so the stretched viewBox doesn't make it an ellipse. */}
        {peak && <span className="perf-chart__best" style={{ left: `${x(peak.altM)}%`, top: `${y(peak.rangePerUnitM)}px` }} />}
        <span className="perf-chart__ticks">
          <span>0</span>
          <span>{Math.round(ceiling).toLocaleString('en-GB')} m</span>
        </span>
      </span>
    </div>
  )
}
