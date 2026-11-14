import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { MAX_AXES, newAxis, type Binding, type FlightCost, type FlightOption, type FlightPoint, type FlightRoute, type RouteProposal, type Plan, type RouteSetting, type RouteTable, type SavedPreset, type StoredRoute, type SweepAxis, type SweepResult } from '../data/route'
import { planToProto, sweepFromProto } from '../proto/convert'
import { Breakdown, SweepAxes, SweepView } from './RouteSweep'
import SettingsGrid from './SettingsGrid'
import { activeAt, contains, type Zone } from '../data/zones'
import { metresBetween } from '../data/geo'
import type { Track } from '../data/tracks'
import { alongOf, atAlong, useRouteProfile } from '../lib/useRouteProfile'
import type { NodeClient } from '../lib/nodeClient'
import { Section } from './Inspector'
import './RouteSection.css'

interface Props {
  route: FlightRoute
  /** kg of fuel, or Wh. */
  unit: 'kg' | 'Wh'
  zones: Zone[]
  /** The threats marked with a reach, for the profile strip (step 4.3). */
  threats: Track[]
  client: NodeClient | null
  /** The node's clock, seconds, and its epoch in ms: a point's time is epoch ms. */
  time: number
  epochMs: number
  /** A stored route pointed at, to draw on the map; null when the pointer leaves it (step 4.3c). */
  onShowStored?: (r: StoredRoute | null) => void
  /** A better route its node found in flight (step 6.1), and the operator's Use or Reject on it. */
  proposal?: RouteProposal
  onDecide?: (use: boolean) => void
  /** The settings table and saved presets, for the order's grid and the breakdowns' units (step 4.4). */
  table?: RouteTable | null
  saved?: SavedPreset[]
  /** What a sweep plans: the asset, its B and the order's plan. Absent, nothing is swept. */
  order?: { assetId: string; to: { lat: number; lon: number }; plan: Plan }
  /** A swept route selected, to draw on the map; null when none. */
  onShowSwept?: (points: FlightPoint[] | null) => void
  /** Gives the order again with these settings over its plan: a person's. */
  onFly?: (settings: Record<string, number>) => void
}

