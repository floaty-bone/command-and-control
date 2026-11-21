import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { createPortal } from 'react-dom'
import { DEFAULT_DISPLAY, type MapDisplay, type MapSymbols } from '../lib/useMapStyle'
import { IconSettings } from './icons'

interface Props {
  value: MapDisplay
  onChange: (value: MapDisplay) => void
}

const MIN = 0.2
const MAX = 1.5

/** How assets and tracks are drawn. */
const SYMBOLS: { key: MapSymbols; label: string }[] = [
  { key: 'marks', label: 'Marks' },
  { key: 'nato', label: 'NATO' },
]

/** A gear: the map's settings. */
const GearIcon = () => (
  <IconSettings />
)

/**
 * The map's settings, in the map strip: a gear that opens a small panel with the brightness and how assets and
 * tracks are drawn (which layers are drawn is the Layers menu beside it). Changes apply at once and are remembered; the gear stays lit while anything
 * differs from the map as tuned.
 */
export default function MapSettings({ value, onChange }: Props) {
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
  // Which layers are drawn is the Layers menu's (DATA_SOURCES_PLAN decision 1); the gear keeps how the map looks.
  const changed = bright || value.symbols !== DEFAULT_DISPLAY.symbols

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
            <div className="map-settings__foot">
              <button className="map-settings__reset" disabled={!changed} onClick={() => set({ brightness: DEFAULT_DISPLAY.brightness, symbols: DEFAULT_DISPLAY.symbols })}>
                Reset to default
              </button>
            </div>
          </div>,
          document.body,
        )}
    </>
  )
}
