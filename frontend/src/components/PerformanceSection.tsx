import type { Performance } from '../gen/c2/v1alpha/api_pb'
import { Prop, Section } from './Inspector'

const KT = 1 / 0.514444

/** Fuel in kg, energy in Wh (kWh past 1,000). */
function amount(v: number, unit: string, digits = 1): string {
  if (unit === 'Wh') return v >= 1000 ? `${(v / 1000).toFixed(2)} kWh` : `${Math.round(v)} Wh`
  return `${v.toFixed(digits)} kg`
}

/**
 * The asset's performance model (ROUTE_PLANNING_PLAN step 2.1), folded: where its figures come from, and what the
 * model gives where it is now. Placeholders are guesses, so the source says how many are left.
 */
export default function PerformanceSection({ perf }: { perf: Performance }) {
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
          <span className="prop-dim">
            {(perf.rangePerUnitM / 1000).toFixed(2)} km/{perf.unit}
          </span>
        </Prop>
      )}
    </Section>
  )
}