/** "1:42" or "38 min". */
const duration = (s: number) => {
  const m = Math.round(s / 60)
  return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}` : `${m} min`
}

const amount = (x: number, unit: string) => (unit === 'kg' ? `${x.toFixed(x < 10 ? 1 : 0)} kg` : `${Math.round(x)} Wh`)

/**
 * One line of the options: its label, time, what it uses and what it keeps; in contested air first its seconds in a
 * threat's reach and the share of its time hidden from line-of-sight threats (step 4.3).
 */
function Line({
  label,
  cost,
  unit,
  note,
  chosen,
  contested,
  sight,
  stored,
  first,
  shown,
  onPoint,
  open,
  onToggle,
}: {
  label: string
  cost?: FlightCost
  unit: string
  note?: string
  chosen?: boolean
  contested: boolean
  sight: boolean
  /** A stored route's line: its note said as it is, and pointing at it draws it on the map. */
  stored?: boolean
  /** The first stored route: a hairline above it. */
  first?: boolean
  shown?: boolean
  onPoint?: (on: boolean) => void
  /** A click unfolds it to its breakdown (step 4.4). */
  open?: boolean
  onToggle?: () => void
}) {
  const point = onPoint ? { onMouseEnter: () => onPoint(true), onMouseLeave: () => onPoint(false) } : {}
  return (
    <div
      className={`route-opt${chosen ? ' route-opt--chosen' : ''}${stored ? ' route-opt--stored' : ''}${first ? ' route-opt--first' : ''}${shown ? ' route-opt--shown' : ''}${onToggle ? ' route-opt--folds' : ''}${open ? ' route-opt--open' : ''}`}
      role="row"
      aria-expanded={onToggle ? !!open : undefined}
      onClick={onToggle}
      {...point}
    >
      <span className="route-opt__label" role="cell" title={stored ? `${label}${note && cost ? ` · ${note}` : ''}` : undefined}>
        {label}
      </span>
      {cost ? (
        <>
          {contested && (
            <>
              <span className={`route-opt__num${cost.exposedS >= 0.5 ? ' route-opt__num--warn' : ''}`} role="cell" title="Seconds inside a threat's reach">
                {Math.round(cost.exposedS)} s
              </span>
              {sight && (
                <span className="route-opt__num" role="cell" title="Share of the time within line-of-sight threats' detection ranges the ground hides">
                  hid {Math.round(cost.hiddenShare * 100)}%
                </span>
              )}
            </>
          )}
          <span className="route-opt__num" role="cell">
            {duration(cost.timeS)}
          </span>
          <span className="route-opt__num" role="cell">
            {amount(cost.fuelUsed, unit)}
          </span>
          <span className="route-opt__num" role="cell">
            res {Math.round(cost.reserveAtB)}%
          </span>
        </>
      ) : (
        <span className="route-opt__note" role="cell">
          {stored ? note || 'No route' : note ? `Closed: ${note}` : 'No route'}
        </span>
      )}
    </div>
  )
}

const STRIP_H = 76
const PAD_TOP = 12
const PAD_BOTTOM = 12

/**
 * An order's route as its asset's node planned it (ROUTE_PLANNING_PLAN step 4.2): the chosen route and its options,
 * one dense line each, then its profile: the ground under it, the route's height, the wind at four heights, the
 * zones it passes at their levels while they are in force, and what is left as a thin line.
 */
export default function RouteSection({ route, unit, zones, threats, client, time, epochMs, onShowStored, proposal, onDecide, table = null, saved = [], order, onShowSwept, onFly }: Props) {
  const profile = useRouteProfile(client, route)
  // Step 4.4: which row is unfolded, and the sweep: its axes, its answer and the route selected.
  const [openRow, setOpenRow] = useState<string | null>(null)
  const [axes, setAxes] = useState<SweepAxis[]>([])
  const [sweep, setSweep] = useState<SweepResult | null>(null)
  const [running, setRunning] = useState(false)
  const [sweepError, setSweepError] = useState<string | null>(null)
  const [picked, setPicked] = useState<number | null>(null)
  const swept = useRef(onShowSwept)
  useEffect(() => {
    swept.current = onShowSwept
  })
  useEffect(() => () => swept.current?.(null), [])
  const pick = (i: number | null, from: SweepResult | null = sweep) => {
    setPicked(i)
    const r = i === null ? null : from?.routes[i]
    onShowSwept?.(r && r.points.length > 1 ? r.points : null)
  }
  const addAxis = (s: RouteSetting) => {
    if (axes.some((a) => a.setting === s.key)) return
    const kept = axes.length >= MAX_AXES ? axes.slice(1) : axes
    setAxes([...kept, newAxis(s, route.settingsUsed?.[s.key], kept)])
  }
  const run = () => {
    if (!client || !order || axes.length === 0) return
    setRunning(true)
    setSweepError(null)
    client
      .query({
        body: {
          case: 'planSweep',
          value: { assetId: order.assetId, to: { latDeg: order.to.lat, lonDeg: order.to.lon }, plan: planToProto(order.plan), axes: axes.map((a) => ({ ...a })) },
        },
      })
      .then((r) => {
        const got = r.sweep ? sweepFromProto(r.sweep) : null
        setSweep(got)
        pick(null, got)
      })
      .catch((e: unknown) => setSweepError(e instanceof Error ? e.message : 'The sweep failed'))
      .finally(() => setRunning(false))
  }
  const clearSweep = () => {
    setAxes([])
    setSweep(null)
    setSweepError(null)
    pick(null)
  }
  const fold = (key: string) => () => setOpenRow(openRow === key ? null : key)
  const breakdown = (key: string, cost?: FlightCost, binding?: Binding[]) =>
    openRow === key && cost ? (
      <div className="route-opts__unfold">
        <Breakdown cost={cost} binding={binding} unit={unit} table={table} />
      </div>
    ) : null
  const [shownStored, setShownStored] = useState<string | null>(null)
  const pointStored = (r: StoredRoute, on: boolean) => {
    setShownStored(on ? r.kind : null)
    onShowStored?.(on ? r : null)
  }
  // Nothing left drawn once the section goes (another order selected).
  const showRef = useRef(onShowStored)
  useEffect(() => {
    showRef.current = onShowStored
  })
  useEffect(() => () => showRef.current?.(null), [])
  const box = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(260)
  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(() => setWidth(Math.max(120, el.clientWidth)))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  const pts = route.points
  const along = alongOf(route)
  const length = along[along.length - 1] || 1
  const ground = profile?.ground ?? []
  const top = Math.max(...pts.map((p) => p.altM), ...ground.map((g) => g.m), ...pts.map((p) => p.minSafeAltM ?? 0), 100) * 1.12
  const h = STRIP_H - PAD_TOP - PAD_BOTTOM
  const x = (m: number) => (m / length) * width
  const y = (alt: number) => PAD_TOP + h - (Math.max(0, alt) / top) * h
  // Against a full load: what is left at B over the share of a full load that is.
  const lastLeft = pts[pts.length - 1]?.fuelLeft ?? 0
  const full = route.cost && route.cost.reserveAtB > 0 ? (lastLeft * 100) / route.cost.reserveAtB : (pts[0]?.fuelLeft ?? 0)
  const fuelY = (left: number) => PAD_TOP + h - (full > 0 ? (left / full) * h : 0)
  // The zones it passes, as blocks over the stretch it is inside each, from floor to ceiling, while in force.
  const blocks = zones.flatMap((z) => {
    const n = 120
    const out: { z: Zone; from: number; to: number }[] = []
    let start: number | null = null
    for (let k = 0; k <= n; k++) {
      const m = (k / n) * length
      const p = atAlong(route, along, m)
      const inForce = activeAt(z, (p.timeMs - epochMs) / 1000)
      const inside = inForce && contains(z, p.lat, p.lon)
      if (inside && start === null) start = m
      if ((!inside || k === n) && start !== null) {
        out.push({ z, from: start, to: inside ? m : m - length / n })
        start = null
      }
    }
    return out
  })
  // Each threat's reach (and the planner's buffer) as a hairline block over the stretch inside it, from the ground to
  // its ceiling.
  const buffer = route.settingsUsed?.threat_buffer ?? 0
  const reaches = threats.flatMap((t) => {
    const n = 120
    const out: { t: Track; from: number; to: number }[] = []
    let start: number | null = null
    for (let k = 0; k <= n; k++) {
      const m = (k / n) * length
      const p = atAlong(route, along, m)
      const inside = metresBetween(p.lat, p.lon, t.lat, t.lon) <= (t.threatRangeM ?? 0) + buffer
      if (inside && start === null) start = m
      if ((!inside || k === n) && start !== null) {
        out.push({ t, from: start, to: inside ? m : m - length / n })
        start = null
      }
    }
    return out
  })
  const contested = route.preset.startsWith('contested') || !!route.cost?.exposedS || reaches.length > 0
  // Hidden is worth a column only where a threat sees by line of sight.
  const sight = contested && threats.some((t) => t.lineOfSight)
  const zoneTop = (z: Zone) => (z.ceiling?.ref === 'msl' ? z.ceiling.m : top)
  const zoneFloor = (z: Zone) => (z.floor?.ref === 'msl' ? z.floor.m : 0)
  // The ground where it is held, a run at a time: nothing drawn where it isn't.
  const runs: { alongM: number; m: number }[][] = []
  for (const g of ground) {
    const run = runs[runs.length - 1]
    const gap = run && g.alongM - run[run.length - 1].alongM > (length / 160) * 3
    if (!run || gap) runs.push([g])
    else run.push(g)
  }
  const bottom = PAD_TOP + h
  const groundPath = runs
    .filter((r) => r.length > 1)
    .map((r) => `M${x(r[0].alongM).toFixed(1)} ${bottom} ${r.map((g) => `L${x(g.alongM).toFixed(1)} ${y(g.m).toFixed(1)}`).join(' ')} L${x(r[r.length - 1].alongM).toFixed(1)} ${bottom} Z`)
    .join(' ')
  // The ground near a point along, if held.
  const groundAt = (m: number) => {
    let best: { alongM: number; m: number } | null = null
    for (const g of ground) if (!best || Math.abs(g.alongM - m) < Math.abs(best.alongM - m)) best = g
    return best && Math.abs(best.alongM - m) < length / 40 ? best.m : null
  }
  const routePath = pts.map((p, i) => `${i ? 'L' : 'M'}${x(along[i]).toFixed(1)} ${y(p.altM).toFixed(1)}`).join(' ')
  const fuelPath = full > 0 ? pts.map((p, i) => `${i ? 'L' : 'M'}${x(along[i]).toFixed(1)} ${fuelY(p.fuelLeft ?? 0).toFixed(1)}`).join(' ') : ''
  const arrive = pts[pts.length - 1]
  const left = arrive ? Math.round((arrive.timeMs - epochMs) / 1000 - time) : 0
  return (
    <Section title="Route">
      <div className="route">
        {/* A better route found in flight (step 6.1), first: what it changes and saves, then Use and Reject. It is
            drawn dashed on the map while the order is selected. */}
        {proposal && (
          <div className="route-prop" role="group" aria-label="Proposal" title={proposal.cutOff ? 'Found while cut off from every operator' : undefined}>
            <span className="route-prop__label">{proposal.label}</span>
            <span className="route-prop__saving">{proposal.saving}</span>
            <button className="route-prop__decide route-prop__decide--use" onClick={() => onDecide?.(true)}>
              Use
            </button>
            <button className="route-prop__decide" onClick={() => onDecide?.(false)}>
              Reject
            </button>
          </div>
        )}
        {order && table && (
          <details className="route-settings">
            <summary title="The settings this order was planned with. Right-click a number's name to sweep it">Settings</summary>
            <SettingsGrid plan={order.plan} table={table} saved={saved} onSweep={addAxis} />
          </details>
        )}
        {axes.length > 0 && <SweepAxes axes={axes} table={table} running={running} onChange={setAxes} onRun={run} onClear={clearSweep} />}
        {running && <div className="route__note busy">Sweeping {axes.reduce((n, a) => n * a.steps, 1)} points…</div>}
        {sweepError && <div className="route__note route__note--warn">{sweepError}</div>}
        {sweep && !running && (
          <SweepView
            axes={axes.filter((a) => [...sweep.routes, ...sweep.dominated].some((o) => a.setting in o.settings))}
            result={sweep}
            unit={unit}
            contested={contested}
            table={table}
            selected={picked}
            onSelect={(i) => pick(i)}
            onFly={onFly ? (o: FlightOption) => onFly(o.settings) : undefined}
          />
        )}
        {!sweep && (
        <div className={`route-opts${contested ? (sight ? ' route-opts--sight' : ' route-opts--contested') : ''}`} role="table" aria-label="Route options">
          <Line label={route.settingsUsed?.arrive_at ? 'On time' : 'Best'} cost={route.cost} unit={unit} chosen contested={contested} sight={sight} open={openRow === 'best'} onToggle={route.cost ? fold('best') : undefined} />
          {breakdown('best', route.cost, route.binding)}
          {(route.options ?? []).map((o) => (
            <Fragment key={o.label}>
              <Line label={o.label} cost={o.cost} unit={unit} note={o.note} contested={contested} sight={sight} open={openRow === o.label} onToggle={o.cost ? fold(o.label) : undefined} />
              {breakdown(o.label, o.cost, o.binding)}
            </Fragment>
          ))}
          {/* The ways out from B (step 4.3c), under a hairline: pointing at one draws it on the map. */}
          {(route.stored ?? []).map((r, i) => (
            <Line
              key={r.kind}
              label={`${r.kind === 'back' ? 'Back' : 'Lost link'}${r.to ? ` · ${r.to}` : ''}`}
              cost={r.cost}
              unit={unit}
              note={r.note}
              contested={contested}
              sight={sight}
              stored
              shown={shownStored === r.kind}
              first={i === 0}
              onPoint={r.points.length > 1 ? (on) => pointStored(r, on) : undefined}
            />
          ))}
        </div>
        )}
        {route.note && <div className="route__note">{route.note}</div>}
        <div ref={box}>
        <svg className="route-profile" width={width} height={STRIP_H} role="img" aria-label="Route profile">
          {groundPath && <path className="route-profile__ground" d={groundPath} />}
          {blocks.map((b, i) => (
            <rect
              key={i}
              className={`route-profile__zone route-profile__zone--${b.z.kind}`}
              x={x(b.from)}
              y={y(zoneTop(b.z))}
              width={Math.max(1, x(b.to) - x(b.from))}
              height={Math.max(1, y(zoneFloor(b.z)) - y(zoneTop(b.z)))}
            >
              <title>{b.z.name}</title>
            </rect>
          ))}
          {reaches.map((r, i) => {
            const ceiling = r.t.threatCeilingM ? (r.t.threatCeilingRef === 'agl' ? r.t.threatCeilingM + (groundAt((r.from + r.to) / 2) ?? 0) : r.t.threatCeilingM) : top
            return (
              <rect
                key={`t${i}`}
                className="route-profile__threat"
                x={x(r.from)}
                y={y(Math.min(ceiling, top))}
                width={Math.max(1, x(r.to) - x(r.from))}
                height={Math.max(1, bottom - y(Math.min(ceiling, top)))}
              >
                <title>{`${r.t.name}: reach`}</title>
              </rect>
            )
          })}
          {(profile?.wind ?? []).filter((w) => (groundAt(w.alongM) ?? -Infinity) < w.altM).map((w, i) => (
            <Barb key={i} x={x(w.alongM)} y={y(w.altM)} east={w.east} north={w.north} />
          ))}
          {fuelPath && <path className="route-profile__fuel" d={fuelPath} />}
          <path className="route-profile__route" d={routePath} />
          {pts.slice(1, -1).map((p, i) => (
            <circle key={i} className="route-profile__point" cx={x(along[i + 1])} cy={y(p.altM)} r={2}>
              <title>{p.why}</title>
            </circle>
          ))}
          <text className="route-profile__axis" x={2} y={9}>
            {Math.round(top / 100) * 100} m
          </text>
          <text className="route-profile__axis" x={width - 2} y={STRIP_H - 2} textAnchor="end">
            {length >= 10_000 ? `${Math.round(length / 1000)} km` : `${(length / 1000).toFixed(1)} km`}
            {arrive && left > 0 ? ` · ${duration(left)}` : ''}
          </text>
        </svg>
        </div>
        <div className="route__source">
          {[route.forecastRun || 'Still air', route.modelSource].filter(Boolean).join(' · ')}
        </div>
        {route.dataUsed && route.dataUsed.length > 0 && (
          <div className="route__source" title={route.dataUsed.map((d) => `${d.version}, revision ${d.revision}, signed by ${d.madeBy}`).join(' / ')}>
            {`Data  ${route.dataUsed.map((d) => `${d.version} r${d.revision}`).join(' · ')}`}
          </div>
        )}
      </div>
    </Section>
  )
}

/** A wind barb, north up, the staff pointing where the wind comes from: a half feather 5 kt, a feather 10, a pennant 50. */
function Barb({ x, y, east, north }: { x: number; y: number; east: number; north: number }) {
  const kt = Math.hypot(east, north) / 0.514444
  if (kt < 2.5) return <circle className="route-profile__calm" cx={x} cy={y} r={1.5} />
  // Toward where it blows from.
  const from = Math.atan2(-east, -north)
  const len = 11
  const dx = Math.sin(from)
  const dy = -Math.cos(from)
  const tip = { x: x + dx * len, y: y + dy * len }
  // Feathers on the clockwise side, along the staff from its tip.
  const fx = Math.sin(from + Math.PI / 2) * 4
  const fy = -Math.cos(from + Math.PI / 2) * 4
  let rest = Math.round(kt / 5) * 5
  const parts: string[] = [`M${x} ${y}L${tip.x} ${tip.y}`]
  let at = 0
  const along = (d: number) => ({ x: tip.x - dx * d, y: tip.y - dy * d })
  while (rest >= 50) {
    const a = along(at)
    const b = along(at + 3)
    parts.push(`M${a.x} ${a.y}L${a.x + fx} ${a.y + fy}L${b.x} ${b.y}Z`)
    at += 4
    rest -= 50
  }
  while (rest >= 10) {
    const a = along(at)
    parts.push(`M${a.x} ${a.y}L${a.x + fx} ${a.y + fy}`)
    at += 2.5
    rest -= 10
  }
  if (rest >= 5) {
    const a = along(at || 2.5)
    parts.push(`M${a.x} ${a.y}L${a.x + fx / 2} ${a.y + fy / 2}`)
  }
  return (
    <path className="route-profile__barb" d={parts.join('')}>
      <title>{Math.round(kt)} kt</title>
    </path>
  )
}
