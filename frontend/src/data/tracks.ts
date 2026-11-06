import { replyOf, type AltId, type FlagDecision, type Flags, type Transponder } from './identity'
import type { Asset } from './assets'
import { isAirborne, type Contact, type Platform } from './contacts'
import type { Disposition } from './disposition'
import { bearingTo, KNOT_MS, metresBetween, M_PER_DEG } from './geo'
import { covers } from './sensors'
import {
  cholesky,
  covOf,
  ellipseOf,
  fuse as fuseCov,
  GATE_95,
  grow,
  intersect,
  measured,
  round,
  separation,
  widened,
  type Cov,
  type Ellipse,
} from './uncertainty'
import { vehicleOf } from '../vehicles'

/**
 * Something the fleet has sensed — Lattice's `TEMPLATE_TRACK`. A track is not under our control
 * and only knows what sensing has told it: where the contact was when last seen, and what kind of
 * thing it is. Allegiance can't be sensed, so every track opens as unknown.
 */
export interface Track {
  id: string
  /** TRK-001 and so on: what the operator calls it. */
  name: string
  /** What an interrogator last heard from its transponder (`transponderCodes`), once asked. */
  transponder?: Transponder
  /** Every other name it goes by (`aliases.alternateIds`): a TAK uid, a Lattice id. */
  altIds?: AltId[]
  /** Its flags (`indicators`). */
  flags?: Flags
  /** Its NATO symbol id as its publisher gives it (`symbology`: a TAK user's marking, a Lattice symbol). */
  sidc?: string
  /** The contact this track is of: ground truth, which only the simulator knows. */
  contactId: string
  /** Which sensor network fused it; only the simulator knows. A contact both see is two tracks. */
  picture?: Picture
  platform: Platform
  disposition: Disposition
  /**
   * Who made each operator decision on it and when — the record of a Lattice override. Sensing never
   * touches these fields, so a decision always stands. Absent until someone decides.
   */
  decisions: Partial<Record<Decision, Decided>>
  /** Operators' flags (`targetPriority`): it means us harm, and it's worth more than the rest. */
  threat: boolean
  highValue: boolean
  /** How far it can reach us, as an operator judges it (`targetPriority.threatRangeM`); absent until someone says. */
  threatRangeM?: number
  /** How high it reaches, metres above sea level (`targetPriority.threatCeilingM`); absent is unlimited. */
  threatCeilingM?: number
  /** What the ceiling is measured from (`targetPriority.threatCeilingRef`): the ground under it, or absent for the sea. */
  threatCeilingRef?: 'agl'
  /** It sees by line of sight, so terrain hides from it (`targetPriority.lineOfSight`). */
  lineOfSight?: boolean
  /** Its antenna above its ground, metres, where terrain masking is worked out from (`targetPriority.threatAntennaM`);
   * absent is 10 m. */
  threatAntennaM?: number
  /** Last sensed position and motion; frozen while nothing holds the track. */
  lat: number
  lon: number
  alt: number
  heading: number
  speed: number // knots
  /** Simulation seconds when first and most recently sensed (`tracked.lastMeasurementTime`). */
  firstSeen: number
  lastSeen: number
  /** Ticks on which at least one sensor saw it (`tracked.sensorHits`). */
  hits: number
  /**
   * Confidence in the track, 0-15 (`tracked.trackQualityWrapper`): builds a point per tick held,
   * so a contact needs a steady 15 s of sensing to reach full quality, and drains a point per tick
   * lost, so a track gone quiet stops being trusted well before it is dropped.
   */
  quality: number
  /** Assets whose sensors hold it right now (`relationships.trackedBy`); empty when lost. */
  trackedBy: string[]
  /** Where it came from when not from our own sensors, such as "Lattice": that source holds it. */
  source?: string
  /** The track an operator has said this one is part of (`correlation.primaryEntityId`), or null. */
  primaryId: string | null
  /** The track an operator split this one from, never to be suggested again; null if none. */
  decorrelatedFrom: string | null
  /**
   * On a merged track as the operator sees it (`fuse`), the tracks merged into it. Worked out by
   * whoever reads the picture, never published.
   */
  members?: { id: string; name: string; merged?: Decided }[]
  /** Pictures taken of it, oldest first (`media`). Absent when there are none. */
  media?: Still[]
  /** How far off its position may be (`locationUncertainty`), as of `uncertaintyAt`; none for one placed by hand. */
  uncertainty?: Ellipse
  /** Simulation seconds the ellipse is as of: a reader grows it by the track's speed for the time since. */
  uncertaintyAt?: number
  /** The simulator's own: its position covariance as of the last hit, and the error its position wanders by. */
  cov?: Cov
  wander?: { n: number; e: number }
}

