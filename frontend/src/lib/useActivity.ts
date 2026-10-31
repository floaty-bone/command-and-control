import { useMemo, useState } from 'react'
import type { Alert } from '../data/alerts'
import { TASK_DEFS, TASK_STATUS_LABEL, type Task, type TaskStatus } from '../data/tasks'

/** One thing that happened to an asset, as its activity lists it. */
export interface ActivityEvent {
  /** Simulation seconds. */
  t: number
  text: string
  /** Something that went wrong, drawn in amber. */
  warn?: boolean
}

/** How many events an asset keeps. */
const KEPT = 20

const WARN: ReadonlySet<TaskStatus> = new Set(['failed', 'rejected'])

/**
 * Each asset's recent activity, newest first: its orders as they move through their handshake (sent,
 * accepted, executing, done) and the alerts raised and cleared on it, as Palantir's action log lists an
 * object's history. Orders carry no times of their own, so their changes are recorded as this window
 * sees them, from when it opens (what was already so when it opened isn't listed); alerts carry theirs.
 */
export function useActivity(tasks: Task[], alerts: Alert[], time: number): (assetId: string) => ActivityEvent[] {
  const [seen] = useState(() => new Map<string, TaskStatus>())
  const [log] = useState(() => new Map<string, ActivityEvent[]>())
  // Recorded as each new task list arrives; idempotent, since a status is logged once per change.
  const recorded = useMemo(() => {
    // The first tasks this window sees are where it starts from, not news: an order that ended before
    // it opened didn't end now, and has no time of its own to show.
    const first = seen.size === 0
    for (const task of tasks) {
      if (seen.get(task.id) === task.status) continue
      seen.set(task.id, task.status)
      if (first) continue
      const events = log.get(task.assetId) ?? []
      events.unshift({ t: time, text: `${TASK_DEFS[task.spec.type].label} · ${TASK_STATUS_LABEL[task.status]}`, warn: WARN.has(task.status) })
      log.set(task.assetId, events.slice(0, KEPT))
    }
    return log
  }, [tasks, time, seen, log])

  return (assetId) => {
    const raised = alerts
      .filter((a) => a.subjectId === assetId)
      .flatMap((a): ActivityEvent[] => [
        { t: a.raisedAt, text: `${a.rule}`, warn: true },
        ...(a.clearedAt !== null ? [{ t: a.clearedAt, text: `${a.rule} · cleared` }] : []),
      ])
    return [...(recorded.get(assetId) ?? []), ...raised].sort((a, b) => b.t - a.t).slice(0, KEPT)
  }
}
