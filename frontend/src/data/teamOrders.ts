import { KNOT_MS, M_PER_DEG } from './geo'
import { vehicleOf } from '../vehicles'
import type { Asset } from './assets'
import { canTarget, catalogFor, isActive, orbitRadiusOf, refusal, TASK_DEFS, type Task, type TaskSpec, type TaskStatus, type TaskType } from './tasks'
import type { Team } from './teams'
import type { Track } from './tracks'

/**
 * An order given to a team: one share per member, each an ordinary order to that asset carrying the
 * team order's id, so every node and every operator reads the same team order from its shares. The
 * work is split, not copied: a search gives each member its own strip of the zone, an orbit spaces
 * them round the ring, a move-to keeps them apart where they arrive.
 */

/** What a team can be told to do: what any member can, but never Engage, which is given asset by asset. */
export function teamCatalog(members: Asset[]): TaskType[] {
  const types = new Set(members.flatMap(catalogFor))
  return (Object.keys(TASK_DEFS) as TaskType[]).filter((t) => t !== 'engage' && types.has(t))
}

export interface Split {
  /** The members that take it, with their share. */
  shares: { assetId: string; spec: TaskSpec }[]
  /** The members left out, and why. */
  left: { assetId: string; why: string }[]
}

/** How far apart members end up at a move-to's point: clear of each other's arrival circle. */
const SPREAD_M = 300

/** Splits `spec` between the team's members. */
export function splitOrder(spec: TaskSpec, members: Asset[], tracks: Track[]): Split {
  const left: Split['left'] = []
  const able = members.filter((a) => {
    const why = !catalogFor(a).includes(spec.type)
      ? `Can't ${TASK_DEFS[spec.type].label.toLowerCase()}`
      : (spec.type === 'investigate' || spec.type === 'engage') && !canReach(spec.type, a, spec.trackId, tracks)
        ? "Can't reach it"
        : refusal(a, spec)
    if (why) left.push({ assetId: a.id, why })
    return !why
  })
  const n = able.length
  if (spec.type === 'search') {
    // South to north: the southernmost member takes the southern strip, so no one crosses the others.
    const bySouth = [...able].sort((a, b) => a.lat - b.lat)
    return { shares: bySouth.map((a, lane) => ({ assetId: a.id, spec: n > 1 ? { ...spec, lane, lanes: n } : spec })), left }
  }
  if (spec.type === 'orbit' && n > 1) {
    // One ring wide enough for all, flown at the pace the slowest can keep, members a fraction of a lap apart.
    const radiusM = Math.max(spec.radiusM, ...able.map(orbitRadiusOf))
    const slowest = Math.min(...able.map((a) => vehicleOf(a).cruiseKnots)) * KNOT_MS
    const lapS = Math.round((2 * Math.PI * radiusM) / (slowest * 0.9))
    return { shares: able.map((a, i) => ({ assetId: a.id, spec: { ...spec, radiusM, phaseDeg: (360 * i) / n, lapS } })), left }
  }
  if (spec.type === 'moveTo' && n > 1) {
    // Evenly round the point, so they arrive apart rather than on top of each other.
    const { lat, lon } = spec.point
    const cos = Math.cos((lat * Math.PI) / 180)
    return {
      shares: able.map((a, i) => {
        const b = (2 * Math.PI * i) / n
        const point = { lat: lat + (SPREAD_M * Math.cos(b)) / M_PER_DEG, lon: lon + (SPREAD_M * Math.sin(b)) / (M_PER_DEG * cos) }
        return { assetId: a.id, spec: { ...spec, point } }
      }),
      left,
    }
  }
  return { shares: able.map((a) => ({ assetId: a.id, spec })), left }
}

const canReach = (type: 'investigate' | 'engage', a: Asset, trackId: string, tracks: Track[]) => {
  const track = tracks.find((t) => t.id === trackId)
  return !!track && canTarget(type, a, track)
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
  for (const t of tasks) if (t.parentId) byParent.set(t.parentId, [...(byParent.get(t.parentId) ?? []), t])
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

/** The team's order running now, if any. */
export const liveTeamOrder = (orders: TeamOrder[], team: Team) => orders.find((o) => o.teamId === team.id && isActive({ status: o.status } as Task)) ?? null
