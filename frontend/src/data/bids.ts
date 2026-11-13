/**
 * A candidate's bid as the inspector shows it (FLEET_PLAN step 1): what an order would cost the asset, priced by its own
 * node's route planner. Three short columns (on station in, left once there, how long it could stay), exposure only
 * when there is any, and a tilde on figures that are rough (a straight line at cruise, no route planned in time).
 */
import type { Candidate } from '../gen/c2/v1alpha/api_pb'

export interface BidCells {
  /** "6 min", "now". */
  on: string
  /** "71%". */
  left: string
  /** "24 min", "1:20". */
  stay: string
  /** "40 s", or empty with none. */
  exposed: string
  rough: boolean
  /** The whole bid in words, for the row's title. */
  title: string
}

/** "now" under half a minute, "6 min", "1:20" past an hour. */
export function minutes(s: number): string {
  if (s < 30) return 'now'
  const m = Math.round(s / 60)
  return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}` : `${m} min`
}

/** A row's title line for its bid, or nothing without one. */
export const bidTitle = (c: Candidate): string => {
  const cells = bidCells(c)
  return cells ? `\n${cells.title}` : ''
}

/** The cells for a candidate's bid, or null when it has none (not priced, or refused). */
export function bidCells(c: Candidate): BidCells | null {
  const b = c.bid
  if (!b || b.refused || c.why) return null
  const t = b.rough ? '~' : ''
  const on = b.timeS < 30 ? 'now' : `${t}${minutes(b.timeS)}`
  const left = `${t}${Math.round(b.leftAfter)}%`
  const stay = b.stayS >= 30 ? `${t}${minutes(b.stayS)}` : '0'
  const exposed = b.exposedS >= 0.5 ? `${Math.round(b.exposedS)} s` : ''
  const words = [
    b.timeS < 30 ? 'There now' : `On station in ${t}${minutes(b.timeS)}`,
    `uses ${t}${Math.round(b.fuelUsed)}%, ${left} left`,
    b.stayS >= 30 ? `can stay ${t}${minutes(b.stayS)} and get home with its reserve` : "can't stay and still get home with its reserve",
    ...(exposed ? [`${exposed} inside a threat's reach on the way`] : []),
    ...(b.busyWith ? [`on ${b.busyWith}, which this would replace`] : []),
  ]
  const how = b.rough ? `Rough: ${b.whyRough || 'a straight line at cruise'}` : `Planned by its own node${b.model ? ` (${b.model})` : ''}`
  return { on, left, stay, exposed, rough: b.rough, title: `${words.join(' · ')}. ${how}` }
}
