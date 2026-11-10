import type { Asset } from '../data/assets'
import { AUTO_PLAN, type FlightPoint, type OrderCheck, type RouteTable, type SavedPreset, type StoredRoute } from '../data/route'
import { isActive, isScheduled, jobStatus, logDetail, logWhat, statusLabel, TASK_DEFS, TASK_STATUS_LABEL, targetLabel, whoFull, type Task, type TaskSpec } from '../data/tasks'
import { leadOf, type TeamOrder } from '../data/teamOrders'
import type { Team } from '../data/teams'
import { clockTime, timeText, zulu } from '../data/when'
import { InspectorHead, Prop, Section, Tool } from './Inspector'
import { seeCutOff } from '../lib/seenReports'
import TaskGlyph from './TaskGlyph'
import RouteSection from './RouteSection'
import type { Zone } from '../data/zones'
import type { Track } from '../data/tracks'
import type { NodeClient } from '../lib/nodeClient'
import { epoch } from '../proto/convert'

interface Props {
  /** The order: one to an asset, or a team's, read from its shares. Neither: it is no longer kept. */
  task: Task | null
  order: TeamOrder | null
  /** What its route meets ahead, as its asset's node checked it (ROUTE_PLANNING_PLAN step 3.4). */
  check?: OrderCheck
  assets: Asset[]
  teams: Team[]
  /** For its route's profile: the zones it passes, and the node to ask for the ground and wind along it. */
  zones?: Zone[]
  /** Threats marked with a reach, for the profile strip. */
  threats?: Track[]
  client?: NodeClient | null
  /** A rule's zone's name, by the rule's id, for an order a rule gave. */
  ruleZone: (ruleId: string) => string | undefined
  /** The node's clock, in seconds. */
  time: number
  onSelect: (id: string) => void
  /** Stops it: before it starts, or while it runs. */
  onStop: () => void
  /** Opens the scheduler on it, under this point. */
  onRetime: (x: number, y: number) => void
  /** A stored route pointed at in the Route section, to draw on the map; null when none (step 4.3c). */
  onShowStored?: (r: StoredRoute | null) => void
  /** Step 4.4: the settings table and saved presets for its grid; a swept route selected, to draw; and the order given again with a swept route's settings. */
  routeTable?: RouteTable | null
  saved?: SavedPreset[]
  onShowSwept?: (points: FlightPoint[] | null) => void
  onFly?: (settings: Record<string, number>) => void
}

/** What a sweep of an order plans (step 4.4): its asset to its B with its plan, while it is still to be flown. */
function sweepable(task: Task, assets: Asset[]) {
  const to = task.spec.type === 'moveTo' ? task.spec.point : task.spec.type === 'returnToBase' ? assets.find((a) => a.id === task.assetId)?.home : undefined
  return to ? { assetId: task.assetId, to: { lat: to.lat, lon: to.lon }, plan: task.plan ?? AUTO_PLAN } : undefined
}

/** Where an order is aimed, as a link when it is something in the picture. */
const targetOf = (spec: TaskSpec) =>
  spec.type === 'investigate' || spec.type === 'engage' ? spec.trackId : spec.type === 'search' ? spec.zoneId : null

/**
 * One order in the inspector (REWORK_PLAN 3.3): what it is, to whom, by whom and when, and then its history
 * entry by entry, oldest first, each with its time, what happened and who did it, as the node that owns it
 * recorded it. A team's order lists its shares, each a click from its own.
 */
