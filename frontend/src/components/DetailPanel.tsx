import { CONTINGENCY_ACTIVITY, CONTINGENCY_LABEL, formatRuntime, kindLabel, QUIET_S, runtimeS, type Asset } from '../data/assets'
import { activity, catalogFor, statusLabel, TASK_DEFS, TASK_STATUS_LABEL, targetLabel, type Task, type TaskType } from '../data/tasks'
import { componentsOf, HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { SENSOR_STATE_LABEL, sensorOf } from '../data/sensors'
import { ago } from '../data/tracks'
import { InspectorHead, Prop, RowButton, Section, type Tone } from './Inspector'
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
}

export default function DetailPanel({ asset, time, task, failure, trail, picking, onOrder, onStop, onCancel, onResume }: Props) {
  if (!asset) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">Select an asset, track or zone to see its details.</p>
      </aside>
    )
  }
  const health = healthOf(asset)
  const offline = health === 'offline'
  const ap = asset.autopilot
  // The moment it stops reporting, everything below is last-known, and how old it is is the thing
  // to read first — a minute before the link formally times out, which is when it matters most.
  const quiet = time - asset.lastHeard >= QUIET_S
  const failTone: Tone | undefined = failure?.error?.code === 'cancelled' ? 'quiet' : 'warn'

  return (
    <aside className="inspector">
      <InspectorHead icon={<span className={`dot dot--${HEALTH_DOT[health]}`} />} name={asset.callsign} sub={`${kindLabel(asset)} · ${HEALTH_LABEL[health]}`} />
      {asset.video && <VideoTile key={asset.id} video={asset.video} name={asset.callsign} />}

      <Section title="Status">
        {quiet && (
          <Prop label="Last heard" tone={offline ? 'warn' : undefined}>
            {ago(time, asset.lastHeard)}
          </Prop>
        )}
        {/* One position row, at full GPS precision. */}
        <Prop label="Position">{`${asset.lat.toFixed(5)}°, ${asset.lon.toFixed(5)}°`}</Prop>
        <Prop label="Altitude">{Math.round(asset.alt)} m</Prop>
        <Prop label="Heading">{Math.round(asset.heading)}°</Prop>
        <Prop label="Speed">{Math.round(asset.speed)} kn</Prop>
        {/* One from outside tells us where it is, not what it carries or what it's been told to do. */}
        {asset.source ? (
          <Prop label="Source">{asset.source}</Prop>
        ) : (
          <>
            {/* A runtime projected from a reading we stopped receiving would be a guess stated as a figure. */}
            <Prop label="Battery">{offline ? `${Math.round(asset.battery)}%` : `${Math.round(asset.battery)}% · ${formatRuntime(runtimeS(asset))}`}</Prop>
            <Prop label="Activity">{activity(asset, task)}</Prop>
          </>
        )}
        {trail && (
          <Prop label="Trail" tone={trail === 'Unavailable' ? 'quiet' : undefined}>
            {trail}
          </Prop>
        )}
        {ap?.armed && <Prop label="If link lost">{CONTINGENCY_LABEL[ap.armed]}</Prop>}
      </Section>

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
      {!task && failure && (
        <Section title="Last order">
          <Prop label={failure.name} tone={failTone}>
            {TASK_DEFS[failure.spec.type].label} · {TASK_STATUS_LABEL[failure.status]}
          </Prop>
          {failure.error && (
            <Prop label="Reason" tone={failTone}>
              {failure.error.message}
            </Prop>
          )}
        </Section>
      )}

      {/* One from outside has no sensor we know of and takes no orders. */}
      {!asset.source && (
        <Section title={task ? 'Retask' : 'New order'}>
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

      <Section title="Health">
        {componentsOf(asset).map((c) => (
          <Prop key={c.id} label={c.name} tone={c.health === 'healthy' ? undefined : 'warn'}>
            {c.health === 'healthy' ? HEALTH_LABEL.healthy : c.message}
          </Prop>
        ))}
      </Section>
      {!asset.source && (
        <Section title="Sensors">
          {[sensorOf(asset)].map((s) => (
            <Prop key={s.id} label={s.name} tone={s.state === 'operational' ? undefined : 'warn'}>
              {s.state === 'off' ? SENSOR_STATE_LABEL.off : `${SENSOR_STATE_LABEL[s.state]} · ${(s.rangeM / 1000).toFixed(1)} km`}
            </Prop>
          ))}
        </Section>
      )}
    </aside>
  )
}
