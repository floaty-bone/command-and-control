import { kindLabel, type Asset } from './assets'
import { isAirborne, PLATFORM_LABEL } from './contacts'
import { DISPOSITION_LABEL } from './disposition'
import { HEALTH_LABEL, healthOf } from './health'
import { identityWords } from './identity'
import { statusLabel, TASK_DEFS, whoOf, type Task } from './tasks'
import { flagsOf, type Track } from './tracks'
import { contains, ZONE_KIND_LABEL, type Zone } from './zones'

/**
 * Search, the way an operator types it: words, all of which must match, each anywhere in what the
 * row says about the thing or the names of the zones it's inside. `hostile uav`, `threat`,
 * `air ridge` (in the zone called Ridge) — Lattice's "hostile AND air" filter and its `WITHIN`, with
 * no syntax to learn.
 */
export const words = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean)

const matches = (terms: string[], said: (string | undefined)[]) => {
  const text = said.filter(Boolean).join(' ').toLowerCase()
  return terms.every((w) => text.includes(w))
}

const zonesAt = (zones: Zone[], lat: number, lon: number) => zones.filter((z) => contains(z, lat, lon)).map((z) => z.name)

export const trackMatches = (t: Track, terms: string[], zones: Zone[]) =>
  !terms.length ||
  matches(terms, [
    t.name,
    PLATFORM_LABEL[t.platform],
    DISPOSITION_LABEL[t.disposition],
    isAirborne(t.platform) ? 'air' : 'ground',
    ...flagsOf(t),
    t.source,
    ...(t.members ?? []).map((m) => m.name),
    ...zonesAt(zones, t.lat, t.lon),
    ...identityWords(t),
  ])

/** `team` is the name of the team it is in, so typing a team's name lists the team. */
export const assetMatches = (a: Asset, terms: string[], zones: Zone[], team?: string) =>
  !terms.length || matches(terms, [a.callsign, kindLabel(a), HEALTH_LABEL[healthOf(a)], team, ...zonesAt(zones, a.lat, a.lon), ...identityWords(a)])

export const zoneMatches = (z: Zone, terms: string[]) => !terms.length || matches(terms, [z.name, ZONE_KIND_LABEL[z.kind]])

/** An order by its number, what it is, its asset, where it has got to and who gave it: `ops-2 failed`. */
export const taskMatches = (t: Task, terms: string[], assets: Asset[]) =>
  !terms.length ||
  matches(terms, [
    t.name,
    TASK_DEFS[t.spec.type].label,
    assets.find((a) => a.id === t.assetId)?.callsign,
    statusLabel(t),
    t.error?.message,
    whoOf(t.by),
  ])
