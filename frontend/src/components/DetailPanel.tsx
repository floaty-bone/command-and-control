import { useState } from 'react'
import { CONTINGENCY_ACTIVITY, kindLabel, type Asset } from '../data/assets'
import { problemsOf } from '../data/attention'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { activity, catalogFor, statusLabel, TASK_DEFS, TASK_STATUS_LABEL, targetLabel, type Task, type TaskType } from '../data/tasks'
import type { Sample } from '../lib/useTelemetry'
import { openTelemetryWindow } from '../lib/windows'
import AssetTelemetry from './AssetTelemetry'
import { InspectorHead, Prop, RowButton, Section, Tool } from './Inspector'
import TaskGlyph from './TaskGlyph'
import VideoTile from './VideoTile'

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
  /** The order whose objective the operator is choosing on the map, if any. */
  picking: TaskType | null
  /** The operator chose an order. */
  onOrder: (type: TaskType) => void
  /** Stop the asset's live order. */
  onStop: () => void
  onCancel: () => void
  /** End the contingency its flight controller is flying, so it takes orders again. */
  onResume: () => void
  /** Its recent reports, for the telemetry view. */
  samples: readonly Sample[]
}

/**
 * An asset's panel. The system runs itself, so what an operator works from is short: what the asset is
 * doing, what it can be told to do, and (only when there is one) a problem with the machine. Its
 * telemetry is there on request, behind the gauge in the header, and opens on another screen from
 * there; every asset opens on the panel, not the telemetry.
 */
export default function DetailPanel({ asset, time, task, failure, trail, picking, onOrder, onStop, onCancel, onResume, samples }: Props) {
  const [telemetry, setTelemetry] = useState(false)
  if (!asset) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">Select an asset, track or zone to see its details.</p>
      </aside>
    )
  }
  const health = healthOf(asset)
  const ap = asset.autopilot
  // An order the operator stopped isn't news: only one that failed or was refused is worth showing.
  const failed = failure && failure.error?.code !== 'cancelled' ? failure : null
  const problems = problemsOf(asset, time)
  // What it is and what it is doing, in one line under its name.
  const doing = health === 'offline' ? HEALTH_LABEL.offline : asset.source ? HEALTH_LABEL[health] : activity(asset, task)

  return (
    <aside className="inspector">
      <InspectorHead icon={<span className={`dot dot--${HEALTH_DOT[health]}`} />} name={asset.callsign} sub={`${kindLabel(asset)} · ${telemetry ? 'Telemetry' : doing}`}>
        {/* Telemetry in a window of its own, to keep on another screen: offered once it is open here. */}
        {telemetry && (
          <Tool label="Open telemetry in a new window" onClick={() => openTelemetryWindow(asset.id)}>
            <PopOutIcon />
          </Tool>
        )}
        <Tool label={telemetry ? 'Close telemetry' : 'Telemetry'} pressed={telemetry} onClick={() => setTelemetry(!telemetry)}>
          <GaugeIcon />
        </Tool>
      </InspectorHead>

      {telemetry ? (
        <AssetTelemetry asset={asset} samples={samples} time={time} trail={trail} />
      ) : (
        <>
          {/* Only when something is wrong with the machine: a healthy asset shows nothing here. */}
          {problems.length > 0 && (
            <div className="attention" role="status">
              {problems.map((p) => (
                <div key={p.id} className={`attention__row attention__row--${p.level}`}>
                  <span className="attention__mark" />
                  <span className="attention__what">{p.what}</span>
                  <span className="attention__detail">{p.detail}</span>
                </div>
              ))}
            </div>
          )}

          {/* What it can be told to do comes first. One from outside takes no orders. */}
          {!asset.source && (
            <Section title={task ? 'Retask' : 'Orders'}>
              {ap?.contingency ? (
                // Its flight controller has taken over and takes no orders: resuming is the only thing to do.
                <Prop label="Autopilot" tone="warn">
                  <span className="prop-text">{CONTINGENCY_ACTIVITY[ap.contingency]}</span>
                  <RowButton primary onClick={onResume} disabled={!ap.connected}>
                    Resume
                  </RowButton>
                </Prop>
              ) : (
                // The asset's catalog and nothing else, one click each: an order it can't carry out isn't
                // offered. The one being placed on the map stays pressed, and pressing it again abandons it.
                <div className="order-grid" role="group" aria-label="Orders">
                  {catalogFor(asset).map((type) => (
                    <button
                      key={type}
                      className="order-grid__item"
                      aria-pressed={picking === type}
                      title={picking === type ? 'Cancel (Esc)' : TASK_DEFS[type].label}
                      onClick={() => (picking === type ? onCancel() : onOrder(type))}
                    >
                      <TaskGlyph type={type} />
                      {TASK_DEFS[type].label}
                    </button>
                  ))}
                </div>
              )}
            </Section>
          )}

          {task && (
            <Section
              title="Order"
              tools={
                !task.cancelRequested && (
                  <RowButton onClick={onStop} title="Stop this order">
                    Stop
                  </RowButton>
                )
              }
            >
              <Prop label={task.name}>{TASK_DEFS[task.spec.type].label}</Prop>
              {targetLabel(task.spec) && <Prop label="Target">{targetLabel(task.spec)}</Prop>}
              <Prop label="Status">{statusLabel(task)}</Prop>
              {task.progress !== undefined && <Prop label="Progress">{Math.round(task.progress * 100)}%</Prop>}
              {task.remainingM !== null && <Prop label="Remaining">{(task.remainingM / 1000).toFixed(1)} km</Prop>}
              {task.note && (
                <Prop label="Note" tone="warn">
                  {task.note}
                </Prop>
              )}
            </Section>
          )}
          {/* With no live order, the last one that went wrong stays readable until something replaces it. */}
          {!task && failed && (
            <Section title="Last order">
              <Prop label={failed.name} tone="warn">
                {TASK_DEFS[failed.spec.type].label} · {TASK_STATUS_LABEL[failed.status]}
              </Prop>
              {failed.error && (
                <Prop label="Reason" tone="warn">
                  {failed.error.message}
                </Prop>
              )}
            </Section>
          )}

          {/* What it sees, which is what an operator decides on. */}
          {asset.video && (
            <Section title="Video">
              <VideoTile key={asset.id} video={asset.video} name={asset.callsign} />
            </Section>
          )}
        </>
      )}
    </aside>
  )
}

/** A window with an arrow leaving it: open in a new window. */
const PopOutIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <path d="M5.5 1.5h-4v9h9v-4M7.5 1.5h3v3M10.5 1.5 5.5 6.5" fill="none" stroke="currentColor" strokeWidth="1" />
  </svg>
)

/** A dial with its needle: the telemetry, on request. */
const GaugeIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <path d="M1.5 9.5a4.5 4.5 0 1 1 9 0M6 9.5 8.5 5.5" fill="none" stroke="currentColor" strokeWidth="1" />
  </svg>
)
