import type { Asset } from './assets'
import type { Contact, Platform } from './contacts'
import type { Disposition } from './disposition'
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
  /** The contact this track is of. One contact is always one track here (no correlation yet). */
  contactId: string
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
}

/** The yes/no calls an operator can make on a track besides its disposition. */
export type TrackFlag = 'threat' | 'highValue'
/** Everything an operator can decide about a track. */
export type Decision = 'disposition' | TrackFlag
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
  const byContact = new Map(tracks.map((t) => [t.contactId, t]))
  const next = new Map<string, Track>()
  let count = opened

  for (const c of contacts) {
    const trackedBy = assets
      .filter((a) => covers(a, c.lat, c.lon))
      .map((a) => a.id)
    const existing = byContact.get(c.id)
    if (!trackedBy.length) {
      if (existing && time - existing.lastSeen <= DROP_S) {
        next.set(c.id, { ...existing, trackedBy: [], quality: Math.max(0, existing.quality - 1) })
      }
      continue
    }
    const seen = { lat: c.lat, lon: c.lon, alt: c.alt, heading: c.heading, speed: c.speed, lastSeen: time, trackedBy }
    if (existing) {
      next.set(c.id, {
        ...existing,
        ...seen,
        hits: existing.hits + 1,
        quality: Math.min(MAX_QUALITY, existing.quality + 1),
      })
      continue
    }
    count += 1
    next.set(c.id, {
      id: `trk-${count}`,
      name: `TRK-${String(count).padStart(3, '0')}`,
      contactId: c.id,
      platform: c.platform,
      disposition: 'unknown',
      decisions: {},
      threat: false,
      highValue: false,
      firstSeen: time,
      hits: 1,
      quality: 1,
      ...seen,
    })
  }
  // Keep the order tracks were opened in, so lists built from this don't reshuffle every tick.
  const ordered = tracks.flatMap((t) => next.get(t.contactId) ?? [])
  for (const t of next.values()) if (!byContact.has(t.contactId)) ordered.push(t)
  return { tracks: ordered, tracksOpened: count }
}
