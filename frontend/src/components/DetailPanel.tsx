import { KIND_LABEL, STATUS_LABEL, type Asset } from '../data/assets'
import { activity, TASK_STATUS_LABEL, type Task } from '../data/tasks'
import './DetailPanel.css'

interface Props {
  asset: Asset | null
  /** The asset's live order, if it has one. */
  task: Task | null
  /** True while the operator is choosing this asset's objective on the map. */
  picking: boolean
  onNewTask: () => void
  onCancel: () => void
}

export default function DetailPanel({ asset, task, picking, onNewTask, onCancel }: Props) {
  if (!asset) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">Select an asset, track or zone to see its details.</p>
      </aside>
    )
  }
  const rows: [string, string][] = [
    // One position row, at full GPS precision: the rounded copy said the same thing twice.
    ['Position', `${asset.lat.toFixed(5)}°, ${asset.lon.toFixed(5)}°`],
    ['Altitude', `${Math.round(asset.alt)} m`],
    ['Heading', `${Math.round(asset.heading)}°`],
    ['Speed', `${Math.round(asset.speed)} kn`],
    ['Battery', `${asset.battery}%`],
    ['Activity', activity(asset, task)],
  ]
  if (task) {
    rows.push([task.name, TASK_STATUS_LABEL[task.status]])
    if (task.remainingM !== null) rows.push(['Remaining', `${(task.remainingM / 1000).toFixed(1)} km`])
  }
  return (
    <aside className="inspector">
      <div className="inspector__head">
        <span className={`dot dot--${asset.status}`} />
        <div className="inspector__title">
          <h2 className="inspector__name">{asset.callsign}</h2>
          <p className="inspector__sub">
            {KIND_LABEL[asset.kind]} · {STATUS_LABEL[asset.status]}
          </p>
        </div>
      </div>
      <dl className="inspector__rows">
        {rows.map(([k, v]) => (
          <div key={k} className="inspector__row">
            <dt>{k}</dt>
            <dd className="mono">{v}</dd>
          </div>
        ))}
      </dl>
      <div className="inspector__actions">
        {picking ? (
          <button className="btn" onClick={onCancel}>
            Cancel
          </button>
        ) : (
          <button className="btn btn--primary" onClick={onNewTask}>
            {task ? 'Retask' : 'New Task'}
          </button>
        )}
      </div>
    </aside>
  )
}
