import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { fieldById, LEVELS, rampAt } from '../map/weather/wxFields'
import type { WeatherSettings } from '../lib/useWeather'
import './WeatherStrip.css'

const HOUR = 3_600_000
const pad = (n: number) => String(n).padStart(2, '0')
const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']

interface ControlsProps {
  settings: WeatherSettings
  onChange: (change: Partial<WeatherSettings>) => void
  /** The selected asset's height, metres above sea level, and its name, marked on the level it is nearest. */
  asset: { altM: number; name: string } | null
}

/**
 * The weather's own controls in the map strip, shown only while weather is drawn: at what height, and the probe.
 * The model is chosen in the Layers menu.
 */
export function WeatherControls({ settings, onChange, asset }: ControlsProps) {
  return (
    <>
      <AltitudeField value={settings.levelM} onChange={(m) => onChange({ levelM: m })} asset={asset} />
      <button
        className="btn btn--quiet wx-probe-toggle"
        aria-pressed={settings.probe}
        title="Readout at the pointer"
        onClick={() => onChange({ probe: !settings.probe })}
      >
        Probe
      </button>
      <span className="app__map-controls-divider" />
    </>
  )
}

const MAX_LEVEL_M = 15_000
const FT = 0.3048
const clampLevel = (n: number) => Math.min(MAX_LEVEL_M, Math.max(0, Math.round(n)))
const metres = (m: number) => `${m.toLocaleString('en-GB')} m`
const HEIGHTS = LEVELS.filter((l) => !l.label.startsWith('FL'))
const FLIGHT_LEVELS = LEVELS.filter((l) => l.label.startsWith('FL'))

/** A level as the field shows it: a preset by its name, any other height in metres. */
const levelText = (m: number) => LEVELS.find((l) => l.m === m)?.label ?? metres(m)

/** What the operator typed, as metres: "2500", "2,500 m", "2.5 km", "8000 ft", "FL120", "sfc". Null if unreadable. */
function parseLevel(text: string): number | null {
  const t = text.trim().toLowerCase().replace(/[,\s]/g, '')
  if (/^(sfc|surface|gnd|0)$/.test(t)) return 0
  const fl = t.match(/^fl(\d{1,3})$/)
  if (fl) return clampLevel(Number(fl[1]) * 100 * FT)
  const n = t.match(/^(\d+(?:\.\d+)?)(m|km|ft)?$/)
  if (!n) return null
  const v = Number(n[1])
  return clampLevel(n[2] === 'km' ? v * 1000 : n[2] === 'ft' ? v * FT : v)
}

/**
 * The weather's height, as a desktop combo box: type a height into the field and press Enter, or open the list of
 * presets from the chevron. ↑ ↓ step 100 m (Shift 10, Alt 500); Alt+↓ opens the list; Esc puts the field back.
 */