/** A picture of something, held in the nodes' object store under the SHA-256 of its bytes. */
export interface Still {
  objectId: string
  contentType: string
  /** Simulation seconds when it was taken. */
  at: number
  /** Who took it: "From ALPHA-1". */
  caption: string
}

/**
 * The two sensor networks, fused apart as two separate systems would be: the aircraft's turrets
 * make the air picture, the vehicles' cameras the ground picture.
 */
export type Picture = 'air' | 'ground'
const PICTURES: Picture[] = ['air', 'ground']
const pictureOf = (a: Asset): Picture => (a.kind === 'air' ? 'air' : 'ground')
const keyOf = (contactId: string, picture: Picture = 'air') => `${contactId}/${picture}`

/**
 * A track's position error wanders rather than jumps: a slow random walk with this time constant, laid on the
 * track's own covariance, so the dot drifts inside its ellipse and the ellipse holds the truth as often as it
 * says. Each picture's error is its own, so two tracks of one contact sit apart, as real sensors' would.
 */
const WANDER_S = 20
/** Between hits a moving contact blurs by this share of its speed (1σ, metres per √second). */
const PROCESS = 0.3
/** Looks at one contact share error (the same sensor, much the same angle), so fusing them gains this much at
 * most: the ellipse never gets smaller than half a single look's across. */
const LOOKS = 4

/** A unit normal, by Box-Muller. */
const normal = () => Math.sqrt(-2 * Math.log(1 - Math.random())) * Math.cos(2 * Math.PI * Math.random())

/** What the holders' sensors measure of a contact, fused: each sensor's error along and across its line of sight. */
function measurement(holders: Asset[], lat: number, lon: number): Cov {
  return holders
    .map((a) => measured(metresBetween(a.lat, a.lon, lat, lon), bearingTo(a.lat, a.lon, lat, lon), vehicleOf(a).sensor.error))
    .reduce(fuseCov)
}

const det = (c: Cov) => c.nn * c.ee - c.ne * c.ne

/** The track's covariance after a hit: what it was, blurred by the time since, fused with this measurement. */
function filtered(was: Cov | undefined, gapS: number, speedMps: number, seen: Cov): Cov {
  if (!was) return seen
  // Unseen for more than a tick, it could have gone anywhere its speed took it.
  const blur = speedMps * (PROCESS * Math.sqrt(gapS) + (gapS > 1.5 ? gapS / 2.45 : 0))
  const next = fuseCov(grow(was, blur), seen)
  const floor = { nn: seen.nn / LOOKS, ne: seen.ne / LOOKS, ee: seen.ee / LOOKS }
  return det(next) < det(floor) ? floor : next
}

/**
 * How far off a track's position may be at `time`, as any reader works it out: its ellipse, grown by its speed
 * for the time since it was published. Null for one with none (an operator's, another system's).
 */
export function uncertaintyAt(t: Track, time: number): Ellipse | null {
  if (!t.uncertainty) return null
  return widened(t.uncertainty, t.speed * KNOT_MS * Math.max(0, time - (t.uncertaintyAt ?? time)))
}

