import { useEffect, useMemo, useState } from 'react'
import type { NodeClient } from '../lib/nodeClient'
import type { WeatherSample } from '../gen/c2/v1alpha/api_pb'
import { timestampMs } from '@bufbuild/protobuf/wkt'
import { LEVELS } from '../map/weather/wxFields'
import { InspectorHead, Section } from './Inspector'
import './SoundingDetail.css'

const HOUR = 3_600_000
const KT = 1.943_844
const HOURS = 24
/** Asked again this often while some of it isn't held yet: it fills in as the tiles arrive. */
const RETRY_MS = 10_000
/** And this often anyway, for the next run. */
const REFRESH_MS = 600_000

/** One model's answer at one height or hour, read into what the panel shows. */
interface Reading {
  model: string
  runMs: number
  /** Where the wind blows from, degrees true, and how hard, m/s; NaN where not given. */
  fromDeg: number
  mps: number
  gustMps: number
  tempC: number
  rh: number
  /** Icing and thunderstorm grades 0–3, turbulence in EDR. */
  ice: number
  edr: number
  cloudPct: number
  ceilM: number
  rainMmH: number
  orogM: number
}

function read(s: WeatherSample, surface: boolean): Reading {
  const v = (k: string) => s.values[k] ?? NaN
  const [u, w] = surface ? [v('u10'), v('v10')] : [v('u'), v('v')]
  return {
    model: s.model,
    runMs: s.runTime ? timestampMs(s.runTime) : 0,
    fromDeg: (((Math.atan2(u, w) * 180) / Math.PI + 180) % 360 + 360) % 360,
    mps: Math.hypot(u, w),
    gustMps: v('gust'),
    tempC: (surface ? v('t2') : v('t')) - 273.15,
    rh: v('rh'),
    ice: v('ice'),
    edr: v('edr'),
    cloudPct: surface ? v('tcc') : v('cc'),
    ceilM: v('ceil'),
    rainMmH: v('prate'),
    orogM: v('orog'),
  }
}

const fin = (n: number) => Number.isFinite(n)
const windText = (r: Reading) => (fin(r.mps) ? `${String(Math.round(r.fromDeg) % 360).padStart(3, '0')}° ${Math.round(r.mps * KT)}` : '—')
const tempText = (c: number) => (fin(c) ? `${c > -0.5 ? '+' : '−'}${Math.abs(Math.round(c))}` : '—')
const GRADE = ['', 'light', 'moderate', 'severe']
/** What bears on flying at a height: icing and turbulence by their grades, else cloud. */
function hazardText(r: Reading, surface = false): { text: string; tone?: 'warn' | 'alarm' } {
  if (surface) {
    const c = r.cloudPct
    const cover = !fin(c) ? '' : c >= 93.75 ? 'OVC' : c >= 56.25 ? 'BKN' : c >= 31.25 ? 'SCT' : c >= 12.5 ? 'FEW' : ''
    const base = cover && fin(r.ceilM) && r.ceilM < 20_000 ? ` ${(Math.round(r.ceilM / 50) * 50).toLocaleString('en-GB')} m` : ''
    return { text: cover + base }
  }
  const parts: string[] = []
  let worst = 0
  const ice = fin(r.ice) ? Math.round(r.ice) : 0
  if (ice > 0) {
    parts.push(`${GRADE[Math.min(3, ice)]} ice`)
    worst = Math.max(worst, ice)
  }
  const turb = !fin(r.edr) ? 0 : r.edr >= 0.34 ? 3 : r.edr >= 0.22 ? 2 : r.edr >= 0.15 ? 1 : 0
  if (turb > 0) {
    parts.push(`${GRADE[turb]} turb`)
    worst = Math.max(worst, turb)
  }
  if (!parts.length && fin(r.cloudPct) && r.cloudPct >= 50) parts.push('in cloud')
  const text = parts.join(' · ')
  return { text: text ? text[0].toUpperCase() + text.slice(1) : '', tone: worst >= 3 ? 'alarm' : worst >= 2 ? 'warn' : undefined }
}

/** Whether a second model says something different enough to be shown beside the first. */
const differs = (a: Reading, b: Reading) => {
  if (!fin(a.mps) || !fin(b.mps)) return false
  const dDir = Math.abs((((a.fromDeg - b.fromDeg) % 360) + 540) % 360 - 180)
  return Math.abs(a.mps - b.mps) * KT >= 5 || (dDir >= 30 && Math.max(a.mps, b.mps) * KT >= 8) || Math.abs(a.tempC - b.tempC) >= 2
}