function AltitudeField({ value, onChange, asset }: { value: number; onChange: (m: number) => void; asset: ControlsProps['asset'] }) {
  const box = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const [draft, setDraft] = useState<string | null>(null)
  const [rect, setRect] = useState<DOMRect | null>(null)
  const open = rect !== null
  // The preset nearest the selected asset's height, marked with its name.
  const nearest = asset ? LEVELS.reduce((best, l) => (l.m > 0 && Math.abs(l.m - asset.altM) < Math.abs(best.m - asset.altM) ? l : best), LEVELS[1]) : null
  const bad = draft !== null && draft.trim() !== '' && parseLevel(draft) === null

  useEffect(() => {
    if (!open) return
    const close = () => setRect(null)
    const onDown = (e: PointerEvent) => {
      if (!(e.target as Element).closest('.select__menu, .wx-alt')) close()
    }
    window.addEventListener('pointerdown', onDown)
    window.addEventListener('resize', close)
    window.addEventListener('blur', close)
    return () => {
      window.removeEventListener('pointerdown', onDown)
      window.removeEventListener('resize', close)
      window.removeEventListener('blur', close)
    }
  }, [open])

  const set = (m: number) => {
    setDraft(null)
    if (m !== value) onChange(m)
  }
  const commit = () => {
    const m = draft === null ? null : parseLevel(draft)
    if (m === null) setDraft(null)
    else set(m)
  }
  const pick = (m: number) => {
    set(m)
    setRect(null)
  }
  const toggle = () => setRect(open ? null : box.current!.getBoundingClientRect())

  const key = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      commit()
      setRect(null)
      e.currentTarget.select()
    } else if (e.key === 'Escape') {
      setDraft(null)
      setRect(null)
    } else if (e.key === 'ArrowDown' && e.altKey) {
      e.preventDefault()
      toggle()
    } else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault()
      const by = e.shiftKey ? 10 : e.altKey ? 500 : 100
      const from = (draft !== null ? parseLevel(draft) : null) ?? value
      set(clampLevel(from + (e.key === 'ArrowUp' ? by : -by)))
      requestAnimationFrame(() => input.current?.select())
    }
  }

  const option = (l: { m: number; label: string }) => {
    const hint = [nearest === l && asset ? asset.name : null, l.label.startsWith('FL') ? metres(l.m) : null].filter(Boolean).join(' · ')
    return (
      <li
        key={l.m}
        role="option"
        aria-selected={l.m === value}
        className="select__option wx-alt__option"
        // Keep the focus in the field, so the list never steals the keyboard.
        onPointerDown={(e) => e.preventDefault()}
        onClick={() => pick(l.m)}
      >
        <span>{l.label}</span>
        {hint && <span className="wx-alt__hint">{hint}</span>}
      </li>
    )
  }

  return (
    <div ref={box} className="wx-alt" data-invalid={bad || undefined} title="Weather at altitude, above sea level: type a height (m, km, ft or FL) or pick one">
      <span className="wx-alt__label" onClick={() => input.current?.focus()}>
        Alt
      </span>
      <input
        ref={input}
        className="wx-alt__input"
        type="text"
        spellCheck={false}
        role="combobox"
        aria-label="Weather altitude"
        aria-expanded={open}
        aria-autocomplete="none"
        value={draft ?? levelText(value)}
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => e.currentTarget.select()}
        onBlur={commit}
        onKeyDown={key}
      />
      <button type="button" className="wx-alt__open" tabIndex={-1} aria-label="Altitude presets" onPointerDown={(e) => e.preventDefault()} onClick={toggle}>
        <svg width="7" height="4" viewBox="0 0 7 4" aria-hidden>
          <path d="M0 0h7L3.5 4z" fill="currentColor" />
        </svg>
      </button>
      {rect &&
        createPortal(
          <ul className="select__menu wx-alt__menu" role="listbox" aria-label="Altitude presets" style={{ left: rect.left, top: rect.bottom + 2, minWidth: rect.width }}>
            <li role="presentation" className="wx-alt__group">
              Height
            </li>
            {HEIGHTS.map(option)}
            <li role="presentation" className="wx-alt__group">
              Flight level
            </li>
            {FLIGHT_LEVELS.map(option)}
          </ul>,
          document.body,
        )}
    </div>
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
          {def.ramp && def.rampLegend && (
            <span className="wx-legend__ramp">
              <span className="wx-legend__bar" style={{ background: rampGradient(def, def.rampLegend) }} />
              <span className="wx-legend__values">
                {def.rampLegend.map((v) => (
                  <span key={v}>{v.toLocaleString('en-GB').replace('-', '−')}</span>
                ))}
              </span>
            </span>
          )}
          {def.names.map((name, k) =>
            name ? (
              <span key={name} className="wx-legend__class">
                <span className="wx-legend__swatch" style={{ background: rgba(def.fills[k]), borderColor: rgba([...(def.edgeColor ?? [236, 236, 240]), Math.round(def.edge * 255)]) }} />
                {name}
              </span>
            ) : null,
          )}
          <span className="wx-legend__unit">{def.unit}</span>
        </div>
      )}
    </div>
  )
}

/** A heatmap's colours from the legend's first value to its last, at full strength so the bar reads on the strip. */
function rampGradient(def: NonNullable<ReturnType<typeof fieldById>>, values: number[]): string {
  const lo = values[0]
  const hi = values[values.length - 1]
  const stops: string[] = []
  for (let k = 0; k <= 16; k++) {
    const [r, g, b] = rampAt(def, lo + ((hi - lo) * k) / 16)
    stops.push(`rgb(${r}, ${g}, ${b}) ${((k / 16) * 100).toFixed(1)}%`)
  }
  return `linear-gradient(to right, ${stops.join(', ')})`
}

/** A class's fill as CSS, never quite clear so a light one still shows on the strip. */
const rgba = ([r, g, b, a]: number[]) => `rgba(${r}, ${g}, ${b}, ${Math.max(0.12, a / 255).toFixed(2)})`
