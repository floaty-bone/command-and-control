import { useRef } from 'react'
import Select from './Select'
import { fieldById, legendText, LEVELS } from '../map/weather/wxFields'
import type { WeatherSettings } from '../lib/useWeather'
import './WeatherStrip.css'

const HOUR = 3_600_000
const pad = (n: number) => String(n).padStart(2, '0')
const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

interface ControlsProps {
  settings: WeatherSettings
  onChange: (change: Partial<WeatherSettings>) => void
  /** The models held, by name. */
  models: string[]
  /** The model drawn: the chosen one if held, else the first held. */
  model: string | null
  /** The selected asset's height, metres above sea level, and its name, marked on the level it is nearest. */
  asset: { altM: number; name: string } | null
}

/**
 * The weather's own controls in the map strip, shown only while weather is drawn: which model (when more than one
 * is held) and at what height.
 */
export function WeatherControls({ settings, onChange, models, model, asset }: ControlsProps) {
  const nearest = asset ? LEVELS.reduce((best, l) => (l.m > 0 && Math.abs(l.m - asset.altM) < Math.abs(best.m - asset.altM) ? l : best), LEVELS[1]) : null
  return (
    <>
      {models.length > 1 && (
        <div className="segmented" role="group" aria-label="Weather model">
          {models.map((m) => (
            <button key={m} className="btn" aria-pressed={m === model} onClick={() => onChange({ model: m })}>
              {m}
            </button>
          ))}
        </div>
      )}
      {models.length > 1 && <span className="app__map-controls-divider" />}
      <Select
        className="wx-level"
        title="Weather at height"
        value={String(settings.levelM)}
        options={LEVELS.map((l) => ({ value: String(l.m), label: nearest === l && asset ? `${l.label} · ${asset.name}` : l.label }))}
        onChange={(v) => onChange({ levelM: Number(v) })}
      />
      <span className="app__map-controls-divider" />
    </>
  )
}

interface TimeProps {
  /** Now, ms. */
  nowMs: number
  /** The hours the drawn run holds, ms; null before any. */
  span: [number, number] | null
  settings: WeatherSettings
  onChange: (change: Partial<WeatherSettings>) => void
  /** "GFS 06Z", what is drawn. */
  source: string
}

/**
 * The weather's time scale along the map's bottom edge, shown only while weather is drawn (WEATHER_PLAN.md step
 * 2): hour ticks over the forecast held, now as a thin bright line, the time shown in the accent. Click or drag to
 * choose an hour; `[` and `]` step one, with Shift three, `Home` comes back to now. Only the weather moves in time:
 * the assets and tracks stay at now. The field's scale sits at its right end.
 */
export function WeatherTime({ nowMs, span, settings, onChange, source }: TimeProps) {
  const scale = useRef<HTMLDivElement>(null)
  const shownMs = nowMs + settings.offsetH * HOUR
  const def = fieldById(settings.field)
  // From an hour before now (a run's past hours) to the last held.
  const start = Math.floor(nowMs / HOUR) * HOUR - HOUR
  const end = span ? Math.max(span[1], start + 6 * HOUR) : start + 48 * HOUR
  const x = (t: number) => `${(((t - start) / (end - start)) * 100).toFixed(3)}%`
  const pick = (clientX: number) => {
    const r = scale.current?.getBoundingClientRect()
    if (!r) return
    const t = start + ((clientX - r.left) / r.width) * (end - start)
    const h = Math.round((t - nowMs) / HOUR)
    const max = Math.floor((end - nowMs) / HOUR)
    onChange({ offsetH: Math.max(-1, Math.min(max, h)) })
  }
  const ticks: { t: number; day: string | null }[] = []
  for (let t = start + HOUR; t <= end; t += HOUR) {
    const d = new Date(t)
    ticks.push({ t, day: d.getHours() === 0 ? `${DAYS[d.getDay()]} ${pad(d.getDate())}` : null })
  }
  const shown = new Date(shownMs)
  const ahead = settings.offsetH === 0 ? 'now' : `${settings.offsetH > 0 ? '+' : '−'}${Math.abs(settings.offsetH)} h`
  const held = !span || (shownMs >= span[0] - HOUR / 2 && shownMs <= span[1])
  return (
    <div className="wx-time" role="group" aria-label="Weather time">
      <span className="wx-time__label" data-tone={held ? undefined : 'caution'}>
        Weather at {pad(shown.getHours())}:{pad(shown.getMinutes())} · {ahead}
        {held ? '' : ' · not held'}
        <span className="wx-time__source">{source}</span>
      </span>
      <div
        ref={scale}
        className="wx-time__scale"
        role="slider"
        tabIndex={0}
        aria-label="Weather hour"
        aria-valuemin={-1}
        aria-valuemax={Math.floor((end - nowMs) / HOUR)}
        aria-valuenow={settings.offsetH}
        aria-valuetext={ahead}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId)
          pick(e.clientX)
        }}
        onPointerMove={(e) => e.buttons === 1 && pick(e.clientX)}
      >
        {span && <span className="wx-time__held" style={{ left: x(Math.max(span[0], start)), width: `calc(${x(span[1])} - ${x(Math.max(span[0], start))})` }} />}
        {ticks.map(({ t, day }) => (
          <span key={t} className={day ? 'wx-time__tick wx-time__tick--day' : 'wx-time__tick'} style={{ left: x(t) }}>
            {day && <span className="wx-time__day">{day}</span>}
          </span>
        ))}
        <span className="wx-time__now" style={{ left: x(nowMs) }} />
        <span className="wx-time__shown" style={{ left: x(shownMs) }} />
      </div>
      {def && (
        <div className="wx-legend" title={def.derived ? `${def.label}, derived from the model's fields` : def.label}>
          <span className="wx-legend__name">
            {def.label}
            {def.derived ? ' · derived' : ''}
          </span>
          <span className="wx-legend__bar" style={{ background: gradient(def) }} />
          <span className="wx-legend__values">
            {def.legend.map((v) => (
              <span key={v}>{legendText(v)}</span>
            ))}
          </span>
          <span className="wx-legend__unit">{def.unit}</span>
        </div>
      )}
    </div>
  )
}

/** The field's colours across its legend: its first value to its second over the bar's first half, the second to the
 * third over the rest, so the three values sit at its ends and middle. Never quite clear, so the bar still reads. */
function gradient(def: NonNullable<ReturnType<typeof fieldById>>): string {
  const [lo, mid, hi] = def.legend
  const stops: string[] = []
  for (let k = 0; k <= 12; k++) {
    const v = k <= 6 ? lo + ((mid - lo) * k) / 6 : mid + ((hi - mid) * (k - 6)) / 6
    const [r, g, b, a] = def.color(v)
    stops.push(`rgba(${r}, ${g}, ${b}, ${Math.max(0.1, a / 255).toFixed(2)}) ${((k / 12) * 100).toFixed(0)}%`)
  }
  return `linear-gradient(to right, ${stops.join(', ')})`
}
