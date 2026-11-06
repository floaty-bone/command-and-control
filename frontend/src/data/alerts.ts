import { LINK_TIMEOUT_S, LOW_BATTERY, POWER_LABEL, type Asset } from './assets'
import { BATTERY_FAIL, BATTERY_WARN } from './health'
import { DISPOSITION_LABEL, type Disposition } from './disposition'
import type { Track } from './tracks'
import { activeAt, appliesAt, contains, ZONE_KIND_LABEL, type Zone } from './zones'

/** Lattice's `Alert.level`, in aviation CAS order: warning demands action, advisory is just to know. */
export type AlertLevel = 'advisory' | 'caution' | 'warning'

export const ALERT_LEVEL_LABEL: Record<AlertLevel, string> = {
  advisory: 'Advisory',
  caution: 'Caution',
  warning: 'Warning',
}

const RANK: Record<AlertLevel, number> = { advisory: 0, caution: 1, warning: 2 }

/**
 * A rule being broken by one asset or track: a zone's, or an asset's own health — Lattice's
 * `health.activeAlerts` entry. Active
 * while `clearedAt` is null; it clears itself the tick the condition stops, as Lattice's do.
 */
export interface Alert {
  id: string
  level: AlertLevel
  /** The zone whose rule it is, or null for an asset's health, which has no zone. */
  zoneId: string | null
  /** The asset or track breaking the rule. */
  subjectId: string
  /** Its callsign or track name, as of the last evaluation. */
  subject: string
  /** What it's doing wrong, short enough for a list row: "Inside NO-GO", "Left AO", "Hostile in ROAD". */
  rule: string
  /** The same in full, naming the zone's kind: "inside keep-out NO-GO". */
  detail: string
  raisedAt: number
  clearedAt: number | null
  /** The operator has seen it: it stops demanding attention but stays listed until it clears. */
  acknowledged: boolean
}

export const isActive = (a: Alert) => a.clearedAt === null

/** Active and not yet acknowledged: what the badges count. */
export const needsAttention = (a: Alert) => isActive(a) && !a.acknowledged

/** The most severe level among some alerts, or null if there are none. */
export const worstLevel = (alerts: Alert[]): AlertLevel | null =>
  alerts.reduce<AlertLevel | null>((w, a) => (w === null || RANK[a.level] > RANK[w] ? a.level : w), null)

/**
 * List order: active before cleared, then most severe first, then **oldest first**, so a new alert
 * joins the bottom of its level instead of pushing every row down. A list that reorders as alerts
 * arrive moves rows out from under the cursor, and the Ack the operator aimed at one alert lands
 * on another. Acknowledging doesn't move a row either: its dot turning to a ring is enough.
 * Cleared alerts follow, most recently cleared first.
 */
export const byUrgency = (a: Alert, b: Alert) =>
  Number(isActive(b)) - Number(isActive(a)) ||
  (isActive(a)
    ? RANK[b.level] - RANK[a.level] || a.raisedAt - b.raisedAt
    : (b.clearedAt ?? 0) - (a.clearedAt ?? 0))

export const acknowledge = (alerts: Alert[], id: string) =>
  alerts.map((a) => (a.id === id && isActive(a) ? { ...a, acknowledged: true } : a))

export const acknowledgeAll = (alerts: Alert[]) =>
  alerts.map((a) => (needsAttention(a) ? { ...a, acknowledged: true } : a))

/** Cleared alerts kept as history, most recent first, so the list shows what just happened. */
const HISTORY = 50

/** A watch zone's alert level for a track inside it, by what the track is thought to be. */
const WATCH_LEVEL: Partial<Record<Disposition, AlertLevel>> = {
  hostile: 'warning',
  suspicious: 'warning',
  unknown: 'caution',
  pending: 'caution',
  neutral: 'advisory',
  // Friendly and assumed friendly in a watch zone are no cause for alarm.
}

/** The key an alert is matched on from one tick to the next: its zone (or health) and its subject. */
const keyOf = (zoneId: string | null, subjectId: string) => `${zoneId ?? 'health'}|${subjectId}`

