import type { Asset } from '../data/assets'
import { isActive, statusLabel, TASK_DEFS, whoOf, type Task, type TaskStatus } from '../data/tasks'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'

/** Status dot: amber through the handshake and for refusals and failures, green once running, grey once over. */
const DOT: Record<TaskStatus, string> = {
  created: 'pending',
  sent: 'pending',
  wilco: 'pending',
  executing: 'active',
  complete: 'done',
  failed: 'pending',
  rejected: 'pending',
  cancelled: 'done',
  replaced: 'done',
}

/** Finished orders shown beneath the live ones. The node keeps them all; the panel needn't. */
const HISTORY = 20

const distance = (metres: number) =>
  metres >= 1000 ? `${(metres / 1000).toFixed(1)} km` : `${Math.round(metres)} m`

interface Props {
  tasks: Task[]
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string) => void
  onStop: (assetId: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

export default function TaskPanel({ tasks, assets, selectedId, onSelect, onStop, onMenu }: Props) {
  if (!tasks.length) {
    return <p className="sidebar__empty">Select an asset, then New Task.</p>
  }
  // Newest at the top of each group: what is running matters more than history, and only the
  // latest of that history, so the list shows what just happened.
  const newest = [...tasks].reverse()

  const callsign = (t: Task) => assets.find((a) => a.id === t.assetId)?.callsign ?? '—'
  const status = (t: Task) => (t.error ? t.error.message : statusLabel(t))
  const columns: Column<Task>[] = [
    { label: 'ID', width: '30px', numeric: true, cell: (t) => t.name.replace(/^TASK-/, '') || '—', sort: (a, b) => byText(a.name, b.name) },
    { label: 'Order', width: 'minmax(0, 0.8fr)', primary: true, cell: (t) => <span>{TASK_DEFS[t.spec.type].label}</span>, sort: (a, b) => byText(TASK_DEFS[a.spec.type].label, TASK_DEFS[b.spec.type].label) },
    { label: 'Asset', width: '62px', cell: (t) => <span>{callsign(t)}</span>, sort: (a, b) => byText(callsign(a), callsign(b)) },
    { label: 'By', width: '40px', cell: (t) => <span>{whoOf(t.by)}</span>, sort: (a, b) => byText(whoOf(a.by), whoOf(b.by)) },
    {
      label: 'Status',
      width: 'minmax(0, 1.2fr)',
      cell: (t) => {
        const tone = t.error ? (t.error.code === 'cancelled' ? 'quiet' : 'warn') : null
        return (
          <>
            <span className={`dot dot--${DOT[t.status]}`} />
            <span className={tone ? `table__${tone}` : undefined}>{status(t)}</span>
          </>
        )
      },
      sort: (a, b) => byText(status(a), status(b)),
    },
    {
      label: 'Left',
      width: '46px',
      align: 'right',
      numeric: true,
      cell: (t) => {
        if (!isActive(t)) return null
        // Offered on the selected row only, and not while a stop is already awaiting the asset's answer.
        if (!t.cancelRequested && t.assetId === selectedId) {
          return (
            <button
              className="btn table__action"
              onClick={(e) => {
                e.stopPropagation()
                onStop(t.assetId)
              }}
            >
              Stop
            </button>
          )
        }
        return t.progress !== undefined ? `${Math.round(t.progress * 100)}%` : t.remainingM !== null ? distance(t.remainingM) : null
      },
      sort: (a, b) => (a.remainingM ?? Infinity) - (b.remainingM ?? Infinity),
    },
  ]

  return (
    <DataTable
      id="tasks"
      columns={columns}
      groups={[
        { key: 'active', label: 'Active', rows: newest.filter(isActive) },
        { key: 'recent', label: 'Recent', rows: newest.filter((t) => !isActive(t)).slice(0, HISTORY) },
      ]}
      rowKey={(t) => t.id}
      isSelected={(t) => t.assetId === selectedId}
      rowClass={(t) => !isActive(t) && 'row--stale'}
      rowTitle={(t) => t.error?.message}
      onSelect={(t) => onSelect(t.assetId)}
      onMenu={(e, t) => onMenu(e, { type: 'task', id: t.id })}
    />
  )
}
