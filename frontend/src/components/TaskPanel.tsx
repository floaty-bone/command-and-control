import { useState } from 'react'
import { timeText } from '../data/when'
import type { Asset } from '../data/assets'
import { unseenCutOff } from '../lib/seenReports'
import { isActive, isScheduled, jobStatus, leftText, TASK_DEFS, TASK_STATUS_LABEL, whoOf, type Task, type TaskStatus } from '../data/tasks'
import { leadOf, type TeamOrder } from '../data/teamOrders'
import type { Team } from '../data/teams'
import type { MenuTarget } from '../lib/menus'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
import Select from './Select'

/** Status dot: amber through the handshake and for refusals and failures, green once running, grey once over. */
const DOT: Record<TaskStatus, string> = {
  scheduled: 'idle',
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
  /** Orders given to teams: each a row over its members' shares. */
  teamOrders: TeamOrder[]
  teams: Team[]
  assets: Asset[]
  /** The node's clock, for how long an order for later has to go. */
  time: number
  selectedId: string | null
  onSelect: (id: string) => void
  onStop: (assetId: string) => void
  /** Stop one order by its id: an order for later, before it starts. */
  onCancelTask: (taskId: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

/** A row: an order to one asset, or a team's order with its shares under it. */
type Row = { task: Task } | { order: TeamOrder }

/** The filters over the table: status, asset and who, each any or one value. */
type Filters = { status: string; asset: string; by: string }
const ANY: Filters = { status: '', asset: '', by: '' }

export default function TaskPanel({ tasks, teamOrders, teams, assets, time, selectedId, onSelect, onStop, onCancelTask, onMenu }: Props) {
  const [filters, setFilters] = useState<Filters>(ANY)
  if (!tasks.length) {
    return <p className="sidebar__empty">Select an asset, then New Task.</p>
  }
  // Newest at the top of each group: what is running matters more than history, and only the
  // latest of that history, so the list shows what just happened.
  const newest = [...tasks].reverse()

  const callsign = (t: Task) => assets.find((a) => a.id === t.assetId)?.callsign ?? '—'
  const teamName = (o: TeamOrder) => teams.find((t) => t.id === o.teamId)?.name ?? 'Team'
  // A job with reports from while its node was cut off says so until they are opened; a running one says what its
  // agent last reported.
  const status = (t: Task) => {
    const missed = t.spec.type === 'job' ? unseenCutOff(t) : 0
    if (missed) return `Cut off: ${missed}`
    // Given here, its asset's node still planning its route: how long so far, so it reads as under way.
    if (t.planning) return `Planning route · ${Math.max(0, Math.round((Date.now() - t.planning.since) / 1000))} s`
    return t.error ? t.error.message : jobStatus(t)
  }
  // An order for later says when it starts, as a time: the countdown is the next column's.
  // A team's job running says who leads it.
  const leadText = (o: TeamOrder) => {
    const lead = leadOf(o)
    return lead ? `Lead: ${assets.find((a) => a.id === lead)?.callsign ?? lead}` : null
  }
  const statusOf = (r: Row) =>
    later(r) ? `Starts ${timeText(startAt(r), time)}` : 'task' in r ? status(r.task) : (r.order.why ?? leadText(r.order) ?? TASK_STATUS_LABEL[r.order.status])
  const missedTitle = (r: Row) => {
    const n = 'task' in r && r.task.spec.type === 'job' ? unseenCutOff(r.task) : 0
    return n ? `${n} reported while cut off, not yet opened` : undefined
  }
  const stateOf = (r: Row) => ('task' in r ? r.task.status : r.order.status)
  const nameOf = (r: Row) => ('task' in r ? r.task.name : r.order.shares[0].name)
  const whoOfRow = (r: Row) => whoOf('task' in r ? r.task.by : r.order.by)
  const typeOf = (r: Row) => ('task' in r ? r.task.spec.type : r.order.type)
  const assigned = (r: Row) => ('task' in r ? callsign(r.task) : teamName(r.order))
  const live = (r: Row) => isActive({ status: stateOf(r) } as Task)
  const later = (r: Row) => ('task' in r ? isScheduled(r.task, time) : r.order.shares.some((t) => isScheduled(t, time)))
  const startAt = (r: Row) => ('task' in r ? r.task : r.order.shares[0]).startAt ?? 0
  // The order itself selected, or what it was given to.
  const selected = (r: Row) => ('task' in r ? r.task.id === selectedId || r.task.assetId === selectedId : r.order.id === selectedId || r.order.teamId === selectedId)
  const remaining = (r: Row) => ('task' in r ? r.task.remainingM : null)
  const stoppable = (r: Row) => ('task' in r ? !r.task.cancelRequested : r.order.shares.some((t) => isActive(t) && !t.cancelRequested))
  const columns: Column<Row>[] = [
    // A team order has no number of its own: its shares, under it, have theirs. It sorts by its first.
    { label: 'ID', width: '30px', numeric: true, cell: (r) => ('task' in r ? nameOf(r).replace(/^TASK-/, '') || '—' : ''), sort: (a, b) => byText(nameOf(a), nameOf(b)) },
    { label: 'Order', width: 'minmax(0, 0.9fr)', primary: true, cell: (r) => <span>{TASK_DEFS[typeOf(r)].label}</span>, sort: (a, b) => byText(TASK_DEFS[typeOf(a)].label, TASK_DEFS[typeOf(b)].label) },
    { label: 'Asset', width: '62px', cell: (r) => <span className="code">{assigned(r)}</span>, sort: (a, b) => byText(assigned(a), assigned(b)) },
    { label: 'By', width: '40px', cell: (r) => <span>{whoOfRow(r)}</span>, sort: (a, b) => byText(whoOfRow(a), whoOfRow(b)) },
    {
      label: 'Status',
      width: 'minmax(0, 1.1fr)',
      cell: (r) => {
        const failed = 'task' in r ? r.task.error : r.order.why ? { code: r.order.status } : null
        const tone = failed ? (failed.code === 'cancelled' ? 'quiet' : 'warn') : null
        return (
          <>
            <span className={`dot dot--${DOT[stateOf(r)]}`} />
            <span className={tone ? `table__${tone}` : undefined} title={missedTitle(r) ?? statusOf(r)}>
              {statusOf(r)}
            </span>
          </>
        )
      },
      sort: (a, b) => byText(statusOf(a), statusOf(b)),
    },
    {
      label: 'Left',
      width: '46px',
      align: 'right',
      numeric: true,
      cell: (r) => {
        // An order for later counts down to its start, and can be stopped before it.
        if (later(r)) {
          if (!selected(r)) return leftText(startAt(r) - time)
          return (
            <button
              className="btn table__action"
              onClick={(e) => {
                e.stopPropagation()
                if ('task' in r) onCancelTask(r.task.id)
                else onStop(r.order.teamId)
              }}
            >
              Stop
            </button>
          )
        }
        if (!live(r)) return null
        // Offered on the selected row only, and not while a stop is already awaiting the asset's answer.
        if (stoppable(r) && selected(r)) {
          return (
            <button
              className="btn table__action"
              onClick={(e) => {
                e.stopPropagation()
                // A job stops by itself, not the order its asset is on.
                if ('task' in r && r.task.spec.type === 'job') onCancelTask(r.task.id)
                else onStop('task' in r ? r.task.assetId : r.order.teamId)
              }}
            >
              Stop
            </button>
          )
        }
        const progress = 'task' in r ? r.task.progress : r.order.progress
        const m = remaining(r)
        return progress !== undefined ? `${Math.round(progress * 100)}%` : m !== null ? distance(m) : null
      },
      sort: (a, b) => (remaining(a) ?? Infinity) - (remaining(b) ?? Infinity),
    },
  ]

  // A team's order stands where its newest share would, its shares under it; the rest are rows of their own.
  const shown = new Set(tasks.map((t) => t.id))
  const orders = teamOrders.filter((o) => o.shares.some((t) => shown.has(t.id)))
  // A job's orders stand under it, as a team's shares do (NODE_AGENT_PLAN step 4).
  const jobs = new Set(tasks.filter((t) => t.spec.type === 'job').map((t) => t.id))
  const underJob = (t: Task) => !!t.parentId && jobs.has(t.parentId)
  const all: Row[] = [...orders.map((order) => ({ order })), ...newest.filter((t) => !t.teamId && !underJob(t)).map((task) => ({ task }))]
  // Each filter offers only what the rows hold; a team's order counts as its team.
  const statusKey = (r: Row) => (later(r) ? 'Scheduled' : TASK_STATUS_LABEL[stateOf(r)])
  const values = (f: (r: Row) => string) => [...new Set(all.map(f))].sort(byText)
  const rows = all.filter(
    (r) => (!filters.status || statusKey(r) === filters.status) && (!filters.asset || assigned(r) === filters.asset) && (!filters.by || whoOfRow(r) === filters.by),
  )
  const filter = (key: keyof Filters, any: string, f: (r: Row) => string) => (
    <Select
      className={`task-filter${filters[key] ? ' task-filter--on' : ''}`}
      title={`Only orders with this ${key === 'by' ? 'author' : key}`}
      value={filters[key]}
      options={[{ value: '', label: any }, ...values(f).map((v) => ({ value: v, label: v }))]}
      onChange={(v) => setFilters((all) => ({ ...all, [key]: v }))}
    />
  )
  const latest = (r: Row) => ('task' in r ? r.task : r.order.shares[r.order.shares.length - 1])
  const byNewest = (a: Row, b: Row) => newest.indexOf(latest(a)) - newest.indexOf(latest(b))
  const idOf = (r: Row) => ('task' in r ? r.task.id : r.order.id)

  return (
    <>
      <div className="task-filters" role="group" aria-label="Filters">
        {filter('status', 'Any status', statusKey)}
        {filter('asset', 'Any asset', assigned)}
        {filter('by', 'Anyone', whoOfRow)}
        {(filters.status || filters.asset || filters.by) && (
          <button className="task-filters__clear" title="Show every order" onClick={() => setFilters(ANY)}>
            Clear
          </button>
        )}
      </div>
    <DataTable
      id="tasks"
      columns={columns}
      groups={[
        { key: 'scheduled', label: 'Scheduled', rows: rows.filter(later).sort((a, b) => startAt(a) - startAt(b)) },
        { key: 'active', label: 'Active', rows: rows.filter((r) => live(r) && !later(r)).sort(byNewest) },
        { key: 'recent', label: 'Recent', rows: rows.filter((r) => !live(r) && !later(r)).sort(byNewest).slice(0, HISTORY) },
      ]}
      rowKey={idOf}
      childrenOf={(r) =>
        'order' in r
          ? r.order.shares.map((task) => ({ task }))
          : r.task.spec.type === 'job'
            ? newest.filter((t) => t.parentId === r.task.id).map((task) => ({ task }))
            : null
      }
      isSelected={selected}
      rowClass={(r) => !live(r) && !later(r) && 'row--stale'}
      rowTitle={(r) => ('task' in r ? r.task.error?.message : r.order.why)}
      onSelect={(r) => onSelect('task' in r ? r.task.id : r.order.id)}
      onActivate={(r) => onSelect('task' in r ? r.task.assetId : r.order.teamId)}
      onMenu={(e, r) => onMenu(e, 'task' in r ? { type: 'task', id: r.task.id } : { type: 'team', id: r.order.teamId })}
    />
    </>
  )
}
