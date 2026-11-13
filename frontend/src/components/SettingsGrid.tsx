import { useState } from 'react'
import {
  filledBy,
  formatValue,
  GROUP_LABEL,
  isChanged,
  parseValue,
  presetValue,
  reset,
  setValue,
  settingHint,
  valueOf,
  type Plan,
  type RouteSetting,
  type RouteTable,
  type SavedPreset,
  type VehicleFill,
} from '../data/route'
import ContextMenu from './ContextMenu'
import Select from './Select'
import './SettingsGrid.css'

interface Props {
  plan: Plan
  table: RouteTable
  saved: SavedPreset[]
  /** Absent, the grid only reads: a built-in preset. */
  onChange?: (p: Plan) => void
  /** What the asset's model fills for the settings left to the vehicle, and what to call it ("the delta wing"). */
  vehicle?: VehicleFill | null
  vehicleName?: string
  /** In a popover: the group labels stick while the grid scrolls under them. */
  popover?: boolean
  /** Where there is an order to sweep (step 4.4): right-clicking a number's label offers to sweep it. */
  onSweep?: (s: RouteSetting) => void
}

/**
 * The route's settings as dense label–value rows by group (ROUTE_PLANNING_PLAN steps 1.2 and 5.1): a value changed
 * from the preset has its label lit, and a click on it puts it back; a value left to the vehicle reads dim, as the
 * asset's model fills it where the asset is known.
 */
export default function SettingsGrid({ plan, table, saved, onChange, vehicle, vehicleName, popover, onSweep }: Props) {
  const [menu, setMenu] = useState<{ x: number; y: number; s: RouteSetting } | null>(null)
  const sweepMenu = onSweep
    ? (e: React.MouseEvent, s: RouteSetting) => {
        if (s.kind !== 'number') return
        e.preventDefault()
        setMenu({ x: e.clientX, y: e.clientY, s })
      }
    : undefined
  return (
    <div className={`settings-grid${popover ? ' settings-grid--popover' : ''}`}>
      {menu && onSweep && <ContextMenu x={menu.x} y={menu.y} items={[{ label: `Sweep ${menu.s.key.replace(/_/g, ' ')}`, onSelect: () => onSweep(menu.s) }]} onClose={() => setMenu(null)} />}
      {(['objective', 'limits', 'search', 'replan', 'assign'] as const).map((g) => (
        <div key={g} className="settings-grid__group">
          <div className="settings-grid__group-label">{GROUP_LABEL[g]}</div>
          {table.settings
            .filter((s) => s.group === g)
            .map((s) => (
              <SettingRow key={s.key} s={s} plan={plan} saved={saved} onChange={onChange} vehicle={vehicle} vehicleName={vehicleName} onMenu={sweepMenu} />
            ))}
        </div>
      ))}
    </div>
  )
}

/** One setting on one line: its label (lit when changed; a click puts it back), its value, its unit. */
function SettingRow({ s, plan, saved, onChange, vehicle, vehicleName, onMenu }: { s: RouteSetting; plan: Plan; saved: SavedPreset[]; onChange?: (p: Plan) => void; vehicle?: VehicleFill | null; vehicleName?: string; onMenu?: (e: React.MouseEvent, s: RouteSetting) => void }) {
  const lit = isChanged(plan, s.key)
  const value = valueOf(s, plan, saved)
  const fill = filledBy(s, value, vehicle)
  // Left to the vehicle: the model's own figure where it is known, else the word; either way dim.
  const byVehicle = value === null && s.none === 'vehicle'
  const shown = fill === undefined ? formatValue(s, value) : formatValue(s, fill)
  // What is being typed, until it is read; otherwise the value as it stands.
  const [draft, setDraft] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const text = draft ?? shown
  const commit = () => {
    if (!onChange) return
    if (draft === null || draft === shown) {
      setDraft(null)
      return setError(null)
    }
    const read = parseValue(s, draft)
    if ('error' in read) return setError(read.error)
    setDraft(null)
    setError(null)
    onChange(setValue(plan, s, read.value, saved))
  }
  const was = formatValue(s, presetValue(s, plan, saved))
  const filled = byVehicle ? `\n${fill === undefined ? 'Filled by the asset’s model' : `Filled by ${vehicleName ?? 'its model'}: ${shown}${s.unit && typeof fill === 'number' ? ` ${s.unit}` : ''}`}; a value set here can only tighten it` : ''
  const hint = `${settingHint(s)}${filled}`
  const unit = s.kind === 'choice' ? '' : s.unit
  const cls = `settings-grid__setting${lit ? ' settings-grid__setting--lit' : ''}${byVehicle ? ' settings-grid__setting--vehicle' : ''}`
  if (!onChange) {
    return (
      <div className={cls}>
        <span className="settings-grid__key" title={hint} onContextMenu={onMenu && ((e) => onMenu(e, s))}>
          {s.key.replace(/_/g, ' ')}
        </span>
        <span className="settings-grid__read" title={byVehicle ? hint : undefined}>
          {shown}
        </span>
        <span className="settings-grid__unit">{unit}</span>
      </div>
    )
  }
  return (
    <div className={cls}>
      <button type="button" className="settings-grid__key" title={lit ? `${hint}\nClick to put it back to ${was}` : hint} onClick={() => lit && onChange(reset(plan, s.key))} onContextMenu={onMenu && ((e) => onMenu(e, s))}>
        {s.key.replace(/_/g, ' ')}
      </button>
      {s.kind === 'choice' ? (
        <Select
          className="settings-grid__choice"
          value={String(value)}
          options={s.options.map((o) => ({ value: o, label: o.replace(/_/g, ' ') }))}
          onChange={(v) => onChange(setValue(plan, s, v, saved))}
        />
      ) : (
        <input
          className={`field settings-grid__value${error ? ' settings-grid__value--bad' : ''}`}
          value={text}
          title={error ?? (byVehicle ? hint : undefined)}
          aria-label={s.key}
          aria-invalid={error !== null}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') commit()
            if (e.key === 'Escape' && draft !== null) {
              e.stopPropagation()
              setDraft(null)
              setError(null)
            }
          }}
        />
      )}
      <span className="settings-grid__unit">{unit}</span>
    </div>
  )
}
