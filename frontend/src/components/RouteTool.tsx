import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { AUTO, AUTO_PLAN, changes, choosePreset, isSet, presetName, type Plan, type RouteTable, type SavedPreset, type VehicleFill } from '../data/route'
import Select from './Select'
import SettingsGrid from './SettingsGrid'
import './RouteTool.css'

interface Props {
  plan: Plan
  table: RouteTable | null
  saved: SavedPreset[]
  onChange: (p: Plan) => void
  /** Saves the plan's settings as a preset under this name, which every node then sees. */
  onSave: (name: string) => void
  /** What the asset's model fills for the settings left to the vehicle (step 5.1), and its name; none for a team. */
  vehicle?: VehicleFill | null
  vehicleName?: string
}

/**
 * What the next order's route is planned for (ROUTE_PLANNING_PLAN step 1.2): a small tool in the Orders header
 * beside When, reading the preset ("Auto", "Contested · 2"), lit once anything differs from Auto. It opens the
 * preset and its settings; the order given next takes them, and it goes back to Auto.
 */
export default function RouteTool({ plan, table, saved, onChange, onSave, vehicle, vehicleName }: Props) {
  const button = useRef<HTMLButtonElement>(null)
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  const n = changes(plan)
  return (
    <>
      <button
        ref={button}
        className={`btn prop-button when${isSet(plan) ? ' when--set' : ''}`}
        title="What the next order's route is planned for: its preset and settings"
        aria-haspopup="dialog"
        aria-expanded={at !== null}
        onClick={(e) => {
          e.stopPropagation()
          if (at) return setAt(null)
          const r = button.current!.getBoundingClientRect()
          setAt({ x: r.left, y: r.bottom + 2 })
        }}
      >
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M1.5 8.5 4 3l2.5 3.5L8.5 1.5" fill="none" stroke="currentColor" strokeWidth="1" />
        </svg>
        {presetName(plan.preset, table, saved)}
        {n > 0 && <span className="route-tool__count">· {n}</span>}
      </button>
      {at && <RoutePopover x={at.x} y={at.y} plan={plan} table={table} saved={saved} onChange={onChange} onSave={onSave} vehicle={vehicle} vehicleName={vehicleName} onClose={() => setAt(null)} />}
    </>
  )
}

function RoutePopover({ x, y, plan, table, saved, onChange, onSave, vehicle, vehicleName, onClose }: Props & { x: number; y: number; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(changes(plan) > 0)
  const [name, setName] = useState('')
  const [pos, setPos] = useState({ left: x, top: y })

  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect()
    if (!r) return
    setPos({ left: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)), top: y + r.height > window.innerHeight - 4 ? Math.max(4, y - r.height - 24) : y })
  }, [x, y, open])
  useEffect(() => {
    // A dropdown's menu is drawn on the page, outside the box: picking from it isn't a click away.
    const away = (ev: PointerEvent) => {
      const t = ev.target as Element
      if (!box.current?.contains(t) && !t.closest?.('.select__menu')) onClose()
    }
    window.addEventListener('pointerdown', away)
    return () => window.removeEventListener('pointerdown', away)
  }, [onClose])

  const presets = [
    { value: AUTO, label: 'Auto' },
    ...(table?.presets ?? []).map((p) => ({ value: p.id, label: p.name })),
    ...saved.map((p) => ({ value: p.id, label: p.name })),
  ]
  const meaning = plan.preset === AUTO ? 'Range, or Contested where a threat or a hostile zone lies on the way' : (table?.presets.find((p) => p.id === plan.preset)?.meaning ?? 'Saved')
  const save = () => {
    if (!name.trim()) return
    onSave(name.trim())
    setName('')
  }

  return createPortal(
    <div
      ref={box}
      className="route-pop"
      role="dialog"
      aria-label="Route"
      style={pos}
      onKeyDown={(ev) => {
        if (ev.key === 'Escape') {
          ev.stopPropagation()
          onClose()
        }
      }}
    >
      <div className="route-pop__row">
        <span className="route-pop__label">Preset</span>
        <Select className="route-pop__preset" title={meaning} value={plan.preset} options={presets} onChange={(p) => table && onChange(choosePreset(plan, p, table, saved))} />
      </div>
      <div className="route-pop__head">
        <button type="button" className="route-pop__fold" aria-expanded={open} onClick={() => setOpen(!open)}>
          <svg width="7" height="7" viewBox="0 0 7 7" aria-hidden="true">
            <path d={open ? 'M0 1.5h7L3.5 6z' : 'M1.5 0v7L6 3.5z'} fill="currentColor" />
          </svg>
          Settings
        </button>
        {changes(plan) > 0 && (
          <button type="button" className="route-pop__reset" title="Every setting back to the preset's" onClick={() => onChange({ ...AUTO_PLAN, preset: plan.preset })}>
            {changes(plan)} changed
          </button>
        )}
      </div>
      {open && !table && <div className="route-pop__quiet">The node hasn't sent its settings yet</div>}
      {open && table && (
        <>
          <div className="route-pop__save">
            <input
              className="field route-pop__name"
              placeholder="Save as preset"
              value={name}
              aria-label="Preset name"
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => e.key === 'Enter' && save()}
            />
            <button type="button" className="btn prop-button" disabled={!name.trim()} onClick={save}>
              Save
            </button>
          </div>
          <SettingsGrid plan={plan} table={table} saved={saved} onChange={onChange} vehicle={vehicle} vehicleName={vehicleName} popover />
        </>
      )}
    </div>,
    document.body,
  )
}
