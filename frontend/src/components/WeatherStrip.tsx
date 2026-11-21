import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { describe, fieldById, LEVELS, rampAt, usesLevel } from '../map/weather/wxFields'
import { OBSERVED_MS } from '../map/weather/wxData'
import type { WeatherSettings } from '../lib/useWeather'
import './WeatherStrip.css'
import { IconTriangle } from './icons'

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
      <AltitudeField value={settings.levelM} onChange={(m) => onChange({ levelM: m })} asset={asset} idle={idleReason(settings)} />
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

/**
 * Why the altitude changes nothing drawn, or null when it does: radar and the freezing level are the same at every
 * height, so the altitude controls dim and say so rather than look as if they did something.
 */
function idleReason(s: WeatherSettings): string | null {
  const def = fieldById(s.field)
  if (s.wind || !def || usesLevel(def)) return null
  return `${def.label} is the same at every altitude`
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
function AltitudeField({ value, onChange, asset, idle }: { value: number; onChange: (m: number) => void; asset: ControlsProps['asset']; idle: string | null }) {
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
    <div
      ref={box}
      className="wx-alt"
      data-invalid={bad || undefined}
      data-idle={idle ? true : undefined}
      title={idle ?? 'Weather at altitude, above sea level: type a height (m, km, ft or FL) or pick one'}
    >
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
        <IconTriangle dir="down" />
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

/** The altitude scale's top: the highest level the models hold (200 hPa, about 11.8 km). */
const SCALE_TOP_M = 12_000
const SCALE_STEP_M = 100

/**
 * The weather's height as a vertical scale under the map strip, up on screen being up in the air: drag or click
 * to choose a height (in 100 m steps). Read as an instrument (BRUTALIST_THREAD_PLAN step 3): kilometres as mono
 * figures every 2 km on the ticks, the shown height drawn full width and bright, the rest short and dim, the
 * selected asset's height a short bright mark.
 * ↑ ↓ step 100 m, Page Up / Down 1,000 m, Home the surface. The strip's field shows the exact value.
 * While dragged only the scale moves, its height read beside the handle; the weather loads for the height let go
 * at, so the drag stays smooth (nothing is fetched or redrawn for the heights passed over).
 */
export function AltitudeScale({ settings, onChange, asset }: ControlsProps) {
  const scale = useRef<HTMLDivElement>(null)
  // The height under the pointer while dragging; null when not.
  const [drag, setDrag] = useState<number | null>(null)
  const level = drag ?? settings.levelM
  const y = (m: number) => `${((1 - Math.min(SCALE_TOP_M, Math.max(0, m)) / SCALE_TOP_M) * 100).toFixed(3)}%`
  const snap = (m: number) => Math.min(SCALE_TOP_M, Math.max(0, Math.round(m / SCALE_STEP_M) * SCALE_STEP_M))
  const set = (m: number) => {
    const v = snap(m)
    if (v !== settings.levelM) onChange({ levelM: v })
  }
  const pick = (clientY: number) => {
    const r = scale.current?.getBoundingClientRect()
    if (r) setDrag(snap((1 - (clientY - r.top) / r.height) * SCALE_TOP_M))
  }
  const release = () => {
    if (drag !== null) set(drag)
    setDrag(null)
  }
  const key = (e: React.KeyboardEvent) => {
    const by = { ArrowUp: 100, ArrowDown: -100, PageUp: 1000, PageDown: -1000 }[e.key]
    if (by) set(settings.levelM + by)
    else if (e.key === 'Home') set(0)
    else return
    e.preventDefault()
  }
  const ticks: number[] = []
  for (let m = 0; m <= SCALE_TOP_M; m += 1000) ticks.push(m)
  return (
    <div className="wx-alt-scale" data-idle={idleReason(settings) ? true : undefined} title={idleReason(settings) ?? `Weather altitude: ${levelText(settings.levelM)}`}>
      <span className="wx-alt-scale__unit">km</span>
      <div
        ref={scale}
        className="wx-alt-scale__track"
        role="slider"
        tabIndex={0}
        aria-label="Weather altitude"
        aria-orientation="vertical"
        aria-valuemin={0}
        aria-valuemax={SCALE_TOP_M}
        aria-valuenow={level}
        aria-valuetext={levelText(level)}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId)
          pick(e.clientY)
        }}
        onPointerMove={(e) => e.buttons === 1 && pick(e.clientY)}
        onPointerUp={release}
        onPointerCancel={() => setDrag(null)}
        onKeyDown={key}
      >
        {ticks.map((m) => (
          <span key={m} className={m % 2000 ? 'wx-alt-scale__tick' : 'wx-alt-scale__tick wx-alt-scale__tick--major'} style={{ top: y(m) }}>
            {m % 2000 === 0 && <span className="wx-alt-scale__fig">{m / 1000}</span>}
          </span>
        ))}
        {asset && asset.altM > 0 && <span className="wx-alt-scale__asset" style={{ top: y(asset.altM) }} title={`${asset.name} · ${metres(Math.round(asset.altM))}`} />}
        <span className="wx-alt-scale__shown" style={{ top: y(level) }}>
          {drag !== null && <span className="wx-alt-scale__read">{levelText(drag)}</span>}
        </span>
      </div>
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
  /** The model drawn: "GFS", "ECMWF". */
  model: string
  /** When the radar picture shown was observed, ms; null when none is held. */
  observedMs: number | null
}

