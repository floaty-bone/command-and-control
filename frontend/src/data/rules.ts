import type { Task } from './tasks'

/**
 * A standing order an operator sets once on a zone: a track entering it sends the nearest asset that
 * can go to investigate it, without anyone clicking. The node that owns the track runs it, once per
 * track per visit; every operator sees and edits the same rule, as a zone.
 */
export interface Rule {
  id: string
  zoneId: string
  /** Only tracks classified hostile. */
  hostileOnly: boolean
  /** Only tracks in the air. */
  airOnly: boolean
  enabled: boolean
  /** Who it sends: an asset or team by id; empty for the nearest that can go. */
  responderId: string
}

/** What it watches for, in a few words: "Any track", "Hostile air tracks". */
export function ruleWatches(r: Rule): string {
  const what = [r.hostileOnly && 'hostile', r.airOnly && 'air'].filter(Boolean).join(' ')
  return what ? `${what[0].toUpperCase()}${what.slice(1)} tracks` : 'Any track'
}

/** The rule that gave an order, if one did: its author reads "<node>/rule:<id>". */
export const ruleOf = (t: Task) => t.by?.match(/\/rule:(.+)$/)?.[1] ?? null
