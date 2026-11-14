/**
 * What each node holds on board (WEATHER_PLAN.md step 3): the weather, terrain and other sources it decides with,
 * for the area its assets can reach, as the node says on its own entity (`node-<id>`).
 */

import type { Entity } from '../gen/c2/v1alpha/entity_pb'
import { timestampMs } from '@bufbuild/protobuf/wkt'
import { fromTime } from '../proto/convert'
import { ageText, runName, sizeText, type SourceTier } from './sources'

export interface HeldSource {
  /** The source's entity id, "src-wx-gfs". */
  sourceId: string
  name: string
  held: number
  wanted: number
  bytes: number
  /** The run held, for a model; when the newest held was made, for the rest: milliseconds since 1970 for its
   *  name, and seconds on the node's clock for its age; 0 when unknown. */
  runMs: number
  runAt: number
  off: boolean
  /** Its items arrive as entities: counted, not fetched. */
  live: boolean
  /** A model's run: "GFS"; empty for the rest. */
  model: string
  /** A versioned source's (CRITICAL_DATA_PLAN.md steps 3, 4): the edition in force here, "GLO-30 · EGM96 v1 r17"; the
   *  next, held beside it until it takes over, with how much of it is held, percent; when its held objects were
   *  last all checked (seconds on the node's clock, 0 never) and how many failed since the node started. */
  edition: string
  nextEdition: string
  nextPercent: number
  verifiedAt: number
  failed: number
  /** Its source's tier; null from a node that doesn't say. */
  tier: SourceTier | null
}

export interface HeldData {
  /** The node, "asset-2". */
  node: string
  role: string
  sources: HeldSource[]
  reachM: number
  bytes: number
  capBytes: number
  assetIds: string[]
}

export function entityToHeld(e: Entity): HeldData | null {
  const h = e.heldData
  if (!h) return null
  return {
    node: e.entityId.replace(/^node-/, ''),
    role: h.role,
    sources: h.sources.map((s) => ({
      sourceId: s.sourceId,
      name: s.name,
      held: s.held,
      wanted: s.wanted,
      bytes: Number(s.bytes),
      runMs: s.runTime ? timestampMs(s.runTime) : 0,
      runAt: fromTime(s.runTime),
      off: s.off,
      live: s.live,
      model: s.model,
      edition: s.edition,
      nextEdition: s.nextEdition,
      nextPercent: s.nextPercent,
      verifiedAt: s.verifiedTime ? fromTime(s.verifiedTime) : 0,
      failed: s.failed,
      tier: TIERS[s.tier] ?? null,
    })),
    reachM: h.reachM,
    bytes: Number(h.bytes),
    capBytes: Number(h.capBytes),
    assetIds: [...h.assetIds],
  }
}

/** `SourceTier` by its number on the wire. */
const TIERS: (SourceTier | null)[] = [null, 'static', 'cycled', 'updated', 'event', 'perishable']

/** The order tiers are read in, slowest first (CRITICAL_DATA_PLAN.md). */
export const TIER_ORDER: SourceTier[] = ['static', 'cycled', 'updated', 'event', 'perishable']

/** A model run older than this is said in the warning colour: two runs missed. */
const OLD_RUN_S = 13 * 3600

/** A source's short name, as the row says it. */
export function shortName(s: HeldSource): string {
  if (s.model) return s.model
  const known: Record<string, string> = { 'src-metar': 'METAR', 'src-ourairports': 'Airfields', 'src-terrain': 'Terrain' }
  return known[s.sourceId] ?? s.name
}

/** One source, as its line says it: "06Z · 12 of 12 · 3.4 MB", "Off · kept to its next run". */
export function heldText(s: HeldSource, time: number): { text: string; meta: string; warn: boolean } {
  // A versioned source (CRITICAL_DATA_PLAN.md step 5): its edition in force, how much of its reach is held, checked.
  if (s.edition) {
    const pct = s.wanted > 0 ? Math.floor((100 * s.held) / s.wanted) : 100
    const checked = s.failed > 0 ? `${s.failed} failed check` : s.verifiedAt > 0 ? `✓ ${ageText(time - s.verifiedAt)}` : ''
    return { text: `${pct}%`, meta: checked, warn: pct < 100 || s.failed > 0 }
  }
  const old = s.model !== '' && s.runAt > 0 && time - s.runAt > OLD_RUN_S
  const age = s.runAt > 0 ? `${Math.round((time - s.runAt) / 3600)} h old` : ''
  if (s.live) return { text: `${s.held.toLocaleString()} live`, meta: s.off ? 'Off' : '', warn: false }
  const what = s.model && s.runMs ? `${runName(s.runMs)} · ` : ''
  const count = s.held === s.wanted ? `${s.held}` : `${s.held} of ${s.wanted}`
  return {
    text: `${what}${count}${s.bytes ? ` · ${sizeText(s.bytes)}` : ''}`,
    meta: s.off ? 'Off · kept to its next run' : old ? age : '',
    warn: old,
  }
}

/**
 * The quiet line in the asset's inspector: "GFS 06Z · ECMWF 00Z · Terrain · METAR · 120 km"; "Fetching 7 of 12"
 * while it fills; "GFS 14 h old" in the warning colour when a run is two behind.
 */
export function onboardLine(h: HeldData, time: number): { text: string; warn: boolean } {
  const on = h.sources.filter((s) => !s.off && (s.live || s.wanted > 0))
  const missing = on.filter((s) => !s.live && s.held < s.wanted)
  const old = on.find((s) => heldText(s, time).warn)
  if (old) return { text: `${shortName(old)} ${heldText(old, time).meta}`, warn: true }
  if (missing.length) {
    const held = missing.reduce((n, s) => n + s.held, 0)
    const wanted = missing.reduce((n, s) => n + s.wanted, 0)
    return { text: `Fetching ${held} of ${wanted}`, warn: false }
  }
  if (!on.length) return { text: 'Nothing held', warn: false }
  const names = on.map((s) => (s.model && s.runMs ? `${s.model} ${runName(s.runMs)}` : shortName(s)))
  return { text: `${names.join(' · ')}${h.reachM > 0 ? ` · ${Math.round(h.reachM / 1000)} km` : ''}`, warn: false }
}
