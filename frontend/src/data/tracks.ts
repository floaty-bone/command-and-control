import type { Asset } from './assets'
import type { Contact, Platform } from './contacts'
import type { Disposition } from './disposition'
import { advance, metresBetween } from './geo'
import { covers } from './sensors'

/**
 * Something the fleet has sensed — Lattice's `TEMPLATE_TRACK`. A track is not under our control
 * and only knows what sensing has told it: where the contact was when last seen, and what kind of
 * thing it is. Allegiance can't be sensed, so every track opens as unknown.
 */
export interface Track {
  id: string
  /** TRK-001 and so on: what the operator calls it. */
  name: string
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
 * Each picture's steady error on a contact: 25 m in a direction of its own, so two tracks of one
 * contact sit apart on the map, as real sensors' would, instead of hiding one under the other.
 */
const BIAS_M = 25
const biasDeg = (key: string) => [...key].reduce((h, ch) => (h * 31 + ch.charCodeAt(0)) % 360, 7)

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
export type Decision = 'disposition' | TrackFlag | 'correlation'
/** An operator's decision: by whom (a node, or a TAK user's callsign), at what simulation second. */
export interface Decided {
  by: string
  at: number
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
export const decidedText = (d: Decided, now: number) => `${d.by} · ${ago(now, d.at)}`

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
    for (const picture of PICTURES) {
      const key = keyOf(c.id, picture)
      const trackedBy = assets
        .filter((a) => pictureOf(a) === picture && covers(a, c.lat, c.lon))
        .map((a) => a.id)
      const existing = byKey.get(key)
      if (!trackedBy.length) {
        if (existing && time - existing.lastSeen <= DROP_S) {
          next.set(key, { ...existing, trackedBy: [], quality: Math.max(0, existing.quality - 1) })
        }
        continue
      }
      const at = advance(c.lat, c.lon, biasDeg(key), BIAS_M)
      const seen = { lat: at.lat, lon: at.lon, alt: c.alt, heading: c.heading, speed: c.speed, lastSeen: time, trackedBy }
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

/** Two tracks this close, of one kind and going the same way, are probably one thing… */
export const SUGGEST_RANGE_M = 150
const SUGGEST_HEADING_DEG = 30
/** …once they have stayed that way this long, so contacts crossing paths aren't offered. */
export const SUGGEST_AFTER_S = 5

/** Whether two tracks look like one thing right now. Never a pair an operator has split. */
export function looksSame(a: Track, b: Track, time: number) {
  if (a.platform !== b.platform || a.source || b.source) return false
  if (a.decorrelatedFrom === b.id || b.decorrelatedFrom === a.id) return false
  if (isStale(a, time) || isStale(b, time)) return false
  if (metresBetween(a.lat, a.lon, b.lat, b.lon) > SUGGEST_RANGE_M) return false
  // A contact standing still has no heading worth comparing.
  if (a.speed < 1 && b.speed < 1) return true
  return Math.abs(((a.heading - b.heading + 540) % 360) - 180) <= SUGGEST_HEADING_DEG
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
