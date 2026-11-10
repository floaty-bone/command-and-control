import { AUTO, BUILTIN, changes, presetPlan, type RouteTable, type SavedPreset } from '../data/route'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'

interface Row {
  id: string
  name: string
  /** The built-in one it stands on; empty for a built-in one. */
  base: string
  /** How many settings it changes from its base. */
  set: number
  builtin: boolean
}

interface Props {
  table: RouteTable | null
  saved: SavedPreset[]
  selectedId: string | null
  onSelect: (id: string) => void
}

/**
 * The route presets (ROUTE_PLANNING_PLAN step 5.1), in the rail's Settings: Auto and the built-in ones, which only
 * read, and the saved ones every node shares. Selecting one opens its settings grid in the inspector.
 */
export default function PresetPanel({ table, saved, selectedId, onSelect }: Props) {
  if (!table) return <p className="sidebar__empty">The node hasn't sent its settings yet.</p>
  const nameOf = (id: string) => table.presets.find((p) => p.id === id)?.name ?? id
  const builtin: Row[] = [
    { id: BUILTIN + AUTO, name: 'Auto', base: '', set: 0, builtin: true },
    ...table.presets.map((p) => ({ id: BUILTIN + p.id, name: p.name, base: '', set: 0, builtin: true })),
  ]
  const mine: Row[] = saved.map((p) => ({ id: p.id, name: p.name, base: nameOf(p.base), set: changes(presetPlan(p)), builtin: false }))
  const columns: Column<Row>[] = [
    { label: 'Preset', width: 'minmax(0, 1.4fr)', primary: true, cell: (r) => <span>{r.name}</span>, sort: (a, b) => byText(a.name, b.name) },
    { label: 'Base', width: 'minmax(0, 1fr)', cell: (r) => <span>{r.base}</span>, sort: (a, b) => byText(a.base, b.base) },
    // How many settings it changes: the one figure that tells saved presets apart.
    { label: 'Set', width: '32px', align: 'right', numeric: true, cell: (r) => (r.builtin ? '' : r.set), sort: (a, b) => a.set - b.set },
  ]
  return (
    <DataTable
      id="presets"
      columns={columns}
      groups={[
        { key: 'builtin', label: 'Built-in', rows: builtin },
        ...(mine.length ? [{ key: 'saved', label: 'Saved', rows: mine }] : []),
      ]}
      rowKey={(r) => r.id}
      rowTitle={(r) => (r.builtin ? (r.id === BUILTIN + AUTO ? 'What a new order gets: Range, or Contested where a threat or a hostile zone lies on the way' : table.presets.find((p) => BUILTIN + p.id === r.id)?.meaning) : undefined)}
      isSelected={(r) => r.id === selectedId}
      onSelect={(r) => onSelect(r.id)}
      onMenu={(e) => e.preventDefault()}
    />
  )
}
