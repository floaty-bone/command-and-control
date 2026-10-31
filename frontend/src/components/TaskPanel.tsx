import type { Asset } from '../data/assets'
import { isActive, statusLabel, TASK_DEFS, type Task, type TaskStatus } from '../data/tasks'
import type { MenuTarget } from '../lib/menus'
import './TaskPanel.css'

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
  // Live orders first, newest at the top of each group: what is running matters more than history,
  // and only the latest of that history, so the list shows what just happened.
  const newest = [...tasks].reverse()
  const ordered = [...newest.filter(isActive), ...newest.filter((t) => !isActive(t)).slice(0, HISTORY)]

  return (
    <div className="sidebar__list">
      {ordered.map((t) => {
        const assignee = assets.find((a) => a.id === t.assetId)
        const live = isActive(t)
        // Waiting on the asset's answer to a stop: nothing more to ask of the operator.
        // Offered on the selected row only: a button on every row squeezes the order's name out.
        const stoppable = live && !t.cancelRequested && t.assetId === selectedId
        const tone = t.error ? (t.error.code === 'cancelled' ? 'quiet' : 'warn') : null
        // A row can't be one button with another inside it, so the select area is its own button
        // (styled in AlertPanel.css, shared with the alert rows) and Stop sits beside it.
        return (
          <div
            key={t.id}
            className={`row${t.assetId === selectedId ? ' row--selected' : ''}`}
            onContextMenu={(e) => onMenu(e, { type: 'task', id: t.id })}
          >
            <button className="alert-row__select" title={t.error?.message} onClick={() => onSelect(t.assetId)}>
              <span className={`dot dot--${DOT[t.status]}`} />
              <span className="row__main">
                <span className="row__name">
                  {t.name} · {TASK_DEFS[t.spec.type].label}
                </span>
                <span className={`row__meta${tone ? ` row__meta--${tone}` : ''}`}>
                  {assignee?.callsign ?? 'Unassigned'} · {t.error ? t.error.message : statusLabel(t)}
                </span>
              </span>
              <span className="mono row__value">
                {!live
                  ? ''
                  : t.progress !== undefined
                    ? `${Math.round(t.progress * 100)}%`
                    : t.remainingM !== null
                      ? distance(t.remainingM)
                      : ''}
              </span>
            </button>
            {stoppable && (
              <button className="btn task-row__stop" onClick={() => onStop(t.assetId)}>
                Stop
              </button>
            )}
          </div>
        )
      })}
    </div>
  )
}
