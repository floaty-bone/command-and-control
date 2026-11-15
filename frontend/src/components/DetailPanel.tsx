import Identity from './Identity'
import NatoIcon from './NatoIcon'
import { assetSidc } from '../data/symbology'
import { DISPOSITION_COLOR, hex } from '../lib/tokens'
import { emergencyOf } from '../data/identity'
import { AgentAuthority, type AgentPresence } from '../gen/c2/v1alpha/api_pb'
import JobForm from './JobForm'
import { agentLabel } from '../lib/useAgent'
import { CONTINGENCY_ACTIVITY, kindLabel, type Asset } from '../data/assets'
import { problemsOf } from '../data/attention'
import { DISPOSITION_LABEL } from '../data/disposition'
import { metresBetween } from '../data/geo'
import { isRearming, munitionFor } from '../data/supplies'
import type { Track } from '../data/tracks'
import { isInside, type Zone } from '../data/zones'
import type { ActivityEvent } from '../lib/useActivity'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { activity, catalogFor, countdown, statusLabel, TASK_DEFS, TASK_STATUS_LABEL, targetLabel, whoOf, type Task, type TaskSpec, type TaskType } from '../data/tasks'
import { clockTime, shortTime, type When } from '../data/when'
import ScheduledOrder from './ScheduledOrder'
import type { Sample } from '../lib/useTelemetry'
import { openTelemetryWindow } from '../lib/windows'
import { InspectorHead, Prop, RowButton, Section, Tool } from './Inspector'
import TaskGlyph from './TaskGlyph'
import { heldText, onboardLine, orderReadyText, shortName, TIER_ORDER, type HeldData, type HeldSource } from '../data/onboard'
import { sizeText, type SourceTier } from '../data/sources'
import VideoTile from './VideoTile'
import WhenTool from './WhenTool'
import RouteTool from './RouteTool'
import type { OrderCheck, Plan, ReadyLine, RouteTable, SavedPreset } from '../data/route'
import type { Divert, Performance, Reach } from '../gen/c2/v1alpha/api_pb'
import PerformanceSection from './PerformanceSection'

interface Props {
  asset: Asset | null
  /** The map draws NATO symbols: the header shows the asset's, in place of its health dot. */
  natoSymbols?: boolean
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
  /** For what it is among: the zones it is in, the tracks around it. */
  zones: Zone[]
  tracks: Track[]
  /** Selects a zone or track it is linked to. */
  onSelect: (id: string) => void
  /** What has happened to it lately, newest first. */
  activity: ActivityEvent[]
  /** An engage order for it, waiting for the operator to confirm. */
  engage: Extract<TaskSpec, { type: 'engage' }> | null
  onConfirmEngage: () => void
  onCancelEngage: () => void
  /** When the next order goes. */
  when: When
  onWhen: (w: When) => void
  /** Its orders for later, soonest first, each moved, started or stopped before it starts. */
  scheduled: Task[]
  onReschedule: (taskId: string, w: When) => void
  onStartNow: (task: Task) => void
  onCancelTask: (taskId: string) => void
  /** The agent its node runs, if one does (NODE_AGENT_PLAN step 2), and opening the agent panel on it. */
  agent: AgentPresence | null
  onOpenAgent: () => void
  /** The job its agent is carrying out (step 4), the form to give one open or not, and giving and stopping one. */
  job: Task | null
  jobOpen: boolean
  onJobOpen: (open: boolean) => void
  onGiveJob: (spec: Extract<TaskSpec, { type: 'job' }>, untilMs: number) => Promise<unknown>
  /** What its node holds on board for it (WEATHER_PLAN.md step 3), if its node says. */
  held: HeldData | null
  /** Each source's lease end by its id, seconds on the node's clock: past, no fetcher is heard (MESH_DATA_PLAN.md
   *  step 6), and its line says since when it is cut off from newer data. */
  leases?: ReadonlyMap<string, number>
  /** The live order's route check: its data along the route shows in On board (MESH_DATA_PLAN.md step 1). */
  orderCheck?: OrderCheck
  /** What the next order's route is planned for (ROUTE_PLANNING_PLAN step 1.2). */
  route: RouteToolProps
  /** Its vehicle's performance model as its node works it out now (step 2.1); null without one, undefined while asked. */
  performance: Performance | null | undefined
  /** Its reach through the wind and divert table from its node (step 3.3); null without one, undefined while asked. */
  reach?: Reach | null | undefined
  /** Takes or turns down a refit waiting for an operator (step 2.3), by its proposal's id. */
  onDecideFit: (proposalId: string, accept: boolean) => void
}

