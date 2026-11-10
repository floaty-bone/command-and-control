import type { Alert } from '../data/alerts'
import { isDecision, logText, TASK_DEFS, whoOf, type Task, type TaskLogEntry, type TaskStatus } from '../data/tasks'

/** One thing that happened to an asset, as its activity lists it. */
export interface ActivityEvent {
  /** Simulation seconds. */
  t: number
  text: string
  /** Something that went wrong, drawn in amber. */
  warn?: boolean
  /** The order it happened to, which a click opens. */
  orderId?: string
}

/** How many events an asset keeps: the latest few, what an operator reads to decide. */
const KEPT = 5

/** Only how an order ended is news; its handshake steps (sent, accepted, executing) are the order's own row. */
const OUTCOME: ReadonlySet<TaskStatus> = new Set(['complete', 'failed', 'rejected', 'cancelled', 'replaced'])

const WARN: ReadonlySet<TaskStatus> = new Set(['failed', 'rejected'])

/** Whether a history entry is news for the asset's activity: how an order ended, or someone asking it to stop. */
const isNews = (e: TaskLogEntry) =>
  e.kind === 'cancelRequested' || e.kind === 'rescheduled' || e.kind === 'route' || (e.kind === 'status' && !!e.status && OUTCOME.has(e.status))

/**
 * Each asset's recent activity, newest first: how its orders ended (done, failed, rejected, cancelled),
 * who asked one to stop, who moved one for later, and the alerts raised and cleared on it, as
 * Palantir's action log lists an object's history. Orders' entries come from their history, which the node that owns each order
 * keeps, so they carry their own times and who acted, and read the same on every operator's screen.
 */
export function useActivity(tasks: Task[], alerts: Alert[]): (assetId: string) => ActivityEvent[] {
  return (assetId) => {
    const ordered = tasks
      .filter((t) => t.assetId === assetId)
      .flatMap((t) =>
        (t.history ?? []).filter(isNews).map(
          (e): ActivityEvent => ({
            t: e.at,
            // Who, for someone's decision; the asset's own steps are the asset's.
            text: `${TASK_DEFS[t.spec.type].label} · ${logText(e)}${isDecision(e) ? ` · ${whoOf(e.by)}` : ''}`,
            warn: !!e.status && WARN.has(e.status),
            orderId: t.id,
          }),
        ),
      )
    const raised = alerts
      .filter((a) => a.subjectId === assetId)
      .flatMap((a): ActivityEvent[] => [
        { t: a.raisedAt, text: `${a.rule}`, warn: true },
        ...(a.clearedAt !== null ? [{ t: a.clearedAt, text: `${a.rule} · cleared` }] : []),
      ])
    return [...ordered, ...raised].sort((a, b) => b.t - a.t).slice(0, KEPT)
  }
}