/** A track an operator places by hand: unknown, held by no sensor, and kept until removed. */
export function manualTrack(tracks: Track[], id: string, lat: number, lon: number, time: number): Track {
  const used = tracks.map((t) => /^MAN-(\d+)$/.exec(t.name)?.[1]).map(Number).filter(Number.isFinite)
  return {
    id,
    name: `MAN-${String(Math.max(0, ...used) + 1).padStart(2, '0')}`,
    contactId: '',
    platform: 'vehicle',
    disposition: 'unknown',
    decisions: {},
    threat: false,
    highValue: false,
    lat,
    lon,
    alt: 0,
    heading: 0,
    speed: 0,
    firstSeen: time,
    lastSeen: time,
    hits: 0,
    quality: 0,
    trackedBy: [],
    source: 'Operator',
    primaryId: null,
    decorrelatedFrom: null,
  }
}

/** The yes/no calls an operator can make on a track besides its disposition. */
export type TrackFlag = 'threat' | 'highValue'
/** Everything an operator can decide about a track. */
export type Decision = 'disposition' | TrackFlag | 'threatRange' | 'threatCeiling' | 'lineOfSight' | 'threatAntenna' | 'correlation' | FlagDecision
/** An operator's decision: by whom (a node, or a TAK user's callsign), at what simulation second. */
export interface Decided {
  by: string
  at: number
  /** What it was taken from, when an operator applied a suggestion: IFF's. */
  from?: 'iff'
}
export const FLAG_LABEL: Record<TrackFlag, string> = { threat: 'Threat', highValue: 'High value' }
export const TRACK_FLAGS: TrackFlag[] = ['threat', 'highValue']
/** The flags set on a track, as their labels. */
export const flagsOf = (t: Track) => TRACK_FLAGS.filter((f) => t[f]).map((f) => FLAG_LABEL[f])

export const MAX_QUALITY = 15
/** Unseen this long, a track is stale: still shown, dimmed, at its last known position. */
export const STALE_S = 5
/** Unseen this long, a track is dropped — Lattice's entity expiry. A contact that turns up again
 * later opens a new track: nothing says it's the same one. */
export const DROP_S = 30

/** Whether any sensor holds the track right now. */
export const isHeld = (t: Track) => !!t.source || t.trackedBy.length > 0

export const isStale = (t: Track, time: number) => time - t.lastSeen > STALE_S

/** How long ago a simulation time was, the way an operator says it: "now", "12 s", "4 min". */
export const ago = (now: number, then: number) => {
  const s = Math.max(0, Math.round(now - then))
  if (s < 2) return 'now'
  return s < 60 ? `${s} s ago` : `${Math.floor(s / 60)} min ago`
}

