import type { Task } from '../data/tasks'

/**
 * Which of a job's reports written while cut off (NODE_AGENT_PLAN step 5) this operator has seen: how many, by
 * job id. Opening the job in the inspector sees them. Kept in this browser only, a convenience: lost, the count
 * simply shows again.
 */
const KEY = 'c2.seenCutOffReports'

let seen: Record<string, number> | null = null

function load(): Record<string, number> {
  if (seen) return seen
  try {
    seen = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Record<string, number>
  } catch {
    seen = {}
  }
  return seen
}

/** How many of the job's reports were written while its node heard no operator. */
export const cutOffReports = (t: Task) => (t.history ?? []).filter((e) => e.kind === 'report' && e.cutOff).length

/** The job's cut-off reports this operator hasn't opened yet. */
export const unseenCutOff = (t: Task) => Math.max(0, cutOffReports(t) - (load()[t.id] ?? 0))

/** Marks every cut-off report the job has now as seen. */
export function seeCutOff(t: Task) {
  const n = cutOffReports(t)
  const all = load()
  if (!n || all[t.id] === n) return
  all[t.id] = n
  try {
    localStorage.setItem(KEY, JSON.stringify(all))
  } catch {
    // Not kept: the count shows again after a reload.
  }
}