export default function OrderDetail({ task, order, check, assets, teams, zones = [], threats = [], client = null, ruleZone, time, onSelect, onStop, onRetime, onShowStored, routeTable = null, saved = [], onShowSwept, onFly }: Props) {
  if (!task && !order) {
    return (
      <aside className="inspector">
        <p className="inspector__empty">This order is no longer kept. The gateway's history has it.</p>
      </aside>
    )
  }
  // Open, a job's reports from while it was cut off are seen.
  if (task?.spec.type === 'job') seeCutOff(task)
  const first = task ?? order!.shares[0]
  const spec = first.spec
  const name = task ? task.name : `${teams.find((t) => t.id === order!.teamId)?.name ?? 'Team'}'s order`
  const later = task ? isScheduled(task, time) : order!.shares.some((t) => isScheduled(t, time))
  const live = task ? isActive(task) && !task.cancelRequested : order!.shares.some((t) => isActive(t) && !t.cancelRequested)
  const callsign = (id: string) => assets.find((a) => a.id === id)?.callsign ?? id
  const target = targetOf(spec)
  const given = first.history?.find((e) => e.kind === 'created')
  const status = task ? (task.error ? task.error.message : statusLabel(task)) : (order!.why ?? TASK_STATUS_LABEL[order!.status])
  const link = (id: string, text: string) => (
    <button className="prop-link" onClick={() => onSelect(id)}>
      {text}
    </button>
  )
  return (
    <aside className="inspector">
      <InspectorHead icon={<TaskGlyph type={spec.type} />} name={name} sub={`${TASK_DEFS[spec.type].label}${targetLabel(spec) ? ` ${targetLabel(spec)}` : ''}`}>
        {later && (
          <Tool
            label="Change its time"
            onClick={() => {
              const r = document.querySelector('.inspector__head')?.getBoundingClientRect()
              onRetime(r ? r.right - 200 : 0, r ? r.bottom + 2 : 0)
            }}
          >
            <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
              <circle cx="6" cy="6" r="4.5" fill="none" stroke="currentColor" strokeWidth="1.1" />
              <path d="M6 3.5V6l1.75 1.25" fill="none" stroke="currentColor" strokeWidth="1.1" strokeLinecap="round" />
            </svg>
          </Tool>
        )}
        {(later || live) && (
          <Tool label="Stop" danger onClick={onStop}>
            <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
              <rect x="3" y="3" width="6" height="6" rx="0.5" fill="currentColor" />
            </svg>
          </Tool>
        )}
      </InspectorHead>

      <Section title="Order">
        {task ? (
          <Prop label="Asset">{link(task.assetId, callsign(task.assetId))}</Prop>
        ) : (
          <Prop label="Team">{link(order!.teamId, teams.find((t) => t.id === order!.teamId)?.name ?? order!.teamId)}</Prop>
        )}
        {task?.parentId && <Prop label="Part of">{link(task.parentId, `${teams.find((t) => t.id === task.teamId)?.name ?? 'Team'}'s order`)}</Prop>}
        {targetLabel(spec) && <Prop label="Target">{target ? link(target, targetLabel(spec)!) : targetLabel(spec)}</Prop>}
        <Prop label="Status" tone={task?.error && task.error.code !== 'cancelled' ? 'warn' : undefined}>
          {status}
        </Prop>
        <Prop label="By">{whoFull(first.by, ruleZone)}</Prop>
        {given && (
          <Prop label="Given">
            <span title={zulu(given.at)}>{clockTime(given.at, time)}</span>
          </Prop>
        )}
        {first.startAt !== undefined && <Prop label="Starts">{timeText(first.startAt, time)}</Prop>}
        {first.endAt !== undefined && <Prop label="Ends">{timeText(first.endAt, time)}</Prop>}
      </Section>

      {task?.flight && task.flight.points.length >= 2 && (task.spec.type === 'moveTo' || task.spec.type === 'returnToBase') && (
        <RouteSection
          route={task.flight}
          unit={assets.find((a) => a.id === task.assetId)?.power === 'fuel' ? 'kg' : 'Wh'}
          zones={zones}
          threats={threats}
          client={client}
          time={time}
          epochMs={epoch()}
          onShowStored={onShowStored}
          proposal={task.proposal}
          onDecide={(use) => {
            const p = task.proposal
            if (!p || !client) return
            void client.request({ case: 'decideRoute', value: { taskId: task.id, proposalId: p.id, use } }).catch((e: unknown) => console.warn('decide route', e))
          }}
          table={routeTable}
          saved={saved}
          order={sweepable(task, assets)}
          onShowSwept={onShowSwept}
          onFly={onFly}
        />
      )}

      {check && (later || live) && (
        <Section title="Route ahead">
          {/* Hard limits first, then cautions, each by how far ahead: a square light in its level's colour, as on the
              asset's problem line, then what and where. Clear says the forecast it was walked through. */}
          <div className="ahead" role="list" aria-label="Route ahead">
            {check.findings.map((f) => (
              <div key={f.id} className={`ahead__row ahead__row--${f.hard ? 'warning' : 'caution'}`} role="listitem" title={f.hard ? 'A hard limit: never flown past' : 'A caution'}>
                <span className="ahead__mark" />
                <span className="ahead__text">
                  <span className="ahead__what">{f.what}</span>
                  {f.detail && <span className="ahead__detail"> · {f.detail}</span>}
                </span>
              </div>
            ))}
            {check.findings.length === 0 && (
              <div className="ahead__row" role="listitem">
                <span className="ahead__mark" />
                <span className="ahead__text">
                  <span className="ahead__what">Clear</span>
                  {check.forecast && <span className="ahead__detail"> · {check.forecast}</span>}
                </span>
              </div>
            )}
            {check.note && (
              <div className="ahead__row" role="listitem">
                <span className="ahead__mark" />
                <span className="ahead__text ahead__detail">{check.note}</span>
              </div>
            )}
          </div>
        </Section>
      )}

      {order && order.type === 'job' && spec.type === 'job' && spec.succession && (
        <Section title="Lead">
          {/* Who leads, then who takes over if the one before is lost, in turn. */}
          {spec.succession.map((id, i) => (
            <Prop key={id} label={i === 0 ? 'First' : `${i + 1}`}>
              <button className="prop-link" onClick={() => onSelect(id)}>
                {callsign(id)}
              </button>
              {leadOf(order) === id && <span className="prop-meta"> · leads</span>}
            </Prop>
          ))}
        </Section>
      )}

      {order && (
        <Section title={order.type === 'job' ? 'Stints' : 'Shares'}>
          {order.shares.map((t) => (
            <Prop key={t.id} label={t.name}>
              <button className="prop-link" onClick={() => onSelect(t.id)}>
                {callsign(t.assetId)}
              </button>
              <span className="prop-meta"> · {t.error ? t.error.message : jobStatus(t)}</span>
            </Prop>
          ))}
        </Section>
      )}

      {task && (
        <Section title="History">
          <div className="order-log" role="table" aria-label="History">
            {(task.history ?? []).map((e, i) => {
              const detail = logDetail(e)
              const bad = e.status === 'failed' || e.status === 'rejected'
              return (
                <div key={i} className="order-log__row" role="row">
                  <span className="order-log__time" role="cell" title={zulu(e.at)}>
                    {clockTime(e.at, time)}
                  </span>
                  <span className="order-log__what" role="cell">
                    <span className={bad ? 'order-log__what--warn' : undefined}>{logWhat(e)}</span>
                    {detail && <span className="order-log__detail"> · {detail}</span>}
                    {e.cutOff && <span className="order-log__who" title="Written while its node heard no operator"> · cut off</span>}
                    <span className="order-log__who"> · {whoFull(e.by, ruleZone)}</span>
                  </span>
                </div>
              )
            })}
          </div>
        </Section>
      )}
    </aside>
  )
}
