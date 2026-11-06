import { useState } from 'react'
import type { AgentPresence } from '../gen/c2/v1alpha/api_pb'
import type { Asset } from '../data/assets'
import { problemsOf } from '../data/attention'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { activity, isActive, jobStatus, targetLabel, TASK_DEFS, TASK_STATUS_LABEL, taskFor, whoOf, type Task, type TaskType } from '../data/tasks'
import type { When } from '../data/when'
import ScheduledOrder from './ScheduledOrder'
import { leadOf, teamCatalog, type TeamOrder } from '../data/teamOrders'
import JobForm from './JobForm'
import type { TaskSpec } from '../data/tasks'
import { membersOf, TEAM_NAME_MAX, teamHealth, teamHealthText, teamOf, type Team } from '../data/teams'
import ContextMenu from './ContextMenu'
import { InspectorHead, Prop, RowButton, Section, Tool, TrashIcon } from './Inspector'
import TaskGlyph from './TaskGlyph'
import WhenTool from './WhenTool'
import RouteTool from './RouteTool'
import type { RouteToolProps } from './DetailPanel'

interface Props {
  team: Team
  teams: Team[]
  assets: Asset[]
  tasks: Task[]
  time: number
  onSelect: (id: string) => void
  onRename: (name: string) => void
  /** The members as they should be now. */
  onSetMembers: (memberIds: string[]) => void
  /** Puts an asset in the team, out of any other it is in. */
  onAdd: (assetId: string) => void
  /** Asks, in a popover at the point given, whether to disband it. */
  onDisband: (x: number, y: number) => void
  /** The team's latest order, running or not. */
  order: TeamOrder | null
  /** The order being placed on the map, if one is. */
  picking: TaskType | null
  onOrder: (type: TaskType) => void
  onCancel: () => void
  onStop: () => void
  /** When the next order goes. */
  when: When
  onWhen: (w: When) => void
  /** Moves the team's order for later, every share of it, in place. */
  onReschedule: (taskId: string, w: When) => void
  /** Set by Rename… or a new team: the name takes the keyboard. */
  intent: { type: 'rename'; n: number } | null
  /**
   * The most a member's agent may do, if any member's node has one that may take a job (NODE_AGENT_PLAN step 6),
   * the job form open or not, giving one, and the zones it may be kept in.
   */
  agent: AgentPresence | null
  jobOpen: boolean
  onJobOpen: (open: boolean) => void
  onGiveJob: (spec: Extract<TaskSpec, { type: 'job' }>, untilMs: number) => Promise<unknown>
  zones: { id: string; name: string }[]
  /** What the next order's route is planned for, for every member's share (ROUTE_PLANNING_PLAN step 1.2). */
  route: RouteToolProps
}

/**
 * The right panel for a selected team: its members' problems in one place first, as an asset's panel
 * puts its own, then who is in it and what each is doing, each one click from its own panel. Mounted
 * per team and per menu request, like a zone's, so a name draft never carries over.
 */
