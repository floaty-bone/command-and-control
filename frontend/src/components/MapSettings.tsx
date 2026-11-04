import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import { DEFAULT_DISPLAY, type MapDisplay, type MapLayers, type MapSymbols } from '../lib/useMapStyle'

interface Props {
  value: MapDisplay
  onChange: (value: MapDisplay) => void
  /** The terrain style draws the layers itself; satellite imagery has its own baked in. */
  terrain: boolean
}

const MIN = 0.5
const MAX = 1.5

/** How assets and tracks are drawn. */
const SYMBOLS: { key: MapSymbols; label: string }[] = [
  { key: 'marks', label: 'Marks' },
  { key: 'nato', label: 'NATO' },
]

const LAYERS: { key: keyof MapLayers; label: string }[] = [
  { key: 'places', label: 'Place names' },
  { key: 'peaks', label: 'Peaks' },
  { key: 'roads', label: 'Roads' },
  { key: 'rivers', label: 'Rivers' },
  { key: 'builtUp', label: 'Built-up areas' },
  { key: 'buildings', label: 'Buildings' },
  { key: 'contours', label: 'Contour lines' },
]

/** A gear: the map's settings. */
const GearIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden>
    <circle cx="6" cy="6" r="1.75" fill="none" stroke="currentColor" />
    <path
      d="M6 1v1.5M6 9.5V11M1 6h1.5M9.5 6H11M2.46 2.46l1.06 1.06M8.48 8.48l1.06 1.06M2.46 9.54l1.06-1.06M8.48 3.52l1.06-1.06"
      stroke="currentColor"
      strokeLinecap="round"
    />
    <circle cx="6" cy="6" r="3.5" fill="none" stroke="currentColor" />
  </svg>
)

/** A small square that shows its own state: hollow when off, filled with a tick when on. */
const Check = ({ on }: { on: boolean }) => (
  <svg className="map-settings__check" width="10" height="10" viewBox="0 0 10 10" aria-hidden data-on={on}>
    <rect x="0.5" y="0.5" width="9" height="9" rx="1.5" />
    {on && <path d="M2.5 5.2l1.6 1.6 3.4-3.6" />}
  </svg>
)

/**
 * The map's settings, in the map strip: a gear that opens a small panel with the brightness and which of the
 * terrain style's layers are drawn. Changes apply at once and are remembered; the gear stays lit while anything
 * differs from the map as tuned.
 */
export default function MapSettings({ value, onChange, terrain }: Props) {
  const button = useRef<HTMLButtonElement>(null)
  const [rect, setRect] = useState<DOMRect | null>(null)
  const open = rect !== null

  useEffect(() => {
    if (!open) return
    const close = () => setRect(null)
    const onDown = (e: PointerEvent) => {
      const target = e.target as Element
      if (!target.closest('.map-settings') && !button.current?.contains(target)) close()
    }
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && close()
    window.addEventListener('pointerdown', onDown)
    window.addEventListener('keydown', onKey)
    window.addEventListener('resize', close)
    window.addEventListener('blur', close)
    return () => {
      window.removeEventListener('pointerdown', onDown)
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('resize', close)
      window.removeEventListener('blur', close)
    }
  }, [open])

  const set = (patch: Partial<MapDisplay>) => onChange({ ...value, ...patch })
  const bright = Math.abs(value.brightness - DEFAULT_DISPLAY.brightness) > 0.001
  const changed = (Object.keys(DEFAULT_DISPLAY) as (keyof MapDisplay)[]).some((k) =>
    k === 'brightness' ? bright : value[k] !== DEFAULT_DISPLAY[k],
  )

  return (
    <>
      <button
        ref={button}
        className="btn btn--quiet btn--icon"
        aria-label="Map settings"
        title="Map settings"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-pressed={changed}
        onClick={() => setRect(open ? null : button.current!.getBoundingClientRect())}
      >
        <GearIcon />
      </button>
      {rect &&
        createPortal(
          <div
            className="map-settings"
            role="dialog"
            aria-label="Map settings"
            style={{ top: rect.bottom + 4, right: window.innerWidth - rect.right }}
          >
            <div className="map-settings__row">
              <span className="map-settings__label">Brightness</span>
              <input
                className="map-settings__slider"
                type="range"
                min={MIN}
                max={MAX}
                step={0.05}
                value={value.brightness}
                aria-label="Brightness"
                style={{ '--fill': `${((value.brightness - MIN) / (MAX - MIN)) * 100}%` } as CSSProperties}
                onChange={(e) => set({ brightness: Number(e.target.value) })}
                onDoubleClick={() => set({ brightness: DEFAULT_DISPLAY.brightness })}
              />
              <button className="map-settings__value" title="Reset" disabled={!bright} onClick={() => set({ brightness: DEFAULT_DISPLAY.brightness })}>
                {Math.round(value.brightness * 100)}%
              </button>
            </div>
            {/* How assets and tracks are drawn: the lit marks, or NATO symbols in the same light (IDENTITY_PLAN step 5). */}
            <div className="map-settings__row">
              <span className="map-settings__label">Symbols</span>
              <span className="segmented" role="radiogroup" aria-label="Symbols">
                {SYMBOLS.map(({ key, label }) => (
                  <button key={key} className="btn" role="radio" aria-checked={value.symbols === key} aria-pressed={value.symbols === key} onClick={() => set({ symbols: key })}>
                    {label}
                  </button>
                ))}
              </span>
            </div>
            <div className="map-settings__group" title={terrain ? undefined : 'Terrain style only: satellite imagery has its own'}>
              Show
            </div>
            {LAYERS.map(({ key, label }) => (
              <button
                key={key}
                className="map-settings__row map-settings__toggle"
                role="menuitemcheckbox"
                aria-checked={value[key]}
                disabled={!terrain}
                onClick={() => set({ [key]: !value[key] })}
              >
                <Check on={value[key]} />
                <span>{label}</span>
              </button>
            ))}
            <div className="map-settings__foot">
              <button className="map-settings__reset" disabled={!changed} onClick={() => onChange(DEFAULT_DISPLAY)}>
                Reset to default
              </button>
            </div>
          </div>,
          document.body,
        )}
    </>
  )
}
