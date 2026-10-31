import { useState } from 'react'
import { CONTINGENCY_LABEL, formatRuntime, kindLabel, QUIET_S, runtimeS, type Asset } from '../data/assets'
import { activity, catalogFor, statusLabel, TASK_DEFS, TASK_STATUS_LABEL, targetLabel, type Task, type TaskType } from '../data/tasks'
import { componentsOf, HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { SENSOR_STATE_LABEL, sensorOf } from '../data/sensors'
import { ago } from '../data/tracks'
import TaskGlyph from './TaskGlyph'
import VideoTile from './VideoTile'
import './DetailPanel.css'

interface Props {
  asset: Asset | null
  /** Simulation clock, for reading how long ago an offline asset was last heard. */
  time: number
  /** The asset's live order, if it has one. */
  task: Task | null
  /** The asset's latest order that ended unsuccessfully, so its reason is readable after the fact. */
  failure: Task | null
  /** How far back its trail on the map reaches, "Unavailable" with no gateway; null until known. */
  trail: string | null
  /** True while the operator is choosing this asset's objective on the map. */
  picking: boolean
  /** The operator chose an order from the menu. */
  onOrder: (type: TaskType) => void
  /** Stop the asset's live order. */
  onStop: () => void
  onCancel: () => void
  /** End the contingency its flight controller is flying, so it takes orders again. */
  onResume: () => void
}

export default function DetailPanel({ asset, time, task, failure, trail, picking, onOrder, onStop, onCancel, onResume }: Props) {
  const [menu, setMenu] = useState(false)
  if (!asset) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">Select an asset, track or zone to see its details.</p>
      </aside>
    )
  }
  const offline = healthOf(asset) === 'offline'
  // A third element tints the value: warn for a refusal or failure, quiet for a cancel.
  const rows: [string, string, ('warn' | 'quiet')?][] = [
    // One position row, at full GPS precision: the rounded copy said the same thing twice.
    ['Position', `${asset.lat.toFixed(5)}°, ${asset.lon.toFixed(5)}°`],
    ['Altitude', `${Math.round(asset.alt)} m`],
    ['Heading', `${Math.round(asset.heading)}°`],
    ['Speed', `${Math.round(asset.speed)} kn`],
    // A runtime projected from a reading we stopped receiving would be a guess stated as a figure.
    ['Battery', offline ? `${Math.round(asset.battery)}%` : `${Math.round(asset.battery)}% · ${formatRuntime(runtimeS(asset))}`],
    ['Activity', activity(asset, task)],
  ]
  // One from outside tells us where it is, not what it carries or what it's been told to do.
  if (asset.source) rows.splice(4, 2, ['Source', asset.source])
  // The moment it stops reporting, everything above is last-known, and how old it is is the thing
  // to read first — a minute before the link formally times out, which is when it matters most.
  if (time - asset.lastHeard >= QUIET_S) rows.unshift(['Last heard', ago(time, asset.lastHeard), offline ? 'warn' : undefined])
  if (task) {
    rows.push(['Order', TASK_DEFS[task.spec.type].label])
    const target = targetLabel(task.spec)
    if (target) rows.push(['Target', target])
    if (task.progress !== undefined) rows.push(['Progress', `${Math.round(task.progress * 100)}%`])
    rows.push([task.name, statusLabel(task)])
    if (task.note) rows.push(['Note', task.note, 'warn'])
    if (task.remainingM !== null) rows.push(['Remaining', `${(task.remainingM / 1000).toFixed(1)} km`])
  }
  // With no live order, the last one that went wrong stays readable until something replaces it.
  if (!task && failure) {
    const tone = failure.error?.code === 'cancelled' ? 'quiet' : 'warn'
    rows.push(['Last order', `${TASK_DEFS[failure.spec.type].label} · ${TASK_STATUS_LABEL[failure.status]}`, tone])
    if (failure.error) rows.push(['Reason', failure.error.message, tone])
  }
  if (trail) rows.push(['Trail', trail, trail === 'Unavailable' ? 'quiet' : undefined])
  const ap = asset.autopilot
  if (ap?.armed) rows.push(['If link lost', CONTINGENCY_LABEL[ap.armed]])
  return (
    <aside className="inspector">
      <div className="inspector__head">
        <span className={`dot dot--${HEALTH_DOT[healthOf(asset)]}`} />
        <div className="inspector__title">
          <h2 className="inspector__name">{asset.callsign}</h2>
          <p className="inspector__sub">
            {kindLabel(asset)} · {HEALTH_LABEL[healthOf(asset)]}
          </p>
        </div>
      </div>
      {asset.video && <VideoTile key={asset.id} video={asset.video} name={asset.callsign} />}
      <dl className="inspector__rows">
        {rows.map(([k, v, tone]) => (
          <div key={k} className="inspector__row">
            <dt>{k}</dt>
            <dd className={`mono${tone ? ` inspector__value--${tone}` : ''}`}>{v}</dd>
          </div>
        ))}
      </dl>
      <dl className="inspector__rows">
        <div className="inspector__row">
          <dt className="section-label">Health</dt>
        </div>
        {componentsOf(asset).map((c) => (
          <div key={c.id} className="inspector__row">
            <dt>{c.name}</dt>
            <dd className={`mono${c.health === 'healthy' ? '' : ' inspector__value--warn'}`}>
              {c.health === 'healthy' ? HEALTH_LABEL.healthy : c.message}
            </dd>
          </div>
        ))}
      </dl>
      {/* One from outside has no sensor we know of and takes no orders. */}
      {!asset.source && (
        <>
          <dl className="inspector__rows">
            <div className="inspector__row">
              <dt className="section-label">Sensors</dt>
            </div>
            {[sensorOf(asset)].map((s) => (
              <div key={s.id} className="inspector__row">
                <dt>{s.name}</dt>
                <dd className={`mono${s.state === 'operational' ? '' : ' inspector__value--warn'}`}>
                  {s.state === 'off' ? SENSOR_STATE_LABEL.off : `${SENSOR_STATE_LABEL[s.state]} · ${(s.rangeM / 1000).toFixed(1)} km`}
                </dd>
              </div>
            ))}
          </dl>
          <div className="inspector__actions">
            {ap?.contingency ? (
              // Its flight controller has taken over and takes no orders: resuming is the only thing to do.
              <button className="btn btn--primary" onClick={onResume} disabled={!ap.connected}>
                Resume
              </button>
            ) : picking ? (
              <button className="btn" onClick={onCancel}>
                Cancel
              </button>
            ) : menu ? (
              // The asset's catalog and nothing else: an order it can't carry out isn't offered.
              <div className="order-menu" role="menu">
                {catalogFor(asset).map((type) => (
                  <button
                    key={type}
                    role="menuitem"
                    className="order-menu__item"
                    onClick={() => {
                      setMenu(false)
                      onOrder(type)
                    }}
                  >
                    <TaskGlyph type={type} />
                    {TASK_DEFS[type].label}
                  </button>
                ))}
                <button className="btn btn--quiet" onClick={() => setMenu(false)}>
                  Cancel
                </button>
              </div>
            ) : (
              <>
                {task && !task.cancelRequested && (
                  <button className="btn" onClick={onStop}>
                    Stop
                  </button>
                )}
                <button className="btn btn--primary" onClick={() => setMenu(true)}>
                  {task ? 'Retask' : 'New Task'}
                </button>
              </>
            )}
          </div>
        </>
      )}
    </aside>
  )
}
