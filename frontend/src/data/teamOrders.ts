import type { Asset } from './assets'
import { catalogFor, isActive, TASK_DEFS, type Task, type TaskStatus, type TaskType } from './tasks'
import type { Team } from './teams'

/**
 * An order given to a team: one share per member, each an ordinary order to that asset carrying the
 * team order's id, so every node and every operator reads the same team order from its shares. The
 * node splits it (`team_orders.rs`): a search gives each member its own strip of the zone, an orbit
 * spaces them round the ring, a move-to keeps them apart where they arrive.
 */

/** What a team can be told to do: what any member can, but never Engage, which is given asset by asset. */
export function teamCatalog(members: Asset[]): TaskType[] {
  const types = new Set(members.flatMap(catalogFor))
  return (Object.keys(TASK_DEFS) as TaskType[]).filter((t) => t !== 'engage' && types.has(t))
}

/** A team's order as its shares tell it. */
export interface TeamOrder {
  id: string
  teamId: string
  type: TaskType
  shares: Task[]
  status: TaskStatus
  /** Why it failed: the first share that did, with whose it was. */
  why?: string
  /** Who gave it. */
  by?: string
  /** 0 to 1, how far the members have got between them, for a search. */
  progress?: number
}

const STAGE: TaskStatus[] = ['created', 'sent', 'wilco', 'executing']

/**
 * The status of a team order: running while any share runs (at the earliest handshake stage while
 * none has started), complete when all are, failed with the reason of the one that failed, and
 * otherwise as its shares ended: stopped, or replaced by a newer order.
 */
export function rollUp(shares: Task[], callsign: (id: string) => string): Pick<TeamOrder, 'status' | 'why'> {
  const live = shares.filter(isActive)
  if (live.length) return { status: live.some((t) => t.status === 'executing') ? 'executing' : STAGE[Math.min(...live.map((t) => STAGE.indexOf(t.status)))] }
  if (shares.some((t) => t.status === 'scheduled')) return { status: 'scheduled' }
  const failed = shares.find((t) => t.status === 'failed' || t.status === 'rejected')
  if (failed) return { status: 'failed', why: `${callsign(failed.assetId)}: ${failed.error?.message ?? 'Failed'}` }
  if (shares.every((t) => t.status === 'complete')) return { status: 'complete' }
  if (shares.some((t) => t.status === 'cancelled')) return { status: 'cancelled' }
  return { status: shares.some((t) => t.status === 'complete') ? 'complete' : 'replaced' }
}

/** Every team order the tasks hold, newest first, by the order its first share was given in. */
export function teamOrders(tasks: Task[], callsign: (id: string) => string): TeamOrder[] {
  const byParent = new Map<string, Task[]>()
  // A team's shares carry its team; a job's orders (NODE_AGENT_PLAN step 4) carry their job as parent but no team.
  for (const t of tasks) if (t.parentId && t.teamId) byParent.set(t.parentId, [...(byParent.get(t.parentId) ?? []), t])
  return [...byParent]
    .map(([id, shares]): TeamOrder => {
      const progress = shares.filter((t) => t.progress !== undefined)
      return {
        id,
        teamId: shares[0].teamId ?? '',
        type: shares[0].spec.type,
        shares,
        ...rollUp(shares, callsign),
        by: shares[0].by,
        ...(progress.length ? { progress: progress.reduce((s, t) => s + (t.progress ?? 0), 0) / progress.length } : {}),
      }
    })
    .reverse()
}

/**
 * Who leads a team's job (NODE_AGENT_PLAN step 6): the asset of its stint still running, earliest in the succession.
 * Each stint is a share; a lead that took over adds one, and one that stood down ends its own.
 */
export function leadOf(order: TeamOrder): string | null {
  if (order.type !== 'job') return null
  const succession = order.shares[0].spec.type === 'job' ? (order.shares[0].spec.succession ?? []) : []
  const rank = (t: Task) => succession.indexOf(t.assetId)
  const live = order.shares.filter(isActive).sort((a, b) => rank(a) - rank(b))
  return live[0]?.assetId ?? null
}

/** The team's order running now, if any. */
export const liveTeamOrder = (orders: TeamOrder[], team: Team) => orders.find((o) => o.teamId === team.id && isActive({ status: o.status } as Task)) ?? null