/** The Route tool's own props, passed through as one. */
export interface RouteToolProps {
  plan: Plan
  table: RouteTable | null
  saved: SavedPreset[]
  onChange: (p: Plan) => void
  onSave: (name: string) => void
}

/** How far around it a track counts as near, in metres. */
const NEAR_M = 1000

/**
 * An asset's panel. The system runs itself, so what an operator works from is short: what the asset is
 * doing, what it can be told to do, and (only when there is one) a problem with the machine. Its
 * telemetry is there on request, behind the gauge in the header, and opens on another screen from
 * there; every asset opens on the panel, not the telemetry.
 */
export default function DetailPanel(props: Props) {
  const { asset, time, task, failure, picking, onOrder, onStop, onCancel, onResume } = props
  const { zones, tracks, onSelect, activity: events, engage, onConfirmEngage, onCancelEngage, when, onWhen } = props
  const { scheduled, onReschedule, onStartNow, onCancelTask, agent, onOpenAgent, job, jobOpen, onJobOpen, onGiveJob, route } = props
  // A job needs an agent that may at least propose: one that only looks takes none.
  const takesJobs = !!agent?.up && (agent.authority === AgentAuthority.ACT || agent.authority === AgentAuthority.PROPOSE)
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
  const doing = health === 'offline' ? HEALTH_LABEL.offline : asset.source ? HEALTH_LABEL[health] : activity(asset, task, time)

  return (
    <aside className="inspector">
      <InspectorHead icon={props.natoSymbols ? <NatoIcon sidc={assetSidc(asset)} color={hex(DISPOSITION_COLOR[asset.disposition])} /> : <span className={`dot dot--${HEALTH_DOT[health]}`} />} name={asset.callsign} sub={`${kindLabel(asset)} · ${doing}${asset.flags?.exercise ? ' · Exercise' : ''}${asset.flags?.simulated ? ' · Sim' : ''}`}>
        {/* Telemetry opens in a window of its own, sized for it, to keep on another screen. */}
        <Tool label="Open telemetry in a new window" onClick={() => openTelemetryWindow(asset.id)}>
          <GaugeIcon />
        </Tool>
      </InspectorHead>

      {(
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

          {/* What it sees, which is what an operator decides on. */}
          {asset.video && (
            <Section title="Video">
              <VideoTile key={asset.id} video={asset.video} name={asset.callsign} />
            </Section>
          )}

          {/* An engage waits here for the operator's word: what, at whom, how far. */}
          {engage && <EngageReview asset={asset} spec={engage} tracks={tracks} onConfirm={onConfirmEngage} onCancel={onCancelEngage} />}

          {/* What it can be told to do comes first. One from outside takes no orders. */}
          {!asset.source && (
            <Section
              title={task ? 'Retask' : 'Orders'}
              tools={
                !ap?.contingency && (
                  <>
                    {/* An aircraft's route is planned by its node, from the preset and settings set here. */}
                    {asset.kind === 'air' && <RouteTool {...route} vehicle={props.performance && { ...props.performance.limitTexts, ...props.performance.limits }} vehicleName={props.performance ? `the ${props.performance.name.toLowerCase()}` : undefined} />}
                    <WhenTool when={when} now={time} onChange={onWhen} />
                  </>
                )
              }
            >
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
              {task.by && <Prop label="By">{whoOf(task.by)}</Prop>}
              {task.progress !== undefined && <Prop label="Progress">{Math.round(task.progress * 100)}%</Prop>}
              {task.remainingM !== null && <Prop label="Remaining">{(task.remainingM / 1000).toFixed(1)} km</Prop>}
              {task.note && (
                // A strike's report or where a sortie is says what happened; anything else is a caution.
                <Prop label="Note" tone={task.spec.type === 'engage' ? undefined : 'warn'}>
                  {task.note}
                </Prop>
              )}
            </Section>
          )}
          {/* What it has left to fire, and its turnaround at home. */}
          {asset.munitions && (
            <Section title="Munitions">
              {asset.munitions.map((m) => (
                <Prop key={m.id} label={m.name} tone={m.quantity === 0 && !m.oneWay ? 'warn' : m.quantity === m.capacity ? 'quiet' : undefined}>
                  {m.oneWay ? (m.quantity > 0 ? 'Ready' : 'None') : m.quantity === 0 ? 'None' : `${m.quantity} of ${m.capacity}`}
                </Prop>
              ))}
              {isRearming(asset, time) && <Prop label="Rearming">{countdown((asset.rearmUntil ?? time) - time)}</Prop>}
            </Section>
          )}
          {/* What it will do later, each with when, to move, start now or stop before it starts. */}
          {scheduled.length > 0 && (
            <Section title="Scheduled">
              {[...scheduled]
                .sort((a, b) => (a.startAt ?? 0) - (b.startAt ?? 0))
                .map((t) => (
                  <ScheduledOrder
                    key={t.id}
                    name={t.name}
                    what={[TASK_DEFS[t.spec.type].label, targetLabel(t.spec)].filter(Boolean).join(' · ')}
                    startAt={t.startAt ?? time}
                    endAt={t.endAt}
                    now={time}
                    onMove={(w) => onReschedule(t.id, w)}
                    onStartNow={() => onStartNow(t)}
                    onStop={() => onCancelTask(t.id)}
                  />
                ))}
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

          {/* Its node's agent: what it runs and what it is doing; the panel opens on it to talk to it. */}
          {agent?.up && (
            <Section
              title="Agent"
              tools={
                takesJobs &&
                !jobOpen && (
                  <Tool label="Give a job" onClick={() => onJobOpen(true)}>
                    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                      <path d="M6 1.5v9M1.5 6h9" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                    </svg>
                  </Tool>
                )
              }
            >
              <Prop label={agent.model}>
                <button className="prop-link" title={agent.qualification} onClick={onOpenAgent}>
                  {agentLabel(agent).split(' · ').at(-1)} · {agent.doing || 'Idle'}
                </button>
              </Prop>
              {job && job.spec.type === 'job' && (
                <Prop label="Job">
                  <span className="prop-text" title={job.spec.intent}>
                    {job.note || job.spec.intent}
                  </span>
                  {!job.cancelRequested && (
                    <RowButton onClick={() => onCancelTask(job.id)} title="Stop this job and its orders">
                      Stop
                    </RowButton>
                  )}
                </Prop>
              )}
              {jobOpen && (
                <JobForm
                  assetId={asset.id}
                  agent={agent}
                  zones={zones.map((z) => ({ id: z.id, name: z.name }))}
                  onGive={onGiveJob}
                  onClose={() => onJobOpen(false)}
                />
              )}
            </Section>
          )}

          <AssetContext asset={asset} task={task} zones={zones} tracks={tracks} onSelect={onSelect} />

          {props.reach ? <Diverts reach={props.reach} /> : props.reach === undefined && <Pending title="Diverts" />}

          {props.performance ? (
            <PerformanceSection perf={props.performance} onDecide={props.onDecideFit} />
          ) : (
            props.performance === undefined && <Pending title="Performance" />
          )}

          {props.held && <OnBoard held={props.held} time={time} onSelect={onSelect} order={props.orderCheck?.ready ?? []} leases={props.leases} />}

          <Identity transponder={asset.transponder} altIds={asset.altIds} emergency={emergencyOf(asset)} />

          {/* What happened while no one was looking: on request. */}
          {events.length > 0 && (
            <Section title="Activity" closed>
              {events.map((e, i) => (
                <Prop key={`${e.t}-${i}`} label={shortTime(e.t, time)} tone={e.warn ? 'warn' : undefined} wrap>
                  {e.orderId ? (
                    <button className="prop-link" title="Open this order" onClick={() => onSelect(e.orderId!)}>
                      {e.text}
                    </button>
                  ) : (
                    e.text
                  )}
                </Prop>
              ))}
            </Section>
          )}
        </>
      )}
    </aside>
  )
}

/**
 * An engage, held for the operator's word: the target, what it is and how far, and the two answers.
 * Enter is not bound: a strike is a click on purpose. Esc abandons it.
 */
function EngageReview(props: { asset: Asset; spec: Extract<TaskSpec, { type: 'engage' }>; tracks: Track[]; onConfirm: () => void; onCancel: () => void }) {
  const { asset, spec, tracks, onConfirm, onCancel } = props
  const track = tracks.find((t) => t.id === spec.trackId)
  const km = track ? (metresBetween(asset.lat, asset.lon, track.lat, track.lon) / 1000).toFixed(1) : null
  const m = munitionFor(asset)
  return (
    <div className="inspector__strip inspector__strip--danger" role="alertdialog" aria-label="Confirm engage">
      <span className="inspector__strip-text">
        {/* Spending the airframe is said first: it is what the operator is agreeing to. */}
        {m?.oneWay && <>{asset.callsign} won't come back. </>}
        Engage <strong>{spec.trackName}</strong>
        {track && ` · ${DISPOSITION_LABEL[track.disposition]} · ${km} km`}
        {m && !m.oneWay && ` · ${m.name}`}
      </span>
      <RowButton onClick={onCancel} title="Cancel (Esc)">
        Cancel
      </RowButton>
      <button className="btn prop-button prop-button--danger" onClick={onConfirm}>
        Engage
      </button>
    </div>
  )
}

/**
 * What it is among, fused to a few links, as an object's linked objects are listed beside it: the zones
 * it is in, the track its order is about, and the tracks near it. Shown only when there is any.
 */
function AssetContext(props: { asset: Asset; task: Task | null; zones: Zone[]; tracks: Track[]; onSelect: (id: string) => void }) {
  const { asset, task, zones, tracks, onSelect } = props
  const inside = zones.filter((z) => isInside(z, asset))
  const targetId = task && 'trackId' in task.spec ? task.spec.trackId : null
  const target = targetId ? tracks.find((t) => t.id === targetId) : undefined
  const near = tracks
    .filter((t) => t.id !== targetId)
    .map((t) => ({ t, m: metresBetween(asset.lat, asset.lon, t.lat, t.lon) }))
    .filter((n) => n.m <= NEAR_M)
    .sort((a, b) => a.m - b.m)
  if (!inside.length && !target && !near.length) return null
  const link = (id: string, name: string) => (
    <button key={id} className="prop-link" onClick={() => onSelect(id)}>
      {name}
    </button>
  )
  return (
    <Section title="Context">
      {inside.length > 0 && (
        <Prop label={inside.length > 1 ? 'Zones' : 'Zone'} wrap>
          {inside.map((z) => link(z.id, z.name))}
        </Prop>
      )}
      {target && <Prop label="Target">{link(target.id, target.name)}</Prop>}
      {near.length > 0 && (
        <Prop label="Near" wrap>
          {near.slice(0, 3).map(({ t, m }) => (
            <span key={t.id}>
              {link(t.id, t.name)} <span className="prop-meta">{(m / 1000).toFixed(1)} km</span>
            </span>
          ))}
          {near.length > 3 && <span className="prop-meta">+{near.length - 3}</span>}
        </Prop>
      )}
    </Section>
  )
}

/** The rows the Diverts list shows before saying how many more. */
const DIVERTS_SHOWN = 12

/** A site as the list names it: an airfield by its code where it has one ("GMMX"), else its name. */
function siteName(d: Divert): string {
  return /^[A-Z0-9]{3,4} /.test(d.name) ? d.name.split(' ')[0] : d.name
}

const kmText = (m: number) => (m < 10_000 ? `${(m / 1000).toFixed(1)} km` : `${Math.round(m / 1000)} km`)

/**
 * Where it could land now (ROUTE_PLANNING_PLAN step 3.3): folded, the best site and what it would have left there
 * in its header; opened, every site ranked, those it can't use last, dimmed, each with why.
 */
/**
 * A section the node is still working out, where it will be: the operator sees at once that it is coming, rather
 * than the panel taking a new shape seconds after the click. Folded, as the section it stands in for starts.
 */
function Pending({ title }: { title: string }) {
  return (
    <Section title={title} closed tools={<span className="section-note section-note--pending">Working out…</span>}>
      <Prop label="">
        <span className="prop-dim">Asked of its node</span>
      </Prop>
    </Section>
  )
}

function Diverts({ reach }: { reach: Reach }) {
  const best = reach.diverts.find((d) => !d.why)
  const note = best ? `${siteName(best)} · ${kmText(best.distanceM)} · ${Math.round(best.leftPercent)}%` : reach.note ? 'Over its ceiling' : 'None in reach'
  const hidden = reach.diverts.length - DIVERTS_SHOWN
  return (
    <Section
      title="Diverts"
      closed
      tools={
        <span className={`section-note${best ? '' : ' section-note--warn'}`} title={best ? `${best.name}: ${Math.round(best.left)} ${reach.unit} left there, reserve ${Math.round(reach.reserveAtDivert)}%` : `Reserve ${Math.round(reach.reserveAtDivert)}%`}>
          {note}
        </span>
      }
    >
      {reach.note && (
        <Prop label="Reach" tone="warn">
          <span className="prop-text" title={reach.note}>
            {reach.note}
          </span>
        </Prop>
      )}
      {reach.diverts.slice(0, DIVERTS_SHOWN).map((d) => (
        <Prop key={d.siteId} label={siteName(d)} tone={d.why ? 'quiet' : undefined}>
          {d.why ? (
            <span className="prop-text" title={`${d.name} · ${kmText(d.distanceM)}: ${d.why}`}>
              {d.why}
            </span>
          ) : (
            <span title={`${d.name}: ${Math.round(d.left)} ${reach.unit} left, wind ${Math.round(d.windMps)} m/s`}>
              {kmText(d.distanceM)} <span className="prop-meta">{`${Math.round(d.timeS / 60)} min · ${Math.round(d.leftPercent)}%`}</span>
            </span>
          )}
        </Prop>
      ))}
      {hidden > 0 && (
        <Prop label="" tone="quiet">
          {`+${hidden} more`}
        </Prop>
      )}
      {!reach.windHeld && (
        <Prop label="Wind" tone="quiet">
          None held: calm air
        </Prop>
      )}
    </Section>
  )
}

/**
 * What its node holds on board to decide with (WEATHER_PLAN.md step 3): folded to one quiet line in its header,
 * opened, one line per source. A run two behind is said in the warning colour, folded or not.
 */
function OnBoard({ held, time, onSelect, order, leases }: { held: HeldData; time: number; onSelect: (id: string) => void; order: ReadyLine[]; leases?: ReadonlyMap<string, number> }) {
  const line = onboardLine(held, time)
  const ready = order.length ? orderReadyText(order, time) : null
  return (
    <Section title="On board" closed tools={<span className={`section-note${line.warn ? ' section-note--warn' : ''}`}>{line.text}</span>}>
      {ready && (
        // The live order's data along its route, as this node holds it (MESH_DATA_PLAN.md step 1).
        <Prop label="Order" tone={ready.warn ? 'warn' : undefined}>
          <span title={ready.title}>
            {ready.text}
            {/* Short, and its node off a cable: what it lacks waits for one (MESH_DATA_PLAN.md step 3). */}
            {ready.warn && held.sources.some((s) => s.waitsBytes > 0) && ' · waits for cable'}
          </span>
        </Prop>
      )}
      {byTier(held.sources).map(({ s, first }) => {
        const t = heldText(s, time)
        // No fetcher heard for it (MESH_DATA_PLAN.md step 6): what is held is all there is, since its lease ended.
        const lease = leases?.get(s.sourceId) ?? 0
        if (lease > 0 && lease <= time && !s.edition) t.meta = `cut off since ${clockTime(lease, time).slice(0, -3)}`
        // One line per source under its tier (CRITICAL_DATA_PLAN.md step 5): the tier said on its first.
        return (
          <Prop key={s.sourceId} label={first && s.tier ? TIER_LABEL[s.tier] : ''} tone={t.warn ? 'warn' : undefined}>
            <button className="prop-link" title={`${s.name}${s.edition ? `, ${s.edition}` : ''}${t.title ? `, ${t.title}` : ''}: source details`} onClick={() => onSelect(s.sourceId)}>
              {`${shortName(s)} ${t.text}`}
            </button>
            {t.meta && <span className="prop-meta">{t.meta}</span>}
          </Prop>
        )
      })}
      <Prop label="Held">
        <span title={`On ${held.node}`}>{sizeText(held.bytes)}</span>
      </Prop>
    </Section>
  )
}

const TIER_LABEL: Record<SourceTier, string> = { static: 'Static', cycled: 'Cycled', updated: 'Updated', event: 'Event', perishable: 'Perishable' }

/** Sources slowest tier first, each marked when it is the first of its tier. */
function byTier(sources: HeldSource[]): { s: HeldSource; first: boolean }[] {
  const rank = (s: HeldSource) => (s.tier ? TIER_ORDER.indexOf(s.tier) : TIER_ORDER.length)
  const sorted = [...sources].sort((a, b) => rank(a) - rank(b))
  return sorted.map((s, i) => ({ s, first: i === 0 || sorted[i - 1].tier !== s.tier }))
}

/** A dial with its needle: the telemetry, on request. */
const GaugeIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
    <path d="M1.5 9.5a4.5 4.5 0 1 1 9 0M6 9.5 8.5 5.5" fill="none" stroke="currentColor" strokeWidth="1" />
  </svg>
)