export default function TeamDetail(props: Props) {
  const { team, teams, assets, tasks, time, onSelect, onRename, onSetMembers, onAdd, onDisband, intent } = props
  const { order, picking, onOrder, onCancel, onStop, when, onWhen, onReschedule, agent, jobOpen, onJobOpen, onGiveJob, zones, route } = props
  // The + in Members: the assets it could take, where the + is.
  const [adding, setAdding] = useState<{ x: number; y: number } | null>(null)

  const members = membersOf(team, assets)
  const health = teamHealth(members)
  // Every member's problems, said with whose they are, warnings first.
  const problems = members
    .flatMap((a) => problemsOf(a, time).map((p) => ({ ...p, who: a.callsign, key: `${a.id}:${p.id}` })))
    .sort((a, b) => (a.level === b.level ? 0 : a.level === 'warning' ? -1 : 1))
  // Assets it could take: ours, not in it already. Those in no team come first; one from another team says which.
  const others = assets.filter((a) => !a.source && !team.memberIds.includes(a.id))
  const candidates = [...others.filter((a) => !teamOf(teams, a.id)), ...others.filter((a) => teamOf(teams, a.id))]
  const live = order && isActive({ status: order.status } as Task) ? order : null
  const later = order?.status === 'scheduled'
  const catalog = teamCatalog(members)
  const callsign = (id: string) => assets.find((a) => a.id === id)?.callsign ?? '—'

  return (
    <aside className="inspector">
      <InspectorHead
        icon={<span className={`dot dot--${HEALTH_DOT[health]}`} />}
        name={team.name}
        sub={`Team · ${members.length} ${members.length === 1 ? 'asset' : 'assets'}${health === 'healthy' ? '' : ` · ${teamHealthText(members)}`}`}
        rename={{ max: TEAM_NAME_MAX, onRename, focus: intent?.n }}
      >
        <Tool
          label="Disband team (Del)"
          danger
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            onDisband(r.right - 220, r.bottom + 4)
          }}
        >
          <TrashIcon />
        </Tool>
      </InspectorHead>

      {problems.length > 0 && (
        <div className="attention" role="status">
          {problems.map((p) => (
            <div key={p.key} className={`attention__row attention__row--${p.level}`}>
              <span className="attention__mark" />
              <span className="attention__what">
                {p.who} <span className="attention__sub">{p.what}</span>
              </span>
              <span className="attention__detail">{p.detail}</span>
            </div>
          ))}
        </div>
      )}

      {/* One order for the whole team, split between its members: what any of them can do, but Engage. */}
      {catalog.length > 0 && (
        <Section
          title={live ? 'Retask' : 'Orders'}
          tools={
            <>
              <RouteTool {...route} />
              <WhenTool when={when} now={time} onChange={onWhen} />
              {/* A job for the team, led by one member's agent, which orders the rest (NODE_AGENT_PLAN step 6). */}
              {agent && !jobOpen && (
                <Tool label="Give the team a job" onClick={() => onJobOpen(true)}>
                  <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                    <path d="M6 1.5v9M1.5 6h9" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                  </svg>
                </Tool>
              )}
            </>
          }
        >
          <div className="order-grid" role="group" aria-label="Team orders">
            {catalog.map((type) => (
              <button
                key={type}
                className="order-grid__item"
                aria-pressed={picking === type}
                title={picking === type ? 'Cancel (Esc)' : `${TASK_DEFS[type].label}, split between the team`}
                onClick={() => (picking === type ? onCancel() : onOrder(type))}
              >
                <TaskGlyph type={type} />
                {TASK_DEFS[type].label}
              </button>
            ))}
          </div>
          {agent && jobOpen && <JobForm assetId={team.id} agent={agent} zones={zones} onGive={onGiveJob} onClose={() => onJobOpen(false)} />}
        </Section>
      )}

      {order && (
        <Section
          title={live ? 'Order' : later ? 'Scheduled' : 'Last order'}
          tools={
            live && (
              <RowButton onClick={onStop} title="Stop every member's share">
                Stop
              </RowButton>
            )
          }
        >
          {/* For later: when, for the whole team, moved, started or stopped as one. */}
          {later ? (
            <ScheduledOrder
              name={order.shares[0].name}
              what={[TASK_DEFS[order.type].label, targetLabel(order.shares[0].spec)].filter(Boolean).join(' · ')}
              startAt={order.shares[0].startAt ?? time}
              endAt={order.shares[0].endAt}
              now={time}
              onMove={(w) => onReschedule(order.id, w)}
              onStartNow={() => {
                const end = order.shares[0].endAt
                onReschedule(order.id, { start: null, end: end ? { at: end } : null })
              }}
              onStop={onStop}
            />
          ) : (
            <>
              <Prop label={order.shares[0].name}>{TASK_DEFS[order.type].label}</Prop>
              {targetLabel(order.shares[0].spec) && <Prop label="Target">{targetLabel(order.shares[0].spec)}</Prop>}
              <Prop label="Status" tone={order.why ? 'warn' : undefined}>
                {order.why ?? TASK_STATUS_LABEL[order.status]}
              </Prop>
              {leadOf(order) && <Prop label="Lead">{callsign(leadOf(order)!)}</Prop>}
            </>
          )}
          {order.by && <Prop label="By">{whoOf(order.by)}</Prop>}
          {order.progress !== undefined && <Prop label="Progress">{Math.round(order.progress * 100)}%</Prop>}
          {/* Each member's share: whose, how far it has got. */}
          {order.shares.map((t) => (
            <button key={t.id} className="prop-pick" onClick={() => onSelect(t.assetId)}>
              {callsign(t.assetId)}
              <span className="prop-meta">
                {t.spec.type === 'search' && t.spec.lanes ? `Strip ${t.spec.lane! + 1} of ${t.spec.lanes} · ` : ''}
                {t.error ? t.error.message : jobStatus(t)}
              </span>
            </button>
          ))}
        </Section>
      )}

      {/* Who is in it: each one click from its own panel, × to take it out. An asset joins from the
          quiet row under them, or dragged in from the list. */}
      <Section title="Members" onDropId={(id) => others.some((a) => a.id === id) && onAdd(id)}>
        {members.length ? (
          members.map((a) => {
            const h = healthOf(a)
            return (
              <div key={a.id} className="team-member">
                <button className="prop-pick team-member__pick" onClick={() => onSelect(a.id)}>
                  <span className={`dot dot--${HEALTH_DOT[h]}`} />
                  {a.callsign}
                  <span className="prop-meta">{h === 'offline' ? HEALTH_LABEL.offline : activity(a, taskFor(tasks, a.id), time)}</span>
                </button>
                <button
                  className="team-member__remove"
                  aria-label={`Take ${a.callsign} out of ${team.name}`}
                  title="Take out of the team"
                  onClick={() => onSetMembers(team.memberIds.filter((id) => id !== a.id))}
                >
                  <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
                    <path d="M1 1l6 6M7 1L1 7" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" />
                  </svg>
                </button>
              </div>
            )
          })
        ) : (
          <p className="prop-empty">None yet: drag assets here</p>
        )}
        {candidates.length > 0 && (
          <button
            className="prop-pick team-add"
            aria-expanded={adding !== null}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect()
              setAdding(adding ? null : { x: r.left + 12, y: r.bottom })
            }}
          >
            <svg className="team-add__icon" width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
              <path d="M4 .5v7M.5 4h7" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
            </svg>
            Add asset
          </button>
        )}
      </Section>
      {adding && (
        <ContextMenu
          x={adding.x}
          y={adding.y}
          items={candidates.map((a) => ({ label: a.callsign, meta: teamOf(teams, a.id)?.name, onSelect: () => onAdd(a.id) }))}
          onClose={() => setAdding(null)}
        />
      )}
    </aside>
  )
}