const utcHour = (ms: number) => `${String(new Date(ms).getUTCHours()).padStart(2, '0')}Z`
const runText = (r: Reading, timeMs: number) => {
  const h = Math.round((timeMs - r.runMs) / HOUR)
  return `${r.model} ${utcHour(r.runMs)} · +${h} h`
}
const where = (lat: number, lon: number) => `${Math.abs(lat).toFixed(4)}° ${lat >= 0 ? 'N' : 'S'} ${Math.abs(lon).toFixed(4)}° ${lon >= 0 ? 'E' : 'W'}`

/**
 * The right panel for a point on the map with weather drawn (WEATHER_PLAN.md step 6): its sounding, a compact column
 * from the surface to FL300 at the time the map shows, one line a level, and the next 24 hours at the surface as
 * three small rows (wind, cloud base, rain). Read from what the node holds on board (`WeatherAt`), as its planner
 * reads it; the model the map draws first, the other beside it where they differ.
 */
export default function SoundingDetail({
  lat,
  lon,
  client,
  timeMs,
  nowMs,
  model,
  asset,
}: {
  lat: number
  lon: number
  client: NodeClient | null
  /** The time the map's weather is drawn for; the column is read then. */
  timeMs: number
  /** Now, to the ten minutes: the meteogram's first hour. */
  nowMs: number
  /** The model the map draws, shown first. */
  model: string
  /** The asset last selected: its height marked on the column, its limits on the wind. */
  asset: { name: string; altM: number; windMs: number | null; gustMs: number | null } | null
}) {
  const [column, setColumn] = useState<WeatherSample[] | null>(null)
  const [hours, setHours] = useState<WeatherSample[] | null>(null)
  const [failed, setFailed] = useState<string | null>(null)
  const [tick, setTick] = useState(0)
  const startMs = Math.floor(nowMs / HOUR) * HOUR

  useEffect(() => {
    if (!client) return
    let gone = false
    const at = (altM: number, t: number) => ({ latDeg: lat, lonDeg: lon, altM, timeMs: BigInt(Math.round(t)) })
    Promise.all([
      client.query({ body: { case: 'weatherAt', value: { points: LEVELS.map((l) => at(l.m, timeMs)) } } }),
      client.query({ body: { case: 'weatherAt', value: { points: Array.from({ length: HOURS + 1 }, (_, h) => at(0, startMs + h * HOUR)) } } }),
    ])
      .then(([c, h]) => {
        if (gone) return
        setColumn(c.weather)
        setHours(h.weather)
        setFailed(null)
      })
      .catch((e: Error) => !gone && setFailed(e.message))
    return () => {
      gone = true
    }
  }, [client, lat, lon, timeMs, startMs, tick])

  // Asked again while some of it is not held yet (a fetch is under way), and every ten minutes for a new run.
  // The models with levels: the radar networks and the surface-only grids answer too, but say nothing aloft.
  const models = useMemo(() => [...new Set((column ?? []).filter((s) => !s.why && 'u' in s.values).map((s) => s.model))], [column])
  const missing = !!column?.some((s) => s.why === 'Not held') || !!failed
  // Hours not in yet, as while a run is still being fetched: asked again each minute.
  const short = !!hours?.some((s) => models.includes(s.model) && s.why)
  useEffect(() => {
    const t = setTimeout(() => setTick((n) => n + 1), missing ? RETRY_MS : short ? 60_000 : REFRESH_MS)
    return () => clearTimeout(t)
  }, [missing, short, tick])

  const [chosen, setChosen] = useState<string | null>(null)
  const first = chosen && models.includes(chosen) ? chosen : models.includes(model) ? model : (models[0] ?? model)
  const second = models.find((m) => m !== first) ?? null

  // The column, one line a level: the first model's reading, the second's where it differs.
  const levels = useMemo(() => {
    if (!column) return []
    const of = (m: string | null, i: number) => {
      if (!m) return null
      const s = column.filter((x) => x.model === m)[i]
      return s && !s.why ? read(s, LEVELS[i].m === 0) : null
    }
    return LEVELS.map((l, i) => ({ level: l, a: of(first, i), b: of(second, i) }))
  }, [column, first, second])
  const ground = levels[0]?.a?.orogM
  // Levels under the ground read the model's lowest level: left out, as a sounding starts at the surface.
  const shown = levels.filter((r) => r.level.m === 0 || !fin(ground ?? NaN) || r.level.m > (ground ?? 0) + 50)
  const markAt = asset ? shown.reduce((best, r) => (Math.abs(r.level.m - asset.altM) < Math.abs(best.level.m - asset.altM) ? r : best), shown[0])?.level.m : null

  const why = column && !models.length ? (column.some((s) => s.why === 'Not held') ? 'No forecast here yet: fetching' : 'No forecast for this hour') : null
  const surface = levels[0]?.a ?? null

  return (
    <aside className="inspector">
      <InspectorHead
        icon={
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden className="sounding__icon">
            <circle cx="5" cy="5" r="4" fill="none" stroke="currentColor" strokeWidth="1.2" />
            <circle cx="5" cy="5" r="1.2" fill="currentColor" />
          </svg>
        }
        name={where(lat, lon)}
        sub="Sounding"
      />
      <Section
        title="Sounding"
        tools={
          second && (
            <span className="segmented sounding__models" role="radiogroup" aria-label="Model">
              {[first, second].sort().map((m) => (
                <button key={m} className="btn" role="radio" aria-checked={m === first} aria-pressed={m === first} onClick={() => setChosen(m)}>
                  {m}
                </button>
              ))}
            </span>
          )
        }
      >
        {failed ? (
          <p className="sounding__note">{failed}</p>
        ) : !column ? (
          <p className="sounding__note busy">Reading…</p>
        ) : why ? (
          <p className="sounding__note">{why}</p>
        ) : (
          <>
            {surface && <div className="sounding__run">{runText(surface, timeMs)} · valid {utcHour(timeMs)}{fin(ground ?? NaN) ? ` · ground ${Math.round(ground!).toLocaleString('en-GB')} m` : ''}</div>}
            <div className="sounding__table" role="table" aria-label="Sounding">
              <div className="sounding__row sounding__row--head" role="row">
                <span>Level</span>
                <span>Wind kt</span>
                <span className="sounding__num">°C</span>
                <span className="sounding__num">RH</span>
                <span />
              </div>
              {[...shown].reverse().map(({ level, a, b }) => {
                if (!a) return null
                const hz = hazardText(a, level.m === 0)
                const marked = level.m === markAt
                // Past the asset's limits only where it flies: its own level, and the surface's gust.
                const over = marked && !!asset?.windMs && fin(a.mps) && a.mps > asset.windMs
                const gusty = level.m === 0 && !!asset?.gustMs && fin(a.gustMps) && a.gustMps > asset.gustMs
                return (
                  <div key={level.m} className={`sounding__level${marked ? ' sounding__level--marked' : ''}`} role="row">
                    <div className="sounding__row">
                      <span className="sounding__height">{level.label}</span>
                      <span className={`sounding__wind${over ? ' sounding__wind--over' : ''}`}>
                        {fin(a.mps) && (
                          <svg className="sounding__arrow" viewBox="0 0 10 10" aria-hidden style={{ transform: `rotate(${(a.fromDeg + 180) % 360}deg)` }}>
                            <path d="M5 1 L8 6 H6 V9 H4 V6 H2 Z" fill="currentColor" />
                          </svg>
                        )}
                        {windText(a)}
                      </span>
                      <span className="sounding__num">{tempText(a.tempC)}</span>
                      <span className="sounding__num">{fin(a.rh) ? Math.round(a.rh) : ''}</span>
                      <span
                        className={`sounding__hazard${hz.tone ? ` sounding__hazard--${hz.tone}` : ''}`}
                        title={[level.m === 0 && fin(a.gustMps) ? `Gust ${Math.round(a.gustMps * KT)} kt` : '', hz.text].filter(Boolean).join(' · ') || undefined}
                      >
                        {level.m === 0 && fin(a.gustMps) && <span className={`sounding__gust${gusty ? ' sounding__wind--over' : ''}`}>Gust {Math.round(a.gustMps * KT)}{hz.text ? ' · ' : ''}</span>}
                        {hz.text}
                        {marked && <span className="sounding__mark">{asset!.name}</span>}
                      </span>
                    </div>
                    {b && differs(a, b) && (
                      <div className="sounding__row sounding__row--other">
                        <span className="sounding__height">{b.model}</span>
                        <span className="sounding__wind">{windText(b)}</span>
                        <span className="sounding__num">{tempText(b.tempC)}</span>
                        <span className="sounding__num">{fin(b.rh) ? Math.round(b.rh) : ''}</span>
                        <span className="sounding__hazard">{hazardText(b, level.m === 0).text}</span>
                      </div>
                    )}
                  </div>
                )
              })}
            </div>
          </>
        )}
      </Section>
      {hours && !why && <Meteogram samples={hours.filter((s) => s.model === first)} startMs={startMs} timeMs={timeMs} limits={asset} />}
    </aside>
  )
}

