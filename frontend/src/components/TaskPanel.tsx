import type { Asset } from '../data/assets'
import { isActive, TASK_DEFS, TASK_STATUS_LABEL, type Task, type TaskStatus } from '../data/tasks'

/** Status dot: amber through the acknowledgement handshake, green once it is actually running, grey once over. */
const DOT: Record<TaskStatus, string> = {
  created: 'pending',
  sent: 'pending',
  wilco: 'pending',
  executing: 'active',
  complete: 'done',
  failed: 'pending',
  replaced: 'done',
}

const distance = (metres: number) =>
  metres >= 1000 ? `${(metres / 1000).toFixed(1)} km` : `${Math.round(metres)} m`

interface Props {
  tasks: Task[]
  assets: Asset[]
  selectedId: string | null
  onSelect: (id: string) => void
}

export default function TaskPanel({ tasks, assets, selectedId, onSelect }: Props) {
  if (!tasks.length) {
    return <p className="sidebar__empty">Select an asset, then New Task.</p>
  }
  // Live orders first, newest at the top of each group: what is running matters more than history.
  const ordered = [...tasks].reverse().sort((a, b) => Number(isActive(b)) - Number(isActive(a)))

  return (
    <div className="sidebar__list">
      {ordered.map((t) => {
        const assignee = assets.find((a) => a.id === t.assetId)
        return (
          <button
            key={t.id}
            className={`row${t.assetId === selectedId ? ' row--selected' : ''}`}
            onClick={() => onSelect(t.assetId)}
          >
            <span className={`dot dot--${DOT[t.status]}`} />
            <span className="row__main">
              <span className="row__name">
                {t.name} · {TASK_DEFS[t.spec.type].label}
              </span>
              <span className="row__meta">
                {assignee?.callsign ?? 'Unassigned'} · {t.error ? `${TASK_STATUS_LABEL[t.status]}: ${t.error.message}` : TASK_STATUS_LABEL[t.status]}
              </span>
            </span>
            <span className="mono row__value">{!isActive(t) ? '' : t.progress !== undefined ? `${Math.round(t.progress * 100)}%` : t.remainingM !== null ? distance(t.remainingM) : ''}</span>
          </button>
        )
      })}
    </div>
  )
}