/** Every rule being broken right now, keyed by zone and subject. */
function breaches(zones: Zone[], assets: Asset[], tracks: Track[], time: number) {
  const found = new Map<string, Pick<Alert, 'level' | 'zoneId' | 'subjectId' | 'subject' | 'rule' | 'detail'>>()
  const add = (zone: Zone, subjectId: string, subject: string, level: AlertLevel, rule: string, detail: string) =>
    found.set(keyOf(zone.id, subjectId), { level, zoneId: zone.id, subjectId, subject, rule, detail })

  for (const zone of zones) {
    const kind = ZONE_KIND_LABEL[zone.kind].toLowerCase()
    if (zone.kind === 'keepOut' || zone.kind === 'keepIn') {
      for (const a of assets) {
        // Outside its windows a zone holds nobody in or out. In force, its volume is its shape between its floor
        // and ceiling: above a keep-out is clear of it, above a keep-in has left it.
        if (!activeAt(zone, time)) continue
        const inside = contains(zone, a.lat, a.lon) && appliesAt(zone, time, a.alt)
        if (zone.kind === 'keepOut' && inside) {
          add(zone, a.id, a.callsign, 'warning', `Inside ${zone.name}`, `inside ${kind} ${zone.name}`)
        }
        if (zone.kind === 'keepIn' && !inside) {
          add(zone, a.id, a.callsign, 'caution', `Left ${zone.name}`, `left ${kind} ${zone.name}`)
        }
      }
    }
    if (zone.kind === 'watch') {
      // A stale track still counts: its last known position is inside. A dropped one is gone.
      for (const t of tracks) {
        const level = WATCH_LEVEL[t.disposition]
        if (!level || !appliesAt(zone, time, t.alt) || !contains(zone, t.lat, t.lon)) continue
        const who = DISPOSITION_LABEL[t.disposition]
        add(zone, t.id, t.name, level, `${who} in ${zone.name}`, `${who.toLowerCase()} in ${kind} zone ${zone.name}`)
      }
    }
    // Loiter zones are places, not rules: nothing to break.
  }
  // An asset's own health. The text carries no live number, so an alert stays one alert as the
  // battery falls rather than being re-worded every tick; the panel shows the figure.
  for (const a of assets) {
    const health = (level: AlertLevel, rule: string, detail: string) =>
      found.set(keyOf(null, a.id), { level, zoneId: null, subjectId: a.id, subject: a.callsign, rule, detail })
    // A link down outranks whatever the battery last read: the figure is stale, and the thing the
    // operator has to deal with is that nobody is talking to it.
    if (a.link === 'offline') health('caution', 'Link down', `no contact for over ${LINK_TIMEOUT_S} s`)
    else {
      const power = POWER_LABEL[a.power]
      const lower = power.toLowerCase()
      if (a.battery < BATTERY_FAIL) health('warning', `${power} critical`, `${lower} below ${BATTERY_FAIL}%: failed`)
      else if (a.battery < LOW_BATTERY) health('caution', `${power} low`, `${lower} below ${LOW_BATTERY}%: return to base only, sensor degraded`)
      else if (a.battery < BATTERY_WARN) health('advisory', `${power} running down`, `${lower} below ${BATTERY_WARN}%`)
    }
  }
  return found
}

/**
 * One evaluation of every zone rule and asset-health rule against where everything is now: raises an alert for each new
 * breach, re-levels one whose subject has been reclassified, and clears the ones that have
 * stopped. Escalation un-acknowledges, so a track that turns out hostile can't hide behind the
 * caution the operator already dismissed.
 */
export function evaluate(
  alerts: Alert[],
  raised: number,
  zones: Zone[],
  assets: Asset[],
  tracks: Track[],
  time: number,
): { alerts: Alert[]; alertsRaised: number } {
  const now = breaches(zones, assets, tracks, time)
  let count = raised
  const active: Alert[] = []
  const cleared: Alert[] = []

  for (const a of alerts) {
    if (!isActive(a)) {
      cleared.push(a)
      continue
    }
    const key = keyOf(a.zoneId, a.subjectId)
    const breach = now.get(key)
    if (!breach) {
      cleared.push({ ...a, clearedAt: time })
      continue
    }
    now.delete(key) // handled: still breaking the same rule
    if (breach.level === a.level && breach.rule === a.rule && breach.subject === a.subject) {
      active.push(a)
      continue
    }
    const escalated = RANK[breach.level] > RANK[a.level]
    active.push({ ...a, ...breach, acknowledged: a.acknowledged && !escalated })
  }
  for (const breach of now.values()) {
    count += 1
    active.push({ id: `alert-${count}`, ...breach, raisedAt: time, clearedAt: null, acknowledged: false })
  }
  // Most recently cleared first, so trimming the history drops the oldest.
  cleared.sort((x, y) => (y.clearedAt ?? 0) - (x.clearedAt ?? 0))
  return { alerts: [...active, ...cleared.slice(0, HISTORY)], alertsRaised: count }
}