/** One row of the meteogram: its label, a sparkline across the hours, and its worst value. */
function Spark({ label, values, max, line, bars, limit, worst, timeX }: { label: string; values: number[]; max: number; line?: number[]; bars?: boolean; limit?: number | null; worst: string; timeX: number | null }) {
  const W = 100
  const H = 16
  const n = values.length
  const x = (i: number) => (n > 1 ? (i / (n - 1)) * W : 0)
  const y = (v: number) => H - 1 - (Math.min(v, max) / max) * (H - 2)
  const path = (vs: number[]) =>
    vs
      .map((v, i) => (fin(v) ? `${i === 0 || !fin(vs[i - 1]) ? 'M' : 'L'}${x(i).toFixed(2)} ${y(v).toFixed(2)}` : ''))
      .join(' ')
  return (
    <div className="meteo__row">
      <span className="meteo__label">{label}</span>
      <svg className="meteo__spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden>
        {limit != null && limit < max && <line className="meteo__limit" x1="0" x2={W} y1={y(limit)} y2={y(limit)} vectorEffect="non-scaling-stroke" />}
        {timeX != null && <line className="meteo__now" x1={timeX * W} x2={timeX * W} y1="0" y2={H} vectorEffect="non-scaling-stroke" />}
        {bars
          ? values.map((v, i) => (fin(v) && v >= 0.05 ? <rect key={i} className="meteo__bar" x={x(i) - 1.2} width="2.4" y={y(v)} height={H - 1 - y(v)} /> : null))
          : <path className="meteo__line" d={path(values)} vectorEffect="non-scaling-stroke" />}
        {line && <path className="meteo__line meteo__line--second" d={path(line)} vectorEffect="non-scaling-stroke" />}
      </svg>
      <span className="meteo__value">{worst}</span>
    </div>
  )
}

