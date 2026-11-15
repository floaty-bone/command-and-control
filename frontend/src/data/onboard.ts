/**
 * What each node holds on board (WEATHER_PLAN.md step 3): the weather, terrain and other sources it decides with,
 * for the area its assets can reach, as the node says on its own entity (`node-<id>`).
 */

import type { Entity } from '../gen/c2/v1alpha/entity_pb'
import { timestampMs } from '@bufbuild/protobuf/wkt'
import { fromTime } from '../proto/convert'
import { ageText, runName, sizeText, type SourceTier } from './sources'
import type { ReadyLine } from './route'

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
  /** A wrong value could put a drone into the ground (terrain): what an asset's Data column reads. */
  critical: boolean
  /** While it loads (MESH_DATA_PLAN.md step 2): the size of all it wants, the pieces in of objects not yet whole,
   *  and the rate they arrived at over the last 30 s. */
  wantedBytes: number
  loadingBytes: number
  rate: number
  /** What is wanted and not held while its node isn't on a cable to load bulk (MESH_DATA_PLAN.md step 3). */
  waitsBytes: number
  /** A versioned source's sheets of the edition in force held whole, by object id; and the holder most of its bytes
   *  came from over the last 30 s, empty when nothing arrived (MESH_DATA_PLAN.md step 4). */
  wholeSheets: string[]
  fromNode: string
  /** The nodes its node counts as holding a whole copy of what it holds for, itself included (MESH_DATA_PLAN.md
   *  step 5); empty on an asset's node and where it isn't counted. */
  copies: string[]
}

/** What a node is, as it reads itself (MESH_DATA_PLAN.md step 4); null where it doesn't say. */
export interface NodeCapabilities {
  diskTotal: number
  diskFree: number
  power: 'mains' | 'battery' | null
  internet: 'up' | 'down' | 'cut' | null
  /** Sources it fetches now, and those it stands by for, by name (MESH_DATA_PLAN.md step 6). */
  fetching: string[]
  standby: string[]
}

export interface HeldData {
  /** The node, "asset-2". */
  node: string
  role: string
  sources: HeldSource[]
  reachM: number
  bytes: number
  assetIds: string[]
  /** Everything taken in from peers since the node started (MESH_DATA_PLAN.md step 2). */
  receivedBytes: number
  capabilities: NodeCapabilities | null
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
      critical: s.critical,
      wantedBytes: Number(s.wantedBytes),
      loadingBytes: Number(s.loadingBytes),
      rate: s.rateBytesPerS,
      waitsBytes: Number(s.waitsBytes),
      wholeSheets: [...s.wholeSheets],
      fromNode: s.fromNode,
      copies: [...s.copies],
    })),
    reachM: h.reachM,
    bytes: Number(h.bytes),
    assetIds: [...h.assetIds],
    receivedBytes: Number(h.receivedBytes),
    capabilities: h.capabilities
      ? {
          diskTotal: Number(h.capabilities.diskTotalBytes),
          diskFree: Number(h.capabilities.diskFreeBytes),
          power: (['mains', 'battery'] as const)[h.capabilities.power - 1] ?? null,
          internet: (['up', 'down', 'cut'] as const)[h.capabilities.internet - 1] ?? null,
          fetching: [...h.capabilities.fetching],
          standby: [...h.capabilities.standby],
        }
      : null,
  }
}

/**
 * A node's detail line in the link popover (MESH_DATA_PLAN.md step 4): "1.2 TB free of 2.0 TB · mains · internet up ·
 * standby: GFS, ECMWF · Terrain 84 squares, 2 sheets whole · 7.1 GB held". Only what the node says.
 */