/** The same, short enough for a table column: "now", "12s", "4m", "2h". */
export const agoShort = (now: number, then: number) => {
  const s = Math.max(0, Math.round(now - then))
  if (s < 2) return 'now'
  return s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m` : `${Math.floor(s / 3600)}h`
}

/** An operator's call on who a track belongs to. */
export const classify = (tracks: Track[], id: string, disposition: Disposition, time: number, by = 'operator') =>
  tracks.map((t) => (t.id === id ? { ...t, disposition, decisions: { ...t.decisions, disposition: { by, at: time } } } : t))

/** Who decided and how long ago, the way the panel says it: "ops-1 · 2 min ago". */
export const decidedText = (d: Decided, now: number) => `${d.by}${d.from === 'iff' ? ' (from IFF)' : ''} · ${ago(now, d.at)}`

/**
 * One sensor sweep: every contact inside some asset's sensor range opens or refreshes its track.
 * Tracks of contacts nobody can see keep their last known position, with `trackedBy` emptied and
 * quality draining, until they go unseen for `DROP_S` and are dropped.
 *
 * The air and ground pictures are fused apart (`Picture`): a contact seen from both is two
 * tracks, a few tens of metres apart, until an operator says they are one.
 *
 * Each asset sees what its sensor's field of view covers (`covers`): a disc under an aircraft, a
 * wedge ahead of a vehicle, shorter when degraded and nothing when off. Range is horizontal
 * distance only: every contact here is within a few hundred metres of the ground, so slant range
 * adds nothing.
 */
export function sense(
  tracks: Track[],
  opened: number,
  contacts: Contact[],
  assets: Asset[],
  time: number,
): { tracks: Track[]; tracksOpened: number } {
  const byKey = new Map(tracks.map((t) => [keyOf(t.contactId, t.picture), t]))
  const next = new Map<string, Track>()
  let count = opened

  for (const c of contacts) {
    // Only heard: no camera picks it out.
    if (c.hidden) continue
    for (const picture of PICTURES) {
      const key = keyOf(c.id, picture)
      const trackedBy = assets
        .filter((a) => pictureOf(a) === picture && covers(a, c.lat, c.lon))
        .map((a) => a.id)
      const existing = byKey.get(key)
      if (!trackedBy.length) {
        if (existing && time - existing.lastSeen <= DROP_S) {
          // Unseen, it grows by how far it could have gone since its last hit.
          const uncertainty = existing.cov
            ? widened(ellipseOf(existing.cov), existing.speed * KNOT_MS * (time - existing.lastSeen))
            : existing.uncertainty
          next.set(key, { ...existing, trackedBy: [], quality: Math.max(0, existing.quality - 1), uncertainty, uncertaintyAt: time })
        }
        continue
      }
      const holders = assets.filter((a) => trackedBy.includes(a.id))
      const gap = existing ? time - existing.lastSeen : 0
      const cov = filtered(existing?.cov, gap, c.speed * KNOT_MS, measurement(holders, c.lat, c.lon))
      // The error walks on from where it was by as much as the time since lets it, and is laid on the
      // covariance as it is now: a wider ellipse spreads it, a tighter one pulls it in.
      const keep = existing?.wander ? Math.exp(-gap / WANDER_S) : 0
      const fresh = Math.sqrt(1 - keep * keep)
      const wander = { n: (existing?.wander?.n ?? 0) * keep + fresh * normal(), e: (existing?.wander?.e ?? 0) * keep + fresh * normal() }
      const l = cholesky(cov)
      const north = l.a * wander.n
      const east = l.b * wander.n + l.d * wander.e
      const seen = {
        lat: c.lat + north / M_PER_DEG,
        lon: c.lon + east / (M_PER_DEG * Math.cos((c.lat * Math.PI) / 180)),
        alt: c.alt,
        heading: c.heading,
        speed: c.speed,
        lastSeen: time,
        trackedBy,
        cov,
        wander,
        uncertainty: ellipseOf(cov),
        uncertaintyAt: time,
      }
      if (existing) {
        next.set(key, {
          ...existing,
          ...seen,
          hits: existing.hits + 1,
          quality: Math.min(MAX_QUALITY, existing.quality + 1),
        })
        continue
      }
      count += 1
      next.set(key, {
        id: `trk-${count}`,
        name: `TRK-${String(count).padStart(3, '0')}`,
        contactId: c.id,
        picture,
        platform: c.platform,
        disposition: 'unknown',
        decisions: {},
        threat: false,
        highValue: false,
        primaryId: null,
        decorrelatedFrom: null,
        firstSeen: time,
        hits: 1,
        quality: 1,
        ...seen,
      })
    }
  }
  // Keep the order tracks were opened in, so lists built from this don't reshuffle every tick.
  const ordered = tracks.flatMap((t) => next.get(keyOf(t.contactId, t.picture)) ?? [])
  for (const [key, t] of next) if (!byKey.has(key)) ordered.push(t)
  return { tracks: ordered, tracksOpened: count }
}

/**
 * The track a merged group is shown as. Follows primaries to the end; a primary that isn't held
 * any more leaves its secondaries standing on their own, and a loop (two operators merging each
 * way at once) settles on the lowest id in it, the same on every screen.
 */
export function rootOf(t: Track, byId: Map<string, Track>): Track {
  const path = [t]
  let at = t
  while (at.primaryId) {
    const next = byId.get(at.primaryId)
    if (!next) break
    const loop = path.indexOf(next)
    if (loop >= 0) return path.slice(loop).reduce((a, b) => (b.id < a.id ? b : a))
    path.push(next)
    at = next
  }
  return at
}

/**
 * The picture as the operator sees it: every merged group as one track, under its primary's name,
 * disposition and flags, where its freshest member last saw it, held by every member's sensors.
 * Secondaries leave the list and the map; the primary lists them in `members`.
 */
export function fuse(tracks: Track[]): Track[] {
  const byId = new Map(tracks.map((t) => [t.id, t]))
  const groups = new Map<string, Track[]>()
  for (const t of tracks) {
    const root = rootOf(t, byId).id
    groups.set(root, [...(groups.get(root) ?? []), t])
  }
  return tracks.flatMap((t) => {
    const group = groups.get(t.id)
    if (!group) return []
    if (group.length === 1) return [t]
    const freshest = group.reduce((a, b) => (b.lastSeen > a.lastSeen ? b : a))
    return [
      {
        ...t,
        lat: freshest.lat,
        lon: freshest.lon,
        alt: freshest.alt,
        heading: freshest.heading,
        speed: freshest.speed,
        lastSeen: freshest.lastSeen,
        firstSeen: Math.min(...group.map((m) => m.firstSeen)),
        // Ticks on which some member was seen: at least the most any one member has.
        hits: Math.max(...group.map((m) => m.hits)),
        quality: Math.max(...group.map((m) => m.quality)),
        trackedBy: [...new Set(group.flatMap((m) => m.trackedBy))],
        // A star on any member is on the whole (IDENTITY_PLAN step 4).
        ...(group.some((m) => m.flags?.starred) ? { flags: { ...t.flags, starred: true } } : {}),
        // The most recent reply any member heard (IDENTITY_PLAN step 2).
        transponder: group.reduce<Transponder | undefined>((best, m) => ((m.transponder?.asked?.at ?? -1) > (best?.asked?.at ?? -1) ? m.transponder : best), undefined),
        // The members' ellipses together, by covariance intersection: the two pictures may share error.
        ...(group.every((m) => m.uncertainty)
          ? {
              uncertainty: ellipseOf(group.map((m) => covOf(uncertaintyAt(m, freshest.lastSeen)!)).reduce(intersect)),
              uncertaintyAt: freshest.lastSeen,
            }
          : { uncertainty: undefined, uncertaintyAt: undefined }),
        // Every member's pictures, in the order they were taken.
        ...(group.some((m) => m.media?.length)
          ? { media: group.flatMap((m) => m.media ?? []).sort((a, b) => a.at - b.at) }
          : {}),
        members: group
          .filter((m) => m.id !== t.id)
          .map((m) => ({ id: m.id, name: m.name, merged: m.decisions.correlation })),
      },
    ]
  })
}

/**
 * IFF interrogation (IDENTITY_PLAN step 2): each asset with an interrogator asks every air track the picture holds
 * within its range, when no one has asked it for `everyS`. The nearest interrogator asks; the reply is what the
 * contact's transponder says, Mode 5 valid only for a true friend, and is kept on the track as its latest. Ground
 * tracks are never asked: there is no ground IFF here. `assets` are the ones we hear from.
 */
export function interrogate(tracks: Track[], contacts: Contact[], assets: Asset[], time: number): Track[] {
  const interrogators = assets.filter((a) => vehicleOf(a).iff)
  if (!interrogators.length) return tracks
  const byId = new Map(contacts.map((c) => [c.id, c]))
  return tracks.map((t) => {
    if (!isAirborne(t.platform) || !t.trackedBy.length) return t
    const contact = byId.get(t.contactId)
    if (!contact) return t
    const asker = interrogators
      .map((a) => ({ a, m: metresBetween(a.lat, a.lon, t.lat, t.lon) }))
      .filter(({ a, m }) => m <= vehicleOf(a).iff!.rangeM && (!t.transponder?.asked || time - t.transponder.asked.at >= vehicleOf(a).iff!.everyS))
      .sort((x, y) => x.m - y.m)[0]?.a
    if (!asker) return t
    return { ...t, transponder: replyOf(contact.transponder, contact.truth === 'friendly', time, asker.id) }
  })
}

/** How far apart two tracks can be and still be offered for merging. */
export const MERGE_RANGE_M = 1000

/** The tracks an operator might say are the same as this one: the nearest few within range. */
export const mergeCandidates = (t: Track, tracks: Track[]) =>
  tracks
    .filter((o) => o.id !== t.id)
    .map((o) => ({ track: o, m: metresBetween(t.lat, t.lon, o.lat, o.lon) }))
    .filter((c) => c.m <= MERGE_RANGE_M)
    .sort((a, b) => a.m - b.m)
    .slice(0, 4)

/** Metres, the way a list row says them: "40 m", "1.2 km". */
export const distanceText = (m: number) => (m < 1000 ? `${Math.round(m / 10) * 10} m` : `${(m / 1000).toFixed(1)} km`)

/**
 * Two tracks whose ellipses overlap, of one kind and going the same way, are probably one thing… A track with no
 * ellipse (an operator's, another system's) counts as a circle this wide (1σ): two of them overlap within 150 m.
 */
const NO_ELLIPSE = round(150 / Math.sqrt(2 * GATE_95))
const SUGGEST_HEADING_DEG = 30
/** …once they have stayed that way this long, so contacts crossing paths aren't offered. */
export const SUGGEST_AFTER_S = 5

/** Whether two tracks look like one thing right now. Never a pair an operator has split. */
export function looksSame(a: Track, b: Track, time: number) {
  if (a.platform !== b.platform || a.source || b.source) return false
  if (a.decorrelatedFrom === b.id || b.decorrelatedFrom === a.id) return false
  if (isStale(a, time) || isStale(b, time)) return false
  if (!overlap(a, b, time)) return false
  // A contact standing still has no heading worth comparing.
  if (a.speed < 1 && b.speed < 1) return true
  return Math.abs(((a.heading - b.heading + 540) % 360) - 180) <= SUGGEST_HEADING_DEG
}

/** Whether two tracks' ellipses say they could be at one place. */
function overlap(a: Track, b: Track, time: number) {
  const cov = (t: Track) => {
    const e = uncertaintyAt(t, time)
    return e ? covOf(e) : NO_ELLIPSE
  }
  const north = (b.lat - a.lat) * M_PER_DEG
  const east = (b.lon - a.lon) * M_PER_DEG * Math.cos((((a.lat + b.lat) / 2) * Math.PI) / 180)
  return separation(north, east, cov(a), cov(b)) <= GATE_95
}

/**
 * The merges worth suggesting: for each track, the one it has looked the same as for
 * `SUGGEST_AFTER_S` (the nearest, if several). `since` holds when each pair started looking alike,
 * from the last call; the new one comes back with the answer.
 */
export function suggestMerges(tracks: Track[], time: number, since: Map<string, number>) {
  const next = new Map<string, number>()
  const byTrack = new Map<string, { track: Track; m: number }>()
  const offer = (from: Track, to: Track, m: number) => {
    const held = byTrack.get(from.id)
    if (!held || m < held.m) byTrack.set(from.id, { track: to, m })
  }
  for (let i = 0; i < tracks.length; i++) {
    for (let j = i + 1; j < tracks.length; j++) {
      const [a, b] = [tracks[i], tracks[j]]
      if (!looksSame(a, b, time)) continue
      const key = a.id < b.id ? `${a.id}|${b.id}` : `${b.id}|${a.id}`
      const start = since.get(key) ?? time
      next.set(key, start)
      if (time - start < SUGGEST_AFTER_S) continue
      const m = metresBetween(a.lat, a.lon, b.lat, b.lon)
      offer(a, b, m)
      offer(b, a, m)
    }
  }
  return { byTrack: new Map([...byTrack].map(([id, s]) => [id, s.track])), since: next }
}