/** The next 24 hours at the surface: wind with its gust, cloud base and rain, one sparkline row each. */
function Meteogram({ samples, startMs, timeMs, limits }: { samples: WeatherSample[]; startMs: number; timeMs: number; limits: { windMs: number | null; gustMs: number | null } | null }) {
  const r = samples.map((s) => (s.why ? null : read(s, true)))
  if (!r.some(Boolean)) return null
  const get = (f: (x: Reading) => number) => r.map((x) => (x ? f(x) : NaN))
  const wind = get((x) => x.mps * KT)
  const gust = get((x) => x.gustMps * KT)
  const ceil = get((x) => (fin(x.ceilM) && x.ceilM < 20_000 ? x.ceilM : NaN))
  const rain = get((x) => x.rainMmH)
  const top = (vs: number[]) => Math.max(0, ...vs.filter(fin))
  const windMax = Math.max(20, top(gust), top(wind)) * 1.05
  const low = (vs: number[]) => {
    const f = vs.filter(fin)
    return f.length ? Math.min(...f) : NaN
  }
  const timeX = timeMs >= startMs && timeMs <= startMs + HOURS * HOUR ? (timeMs - startMs) / (HOURS * HOUR) : null
  const ticks = [0, 12, 24].map((h) => utcHour(startMs + h * HOUR))
  return (
    <Section title="Next 24 h">
      <div className="meteo">
        <Spark label="Wind" values={wind} line={gust} max={windMax} limit={limits?.gustMs != null ? limits.gustMs * KT : null} worst={`${Math.round(top(wind))} G${Math.round(top(gust))} kt`} timeX={timeX} />
        <Spark label="Cloud base" values={ceil.map((c) => (fin(c) ? Math.min(c, 3000) : NaN))} max={3000} worst={fin(low(ceil)) ? `${Math.round(low(ceil)).toLocaleString('en-GB')} m` : 'None'} timeX={timeX} />
        <Spark label="Rain" values={rain} max={Math.max(2, top(rain))} bars worst={top(rain) >= 0.05 ? `${top(rain).toFixed(1)} mm/h` : 'None'} timeX={timeX} />
        <div className="meteo__row meteo__row--ticks" aria-hidden>
          <span />
          <span className="meteo__ticks">
            {ticks.map((t, i) => (
              <span key={i}>{t}</span>
            ))}
          </span>
          <span />
        </div>
      </div>
    </Section>
  )
}
