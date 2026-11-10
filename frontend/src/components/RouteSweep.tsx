import { useLayoutEffect, useRef, useState } from 'react'
import { MAX_POINTS, type Binding, type FlightCost, type FlightOption, type RouteTable, type SweepAxis, type SweepResult } from '../data/route'
import Select from './Select'

/** "1:42" or "38 min". */
const duration = (s: number) => {
  const m = Math.round(s / 60)
  return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}` : `${m} min`
}

const amount = (x: number, unit: string) => (unit === 'kg' ? `${x.toFixed(x < 10 ? 1 : 0)} kg` : `${Math.round(x)} Wh`)

/** A number as a setting reads: grouped, at most three decimals. */
const num = (x: number) => (Math.abs(x) >= 1000 ? Math.round(x).toLocaleString('en-GB') : String(Number(x.toFixed(Math.abs(x) < 10 ? 2 : 1))))

const words = (key: string) => key.replace(/_/g, ' ')

/** The cost terms by the names the planner gives them, as read. */
const TERM: Record<string, string> = {
  fuel: 'fuel',
  time: 'time',
  hazards: 'hazards',
  exposure: 'exposure',
  visibility: 'seen',
  level_changes: 'levels',
  turns: 'turns',
}

/**
 * What a route costs by term and the limits it presses against (ROUTE_PLANNING_PLAN step 4.4), under its row:
 * each term that costs anything, then each binding limit with its value, how far off it the route stays, and where.
 */
export function Breakdown({ cost, binding, unit, table, onFly }: { cost?: FlightCost; binding?: Binding[]; unit: string; table: RouteTable | null; onFly?: () => void }) {
  const terms = Object.entries(cost?.terms ?? {}).filter(([, v]) => Math.abs(v) >= 0.005)
  const unitOf = (k: string) => table?.settings.find((s) => s.key === k)?.unit ?? ''
  const b = binding ?? []
  return (
    <div className="route-why" role="group" aria-label="Breakdown">
      <div className="route-why__terms">
        {terms.map(([k, v]) => (
          <span key={k}>
            <span className="route-why__dim">{TERM[k] ?? words(k)}</span> {num(v)}
          </span>
        ))}
        {cost && (
          <span>
            <span className="route-why__dim">total</span> {num(cost.total)} {unit}
          </span>
        )}
        {onFly && (
          <button type="button" className="btn btn--quiet route-why__fly" title="Give this order again with these settings" onClick={onFly}>
            Fly this
          </button>
        )}
      </div>
      {b.length === 0 ? (
        <div className="route-why__none">No limit within 10%</div>
      ) : (
        <div className="route-why__binding" role="table" aria-label="Binding limits">
          {b.map((x, i) => (
            <div key={i} className="route-why__row" role="row">
              <span className="route-why__dim" role="cell">
                {i === 0 ? 'binding' : ''}
              </span>
              <span role="cell">{words(x.setting)}</span>
              <span className="route-why__num" role="cell">
                {num(x.value)} {unitOf(x.setting)}
              </span>
              <span className="route-why__num route-why__dim" role="cell">
                {x.margin > 0 ? `margin ${num(x.margin)}` : 'at it'}
              </span>
              <span className="route-why__where" role="cell" title={x.where}>
                {x.where}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

/** The axes being swept, each on a line (setting · from · to · steps · remove), with the run tool in their header. */
export function SweepAxes({
  axes,
  table,
  running,
  onChange,
  onRun,
  onClear,
}: {
  axes: SweepAxis[]
  table: RouteTable | null
  running: boolean
  onChange: (a: SweepAxis[]) => void
  onRun: () => void
  onClear: () => void
}) {
  const points = axes.reduce((n, a) => n * Math.max(1, a.steps), 1)
  const field = (i: number, k: 'from' | 'to' | 'steps') => {
    const s = table?.settings.find((x) => x.key === axes[i].setting)
    return (
      <AxisField
        key={k}
        value={axes[i][k]}
        label={`${axes[i].setting} ${k}`}
        read={(v) => {
          if (k === 'steps') return Number.isInteger(v) && v >= 1 && v <= MAX_POINTS
          return !s || (v >= s.min && v <= s.max)
        }}
        onCommit={(v) => onChange(axes.map((a, j) => (j === i ? { ...a, [k]: v } : a)))}
      />
    )
  }
  return (
    <div className="route-sweep">
      <div className="route-sweep__head">
        <span className="route-sweep__title">Sweep</span>
        <span className={`route-sweep__count${points > MAX_POINTS ? ' route-sweep__count--bad' : ''}`} title={`At most ${MAX_POINTS} points`}>
          {points} points
        </span>
        <button type="button" className="route-sweep__tool" title={running ? 'Sweeping' : 'Run the sweep'} aria-label="Run the sweep" disabled={running || points > MAX_POINTS} onClick={onRun}>
          <svg width="9" height="9" viewBox="0 0 9 9" aria-hidden="true">
            <path d="M2 1v7l6-3.5z" fill="currentColor" />
          </svg>
        </button>
        <button type="button" className="route-sweep__tool" title="Clear the sweep: back to the order's options" aria-label="Clear the sweep" onClick={onClear}>
          <svg width="9" height="9" viewBox="0 0 9 9" aria-hidden="true">
            <path d="M1.5 1.5l6 6M7.5 1.5l-6 6" stroke="currentColor" strokeWidth="1.1" />
          </svg>
        </button>
      </div>
      {axes.map((a, i) => (
        <div key={a.setting} className="route-sweep__axis">
          <span className="route-sweep__key" title={a.setting}>
            {words(a.setting)}
          </span>
          {field(i, 'from')}
          <span className="route-sweep__dim">–</span>
          {field(i, 'to')}
          <span className="route-sweep__dim">×</span>
          {field(i, 'steps')}
          <button type="button" className="route-sweep__tool" title="Stop sweeping it" aria-label={`Stop sweeping ${a.setting}`} onClick={() => onChange(axes.filter((_, j) => j !== i))}>
            <svg width="7" height="7" viewBox="0 0 7 7" aria-hidden="true">
              <path d="M1 1l5 5M6 1L1 6" stroke="currentColor" strokeWidth="1" />
            </svg>
          </button>
        </div>
      ))}
    </div>
  )
}

function AxisField({ value, label, read, onCommit }: { value: number; label: string; read: (v: number) => boolean; onCommit: (v: number) => void }) {
  const [draft, setDraft] = useState<string | null>(null)
  const [bad, setBad] = useState(false)
  const commit = () => {
    if (draft === null) return
    const v = Number(draft)
    if (draft.trim() === '' || !Number.isFinite(v) || !read(v)) return setBad(true)
    setBad(false)
    setDraft(null)
    onCommit(v)
  }
  return (
    <input
      className={`field route-sweep__field${bad ? ' route-sweep__field--bad' : ''}`}
      aria-label={label}
      value={draft ?? String(value)}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') commit()
        if (e.key === 'Escape') {
          setDraft(null)
          setBad(false)
        }
      }}
    />
  )
}

/** A column of the sweep's table, or an axis of its scatter. */
interface Col {
  key: string
  label: string
  get: (o: FlightOption) => number | undefined
  fmt: (v: number) => string
}

function columns(axes: SweepAxis[], result: SweepResult, unit: string, contested: boolean): { table: Col[]; all: Col[] } {
  const c = (o: FlightOption) => o.cost
  const swept: Col[] = axes.map((a) => ({ key: `s:${a.setting}`, label: words(a.setting), get: (o) => o.settings[a.setting], fmt: num }))
  const time: Col = { key: 'time', label: 'time', get: (o) => c(o)?.timeS, fmt: duration }
  const fuel: Col = { key: 'fuel', label: unit === 'kg' ? 'fuel' : 'energy', get: (o) => c(o)?.fuelUsed, fmt: (v) => amount(v, unit) }
  const res: Col = { key: 'res', label: 'res', get: (o) => c(o)?.reserveAtB, fmt: (v) => `${Math.round(v)}%` }
  const exp: Col = { key: 'exp', label: 'exp', get: (o) => c(o)?.exposedS, fmt: (v) => `${Math.round(v)} s` }
  const total: Col = { key: 'total', label: 'cost', get: (o) => c(o)?.total, fmt: num }
  const seen: Col = { key: 'seen', label: 'seen', get: (o) => c(o)?.visibleS, fmt: (v) => `${Math.round(v)} s` }
  const names = new Set<string>()
  for (const o of [...result.routes, ...result.dominated]) for (const [k, v] of Object.entries(o.cost?.terms ?? {})) if (Math.abs(v) > 1e-9) names.add(k)
  const terms: Col[] = [...names].map((k) => ({ key: `t:${k}`, label: `${TERM[k] ?? words(k)} term`, get: (o) => o.cost?.terms[k], fmt: num }))
  const table = [...swept, time, fuel, res, ...(contested ? [exp] : []), total]
  return { table, all: [...table, ...(contested ? [] : [exp]), seen, ...terms] }
}

const SCATTER_H = 100
const PAD = { l: 4, r: 4, t: 6, b: 14 }

/**
 * A sweep's routes (step 4.4): a small scatter of any two columns over a dense table, one row a route no other
 * beats. A point or row clicked selects that route: drawn on the map, its row unfolded to its breakdown.
 */
export function SweepView({
  axes,
  result,
  unit,
  contested,
  table,
  selected,
  onSelect,
  onFly,
}: {
  axes: SweepAxis[]
  result: SweepResult
  unit: string
  contested: boolean
  table: RouteTable | null
  selected: number | null
  onSelect: (i: number | null) => void
  onFly?: (o: FlightOption) => void
}) {
  const { table: cols, all } = columns(axes, result, unit, contested)
  const [xKey, setX] = useState('time')
  const [yKey, setY] = useState('fuel')
  const [hover, setHover] = useState<number | null>(null)
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(260)
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(() => setWidth(Math.max(120, el.clientWidth)))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  const xc = all.find((c) => c.key === xKey) ?? all[0]
  const yc = all.find((c) => c.key === yKey) ?? all[1]
  const pts = [...result.routes.map((o, i) => ({ o, i, front: true })), ...result.dominated.map((o) => ({ o, i: -1, front: false }))].filter(
    (p) => xc.get(p.o) !== undefined && yc.get(p.o) !== undefined,
  )
  const span = (c: Col) => {
    const v = pts.map((p) => c.get(p.o)!)
    const lo = Math.min(...v)
    const hi = Math.max(...v)
    return hi - lo > 1e-9 ? [lo, hi] : [lo - 1, hi + 1]
  }
  const [x0, x1] = span(xc)
  const [y0, y1] = span(yc)
  const sx = (v: number) => PAD.l + 4 + ((v - x0) / (x1 - x0)) * (width - PAD.l - PAD.r - 8)
  const sy = (v: number) => PAD.t + 4 + (1 - (v - y0) / (y1 - y0)) * (SCATTER_H - PAD.t - PAD.b - 8)
  const expMax = Math.max(0, ...pts.map((p) => p.o.cost?.exposedS ?? 0))
  // Brightness by exposure where any route is exposed: the most exposed brightest.
  const shade = (o: FlightOption) => (contested && expMax > 0 ? 0.35 + 0.65 * ((o.cost?.exposedS ?? 0) / expMax) : 0.85)
  const choices = all.map((c) => ({ value: c.key, label: c.label }))
  const front = [...result.routes.keys()]
  return (
    <div className="route-sw">
      <div className="route-sw__axes">
        <Select className="route-sw__pick" title="Across" value={xc.key} options={choices} onChange={setX} />
        <span className="route-sw__dim">×</span>
        <Select className="route-sw__pick" title="Up" value={yc.key} options={choices} onChange={setY} />
        {contested && expMax > 0 && <span className="route-sw__dim route-sw__key">brighter: more exposed</span>}
      </div>
      <div ref={box}>
        <svg className="route-sw__plot" width={width} height={SCATTER_H} role="img" aria-label={`${yc.label} against ${xc.label}`}>
          <line className="route-sw__axis" x1={PAD.l} x2={width - PAD.r} y1={SCATTER_H - PAD.b} y2={SCATTER_H - PAD.b} />
          <line className="route-sw__axis" x1={PAD.l} x2={PAD.l} y1={PAD.t} y2={SCATTER_H - PAD.b} />
          <text className="route-sw__tick" x={PAD.l} y={SCATTER_H - 2}>
            {xc.fmt(x0)}
          </text>
          <text className="route-sw__tick" x={width - PAD.r} y={SCATTER_H - 2} textAnchor="end">
            {xc.fmt(x1)} {xc.label}
          </text>
          <text className="route-sw__tick" x={width - PAD.r} y={PAD.t + 4} textAnchor="end">
            {yc.fmt(y1)} {yc.label}
          </text>
          {pts
            .filter((p) => !p.front)
            .map((p, k) => (
              <circle key={`d${k}`} className="route-sw__dominated" cx={sx(xc.get(p.o)!)} cy={sy(yc.get(p.o)!)} r={3}>
                <title>{`${p.o.label}: beaten by another`}</title>
              </circle>
            ))}
          {pts
            .filter((p) => p.front)
            .map((p) => (
              <g key={p.i} className="route-sw__hit" onClick={() => onSelect(selected === p.i ? null : p.i)} onMouseEnter={() => setHover(p.i)} onMouseLeave={() => setHover(null)}>
                <circle cx={sx(xc.get(p.o)!)} cy={sy(yc.get(p.o)!)} r={8} fill="transparent" />
                <circle className="route-sw__dot" cx={sx(xc.get(p.o)!)} cy={sy(yc.get(p.o)!)} r={4} style={{ fillOpacity: shade(p.o) }} />
                {(selected === p.i || hover === p.i) && <circle className={selected === p.i ? 'route-sw__ring' : 'route-sw__ring route-sw__ring--hover'} cx={sx(xc.get(p.o)!)} cy={sy(yc.get(p.o)!)} r={6.5} />}
                <title>{`${p.o.label} · ${xc.label} ${xc.fmt(xc.get(p.o)!)} · ${yc.label} ${yc.fmt(yc.get(p.o)!)}`}</title>
              </g>
            ))}
        </svg>
      </div>
      <div className="route-sw__table" role="table" aria-label="Swept routes" style={{ gridTemplateColumns: `repeat(${axes.length}, minmax(0, 1fr)) repeat(${cols.length - axes.length}, auto)` }}>
        <div className="route-sw__row route-sw__row--head" role="row">
          {cols.map((c, k) => (
            <span key={c.key} role="columnheader" className={k < axes.length ? 'route-sw__swept' : 'route-sw__num'} title={c.label}>
              {c.label}
            </span>
          ))}
        </div>
        {front.map((i) => {
          const o = result.routes[i]
          return (
            <div key={i} className="route-sw__group" role="rowgroup">
              <div
                className={`route-sw__row${selected === i ? ' route-sw__row--selected' : ''}${hover === i ? ' route-sw__row--hover' : ''}`}
                role="row"
                aria-selected={selected === i}
                onClick={() => onSelect(selected === i ? null : i)}
                onMouseEnter={() => setHover(i)}
                onMouseLeave={() => setHover(null)}
              >
                {cols.map((c, k) => {
                  const v = c.get(o)
                  return (
                    <span key={c.key} role="cell" className={`${k < axes.length ? 'route-sw__swept' : 'route-sw__num'}${c.key === 'exp' && (v ?? 0) >= 0.5 ? ' route-opt__num--warn' : ''}`}>
                      {v === undefined ? '—' : c.fmt(v)}
                    </span>
                  )
                })}
              </div>
              {selected === i && (
                <div className="route-sw__unfold">
                  <Breakdown cost={o.cost} binding={o.binding} unit={unit} table={table} onFly={onFly && (() => onFly(o))} />
                </div>
              )}
            </div>
          )
        })}
      </div>
      <div className="route-sw__note">
        {result.routes.length} of {result.points} points kept
        {result.failed > 0 ? ` · ${result.note}` : ''} · {(result.ms / 1000).toFixed(1)} s
      </div>
    </div>
  )
}