/**
 * The weather's time scale along the map's bottom edge, shown only while weather is drawn (WEATHER_PLAN.md step
 * 2): hour ticks over the forecast held, now as a thin bright line, the time shown in the accent. Click or drag to
 * choose an hour; `[` and `]` step one, with Shift three, `Home` comes back to now. Only the weather moves in time:
 * the assets and tracks stay at now. The field's scale sits at its right end.
 */
export function WeatherTime({ nowMs, span, settings, onChange, source, model, observedMs }: TimeProps) {
  const scale = useRef<HTMLDivElement>(null)
  // The hour under the pointer while dragging; null when not. Only the scale and its label follow the drag; the
  // weather loads for the hour let go at, so the drag stays smooth.
  const [drag, setDrag] = useState<number | null>(null)
  const offsetH = drag ?? settings.offsetH
  const shownMs = nowMs + offsetH * HOUR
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
    setDrag(Math.max(-1, Math.min(max, h)))
  }
  const release = () => {
    if (drag !== null && drag !== settings.offsetH) onChange({ offsetH: drag })
    setDrag(null)
  }
  // Read as an instrument (BRUTALIST_THREAD_PLAN step 3): every hour a short tick, every 6 h (12 h over a long run)
  // a longer one with its hour as a mono figure, midnight the day's name.
  const ticks: { t: number; day: string | null; fig: string | null }[] = []
  const every = (end - start) / HOUR > 96 ? 12 : 6
  for (let t = start + HOUR; t <= end; t += HOUR) {
    const d = new Date(t)
    const h = d.getHours()
    ticks.push({ t, day: h === 0 ? `${DAYS[d.getDay()]} ${pad(d.getDate())}` : null, fig: h !== 0 && h % every === 0 ? pad(h) : null })
  }
  const shown = new Date(shownMs)
  const ahead = offsetH === 0 ? 'now' : `${offsetH > 0 ? '+' : '−'}${Math.abs(offsetH)} h`
  const held = !span || (shownMs >= span[0] - HOUR / 2 && shownMs <= span[1])
  // What is drawn, said plainly: the legend's name.
  const what = def ? describe(def, settings.levelM, { model, timeMs: shownMs, observedMs }) : null
  // Radar: the hours its picture is shown for, as a band on the scale; outside it, the model's forecast radar.
  const observed = def?.id === 'radar' && observedMs !== null ? [Math.max(start, observedMs - OBSERVED_MS), Math.min(end, observedMs + OBSERVED_MS)] : null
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
        aria-valuenow={offsetH}
        aria-valuetext={ahead}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId)
          pick(e.clientX)
        }}
        onPointerMove={(e) => e.buttons === 1 && pick(e.clientX)}
        onPointerUp={release}
        onPointerCancel={() => setDrag(null)}
      >
        {span && <span className="wx-time__held" style={{ left: x(Math.max(span[0], start)), width: `calc(${x(span[1])} - ${x(Math.max(span[0], start))})` }} />}
        {observed && observed[1] > observed[0] && (
          <span className="wx-time__observed" style={{ left: x(observed[0]), width: `calc(${x(observed[1])} - ${x(observed[0])})` }} title="Radar observed: the picture shown within an hour of it; forecast radar beyond" />
        )}
        {ticks.map(({ t, day, fig }) => (
          <span key={t} className={day ? 'wx-time__tick wx-time__tick--day' : fig ? 'wx-time__tick wx-time__tick--fig' : 'wx-time__tick'} style={{ left: x(t) }}>
            {(day ?? fig) && <span className="wx-time__day">{day ?? fig}</span>}
          </span>
        ))}
        <span className="wx-time__now" style={{ left: x(nowMs) }} />
        <span className="wx-time__shown" style={{ left: x(shownMs) }} />
      </div>
      {def && (
        <div className="wx-legend" title={legendTitle(def.id, what!)}>
          <span className="wx-legend__name">{what!.name}</span>
          {what!.detail && <span className="wx-legend__detail">{what!.detail}</span>}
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

/** The legend's longer word on what is drawn, on hover. */
function legendTitle(id: string, what: { name: string; detail: string }): string {
  const more: Record<string, string> = {
    'Cloud cover': 'The share of the sky covered by cloud at any height above each point, from fog to cirrus: not cloud on the ground. Choose a height to see cloud there.',
    'from humidity': "This model gives no cloud on its levels: worked out from its humidity there, as GFS's own cloud would be.",
    derived: "Worked out from the model's wind, temperature and humidity; regional forecasts (GTG, IFI) replace it where held.",
    '2 m above ground': 'The air at 2 m above the ground, as a thermometer reads it.',
    'height of 0 °C': 'The height of the 0 °C level, the same at every altitude chosen.',
  }
  if (id === 'radar') {
    return what.detail.startsWith('observed')
      ? 'What radar observed, shown within an hour of its picture: forecast radar beyond it on the time scale.'
      : "The model's forecast radar (simulated reflectivity): observed radar is shown only near now."
  }
  return [what.name, more[what.name] ?? more[what.detail] ?? ''].filter(Boolean).join(' · ')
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