export function nodeDetail(h: HeldData): string {
  const parts: string[] = []
  const c = h.capabilities
  if (c && c.diskTotal > 0) parts.push(`${sizeText(c.diskFree)} free of ${sizeText(c.diskTotal)}`)
  if (c?.power) parts.push(c.power)
  if (c?.internet) parts.push(`internet ${c.internet}`)
  // What it fetches and stands by for (MESH_DATA_PLAN.md step 6), names cut to a few.
  const few = (names: string[]) => (names.length > 4 ? `${names.slice(0, 4).join(', ')} +${names.length - 4}` : names.join(', '))
  if (c?.fetching.length) parts.push(`fetching: ${few(c.fetching)}`)
  if (c?.standby.length) parts.push(`standby: ${few(c.standby)}`)
  for (const s of h.sources.filter((s) => s.edition && s.held > 0)) {
    const sheets = s.wholeSheets.length
    parts.push(`${shortName(s)} ${s.held.toLocaleString()} squares${sheets ? `, ${sheets} sheet${sheets === 1 ? '' : 's'} whole` : ''}`)
  }
  if (h.bytes > 0) parts.push(`${sizeText(h.bytes)} held`)
  return parts.join(' · ')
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

/**
 * A source on its way (MESH_DATA_PLAN.md step 2): "40%", "6 KB/s · ~50 min", the sizes in its title ("12 of 30 MB
 * loaded"), so the line stays one line in the inspector; null when it is all held or nothing of it is arriving or
 * part-arrived.
 */
export function loadingText(s: HeldSource): { text: string; meta: string; title: string } | null {
  if (s.live || s.held >= s.wanted || (s.loadingBytes === 0 && s.rate === 0 && s.waitsBytes === 0)) return null
  const done = s.bytes + s.loadingBytes
  const total = Math.max(s.wantedBytes, done, 1)
  const pct = Math.min(99, Math.floor((100 * done) / total))
  const [n, unit] = sizeText(done).split(' ')
  const of = sizeText(total)
  const size = of.endsWith(` ${unit}`) ? `${n} of ${of}` : `${sizeText(done)} of ${of}`
  // Off a cable, bulk waits for one (MESH_DATA_PLAN.md step 3): said instead of a rate, its size in the title so the
  // line stays short enough to read whole in the inspector.
  if (s.waitsBytes > 0) return { text: `${pct}%`, meta: 'waits for cable', title: `${size} loaded, ${sizeText(s.waitsBytes)} waits for cable` }
  const left = (total - done) / Math.max(s.rate, 1)
  const eta = left < 90 ? `~${Math.max(1, Math.round(left))} s` : left < 5400 ? `~${Math.round(left / 60)} min` : `~${Math.round(left / 3600)} h`
  // Where it comes from, in the title beside the sizes (MESH_DATA_PLAN.md step 4).
  const from = s.fromNode ? ` from ${s.fromNode}` : ''
  return { text: `${pct}%`, meta: s.rate > 0 ? `${sizeText(s.rate)}/s · ${eta}` : 'nothing arriving', title: `${size} loaded${from}` }
}

/** One source, as its line says it: "06Z · 12 of 12 · 3.4 MB", "Off · kept to its next run". */
export function heldText(s: HeldSource, time: number): { text: string; meta: string; warn: boolean; title?: string } {
  const loading = loadingText(s)
  // A versioned source (CRITICAL_DATA_PLAN.md step 5): its edition in force, how much of its reach is held, checked.
  if (s.edition) {
    const pct = s.wanted > 0 ? Math.floor((100 * s.held) / s.wanted) : 100
    if (loading) return { ...loading, warn: true }
    const checked = s.failed > 0 ? `${s.failed} failed check` : s.verifiedAt > 0 ? `✓ ${ageText(time - s.verifiedAt)}` : ''
    return { text: `${pct}%`, meta: checked, warn: pct < 100 || s.failed > 0 }
  }
  if (loading) return { ...loading, warn: false }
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
  // A versioned source short of its reach says how much it holds ("Terrain 16%"), and a failed check if any; the
  // rest say their age.
  if (old) {
    const t = heldText(old, time)
    const text = old.edition ? `${shortName(old)} ${t.text}${old.failed > 0 ? ` · ${t.meta}` : ''}` : `${shortName(old)} ${t.meta}`
    return { text, warn: true }
  }
  if (missing.length) {
    const held = missing.reduce((n, s) => n + s.held, 0)
    const wanted = missing.reduce((n, s) => n + s.wanted, 0)
    return { text: `Fetching ${held} of ${wanted}`, warn: false }
  }
  if (!on.length) return { text: 'Nothing held', warn: false }
  const names = on.map((s) => (s.model && s.runMs ? `${s.model} ${runName(s.runMs)}` : shortName(s)))
  return { text: `${names.join(' · ')}${h.reachM > 0 ? ` · ${Math.round(h.reachM / 1000)} km` : ''}`, warn: false }
}

/**
 * An asset's Data column (MESH_DATA_PLAN.md step 1): how its node holds the critical sources over the asset's area.
 * `✓` all held and checked, the percentage held when short, `!` when held data failed its check; `—` when its node
 * holds no critical source or doesn't say.
 */
export function dataMark(h: HeldData | null | undefined): { text: string; warn: boolean; title: string } {
  const critical = (h?.sources ?? []).filter((s) => s.critical && !s.off)
  if (!critical.length) return { text: '—', warn: false, title: 'No critical data held here' }
  const failed = critical.find((s) => s.failed > 0 && s.held < s.wanted)
  if (failed) return { text: '!', warn: true, title: `${shortName(failed)}: held data failed its check` }
  const held = critical.reduce((n, s) => n + s.held, 0)
  const wanted = critical.reduce((n, s) => n + s.wanted, 0)
  if (held < wanted) {
    const pct = Math.floor((100 * held) / Math.max(wanted, 1))
    return { text: `${pct}%`, warn: true, title: critical.map((s) => `${shortName(s)} ${s.held.toLocaleString()} of ${s.wanted.toLocaleString()}`).join(' · ') }
  }
  return { text: '✓', warn: false, title: critical.map((s) => `${shortName(s)} held and checked`).join(' · ') }
}

/**
 * The live order's line in On board (MESH_DATA_PLAN.md step 1): each critical source along its route, then each
 * forecast's run and age. "Terrain ✓ · GFS 12Z 2 h ✓"; "Terrain 82%" when short, "Terrain !" when held data failed
 * its check; a forecast past its limit "old".
 */
export function orderReadyText(lines: ReadyLine[], time: number): { text: string; warn: boolean; title: string } {
  const short = (l: ReadyLine) => (l.sourceId === 'src-terrain' ? 'Terrain' : l.model || l.name)
  const parts = lines.map((l) => {
    if (l.critical) {
      if (l.state === 'ok') return `${short(l)} ✓`
      if (l.state === 'bad') return `${short(l)} !`
      if (l.state === 'old') return `${short(l)} out of date`
      return `${short(l)} ${Math.floor((100 * l.held) / Math.max(l.wanted, 1))}%`
    }
    const run = l.madeMs ? ` ${runName(l.madeMs)}` : ''
    const age = l.madeAt > 0 ? ` ${Math.round((time - l.madeAt) / 3600)} h` : ''
    return `${short(l)}${run}${age} ${l.state === 'old' ? 'old' : '✓'}`
  })
  const warn = lines.some((l) => l.state !== 'ok')
  const title = lines
    .filter((l) => l.critical)
    .map((l) => `${l.name}: ${l.held.toLocaleString()} of ${l.wanted.toLocaleString()} squares along the route held`)
    .join(' · ')
  return { text: parts.join(' · '), warn, title }
}
