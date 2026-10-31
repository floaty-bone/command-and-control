import { bandOf, type Reading } from '../data/vehicleTelemetry'

const SIZE_H = 58
/** The scale runs 210° clockwise from nine o'clock, as an EICAS dial's does. */
const START = 180
const SWEEP = 210

/** A point on the dial at fraction `f` of the scale, `r` from its centre. */
function at(cx: number, cy: number, r: number, f: number) {
  const a = ((START + SWEEP * Math.max(0, Math.min(1, f))) * Math.PI) / 180
  return { x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) }
}

/** An arc along the scale from fraction `f0` to `f1`. */
function arc(cx: number, cy: number, r: number, f0: number, f1: number) {
  const p0 = at(cx, cy, r, f0)
  const p1 = at(cx, cy, r, f1)
  const large = (f1 - f0) * SWEEP > 180 ? 1 : 0
  return `M${p0.x.toFixed(2)} ${p0.y.toFixed(2)} A${r} ${r} 0 ${large} 1 ${p1.x.toFixed(2)} ${p1.y.toFixed(2)}`
}

/**
 * One primary gauge as an EICAS dial draws it: a scale swept from nine o'clock, the part up to the value
 * shaded, a needle, an amber band from the caution limit and a red line at the warning limit, and the
 * figure boxed beside it. Needle and figure turn amber or red when the value crosses a limit.
 */
export default function EngineDial({ reading, width }: { reading: Reading; width: number }) {
  const { min, max, value } = reading
  const f = (v: number) => (v - min) / Math.max(1e-9, max - min)
  const r = 23
  const cx = 6 + r
  const cy = 6 + r
  const band = bandOf(reading)
  const decimals = max - min <= 200 && reading.unit === '%' ? 1 : 0
  const p = at(cx, cy, r - 2, f(value))
  // The figure's box, right of the dial, clear of its arc.
  const bx = cx + r + 6
  // The shaded sweep: a wedge from the centre to the value along the scale.
  const wedge = `M${cx} ${cy} L${at(cx, cy, r, 0).x} ${at(cx, cy, r, 0).y} ${arc(cx, cy, r, 0, f(value)).replace(/^M[^A]+/, '')} Z`
  return (
    <svg className={`dial dial--${band}`} width={width} height={SIZE_H} viewBox={`0 0 ${width} ${SIZE_H}`} aria-label={`${reading.name} ${value.toFixed(decimals)} ${reading.unit}`}>
      <path className="dial__sweep" d={wedge} />
      <path className="dial__scale" d={arc(cx, cy, r, 0, 1)} />
      {reading.cautionAbove !== undefined && (
        <path className="dial__caution" d={arc(cx, cy, r, f(reading.cautionAbove), f(reading.warningAbove ?? max))} />
      )}
      {reading.warningAbove !== undefined &&
        (() => {
          const a = at(cx, cy, r - 5, f(reading.warningAbove))
          const b = at(cx, cy, r + 3, f(reading.warningAbove))
          return <line className="dial__redline" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />
        })()}
      <line className="dial__needle" x1={cx} y1={cy} x2={p.x} y2={p.y} />
      {/* The figure boxed beside the dial, its name under it, as on the engine display. */}
      <rect className="dial__box" x={bx + 0.5} y={cy - r + 0.5} width={width - bx - 2} height="16" />
      <text className="dial__unit" x={bx + 4} y={cy - r + 12}>
        {reading.unit}
      </text>
      <text className="dial__value" x={width - 5} y={cy - r + 12.5} textAnchor="end">
        {value.toFixed(decimals)}
      </text>
      <text className="dial__label" x={bx + 1} y={cy - r + 31}>
        {reading.name}
      </text>
    </svg>
  )
}
