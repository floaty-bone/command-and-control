/**
 * Outside data plugged in by configuration (DATA_SOURCES_PLAN.md): the sources a gateway fetches, their layers, and
 * the items in them. A live source's items arrive as entities; a reference source's as a snapshot of objects, one
 * set per layer, fetched only when its layer is ticked.
 */

export type SourceState = 'ok' | 'stale' | 'unreachable' | 'needsKey' | 'refused' | 'starting'
/** How a source's data changes, which decides how it is held and aged (CRITICAL_DATA_PLAN.md step 1). */
export type SourceTier = 'static' | 'cycled' | 'updated' | 'event' | 'perishable'
export type LayerStyle = 'point' | 'line' | 'area'

/** A terrain store (TERRAIN_PLAN.md step 3): each held region's 1° tiles held of all, and the rest as needed. */
export interface TerrainStore {
  regions: { name: string; held: number; wanted: number; bytes: number }[]
  otherTiles: number
  otherBytes: number
}

export interface SourceLayer {
  /** "<source entity id>/<layer id>": unique across sources, the key a tick is kept under. */
  key: string
  id: string
  name: string
  style: LayerStyle
  count: number
  /** A reference layer's snapshot: object ids, in order. Empty for a live layer. */
  parts: string[]
}

export interface Source {
  /** Its entity id, "src-metar". */
  id: string
  name: string
  group: string
  shape: 'live' | 'reference' | 'grid'
  /** As published; `stale` is worked out by the reader from when it last fetched. */
  state: SourceState
  error: string
  /** Seconds, on the node's clock; 0 before its first fetch. */
  fetchedAt: number
  everyS: number
  itemCount: number
  licence: string
  attribution: string
  format: string
  url: string
  keyEnv: string
  layers: SourceLayer[]
  /** A grid source's run held (WEATHER_PLAN.md): the model's weather tiles. */
  weather?: WeatherRun
  /** Who holds it on board (WEATHER_PLAN.md step 3): "asset", "operator". */
  onboard: string[]
  /** Switched off on board by an operator. */
  onboardOff: boolean
  /** The node fetching it, while its lease holds. */
  fetcher: string
  /** Until when its lease holds, seconds on the node's clock (0 unknown); the fetcher's rank, 0 a store or gateway,
   *  1 an operator node standing by; and on a standby, when the store it replaced was last heard (MESH_DATA_PLAN.md
   *  step 6). */
  leaseUntil: number
  fetchRank: number
  standbySince: number
  /** Its tier, null from a node that doesn't say; and the tier's limit in seconds, 0 when it has none. */
  tier: SourceTier | null
  staleAfterS: number
  maxAgeS: number
  /** A versioned source's edition in force, as its maker signed it (CRITICAL_DATA_PLAN.md step 2). */
  edition?: { version: string; revision: number; madeBy: string; madeMs: number; sheets: number; inputs: number }
  /** A terrain source's squares: how many, how big, the spacing in degrees; and the store they're made from. */
  terrain?: { squares: number; bytes: number; spacingDeg: number; store?: TerrainStore }
}

/** One model run as the gateway holds it, cut into tiles a node fetches for its reach. */
export interface WeatherRun {
  model: string
  /** When the run started: milliseconds since 1970 for its name ("06Z"), and seconds on the node's clock for its age. */
  runMs: number
  runAt: number
  steps: number[]
  fields: string[]
  levels: number[]
  tiles: WeatherTileRef[]
  bytes: number
  /** Hours of the run still to fetch. */
  pending: number
}

export interface WeatherTileRef {
  lat0: number
  lon0: number
  size: number
  firstHour: number
  lastHour: number
  objectId: string
  bytes: number
  /** The coarse world grid's, rather than a reach's fine one. */
  overview: boolean
}

/** A run's name as forecasters say it: "06Z". */
export const runName = (runMs: number) => `${String(new Date(runMs).getUTCHours()).padStart(2, '0')}Z`

/** "1.2 MB". */
export function sizeText(bytes: number): string {
  if (bytes < 1e6) return `${Math.max(1, Math.round(bytes / 1e3))} KB`
  if (bytes < 1e9) return `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`
  if (bytes < 1e12) return `${(bytes / 1e9).toFixed(bytes < 1e10 ? 1 : 0)} GB`
  return `${(bytes / 1e12).toFixed(bytes < 1e13 ? 1 : 0)} TB`
}

/** One item of a source, live or from a snapshot: what the map draws and the inspector shows. */
export interface LayerItem {
  /** Unique across every source: a live item's entity id, or "<source id>/<shape id>". */
  id: string
  sourceId: string
  /** The layer's key, "<source id>/<layer id>". */
  layer: string
  name: string
  kind: string
  style: LayerStyle
  /** Latitude, longitude pairs: one for a point, more for a line or a ring. */
  coords: [number, number][]
  tags: [string, string][]
  /** When the source saw it, in seconds; 0 when it doesn't say. */
  at: number
  /** How big it is, where the source says (a fire's radiative power); 0 when it doesn't. */
  magnitude: number
  /** A weather hazard's volume (WEATHER_PLAN.md step 4): a SIGMET, AIRMET, G-AIRMET, or a PIREP of moderate or worse. */
  hazard?: Hazard
}

/** A volume of the sky to avoid, for a time: the briefing's hazards. */
export interface Hazard {
  /** "TS", "TURB", "ICE", "VA", "TC", "MTW", "IFR", "CONVECTIVE"… */
  kind: string
  severity: string
  /** Metres above mean sea level; 0 base is the surface, 0 top not said. */
  baseM: number
  topM: number
  /** Seconds on the node's clock. */
  from: number
  to: number
  /** Milliseconds since 1970, for the time a briefing writes ("to 18:55Z"). */
  toMs: number
  movingToDeg: number
  speedMps: number
  /** "SIGMET", "AIRMET", "G-AIRMET", "PIREP". */
  product: string
  issuer: string
}

/** The hazards a briefing calls out loudest: drawn in the warning colour, the rest quieter. */
const LOUD = new Set(['TS', 'CONVECTIVE', 'VA', 'TC', 'SEV'])
export const isLoud = (h: Hazard) => LOUD.has(h.kind) || h.severity.includes('SEV')

/** As its label reads on the map: `TS · FL320 · to 18:55Z`. */
export function hazardLabel(h: Hazard): string {
  const fl = (m: number) => `FL${String(Math.round(m / 0.3048 / 100)).padStart(3, '0')}`
  const levels = h.topM > 0 ? (h.baseM > 0 ? `${fl(h.baseM)}–${fl(h.topM)}` : fl(h.topM)) : h.baseM > 0 ? `above ${fl(h.baseM)}` : ''
  const d = new Date(h.toMs)
  const to = h.toMs ? `to ${String(d.getUTCHours()).padStart(2, '0')}:${String(d.getUTCMinutes()).padStart(2, '0')}Z` : ''
  const what = h.severity && h.severity.length <= 8 && !/^\d+$/.test(h.severity) ? `${h.severity} ${h.kind}` : h.kind
  return [what, levels, to].filter(Boolean).join(' · ')
}

/** The map's own detail, the first group in the menu. */
export const MAP_GROUP = 'Map'

/** The order the menu's groups come in after the map's own: by the questions they answer (the plan's five). */
export const GROUP_ORDER = ['Energy', 'Critical sites', 'Telecoms', 'Air', 'Sea', 'Flight weather', 'Space', 'Hazards', 'Weather', 'Conditions', 'Cameras']

/** Its state as the operator should read it now: one that has missed two fetches is stale. */
export function sourceState(s: Source, now: number): SourceState {
  if (s.state === 'ok' && s.fetchedAt > 0 && s.everyS > 0 && now - s.fetchedAt > 2 * s.everyS) return 'stale'
  return s.state
}

/** When its newest data was made, seconds on the node's clock: a model's run, else its last fetch; 0 for none. */
export const madeAt = (s: Source) => s.weather?.runAt ?? s.fetchedAt

/**
 * Past its tier's limit (CRITICAL_DATA_PLAN.md step 1): an updated source out of date, a perishable one old. Still
 * used and shown, with its age. Static and event sources never are.
 */
export function isOld(s: Source, now: number): boolean {
  const limit = s.staleAfterS || s.maxAgeS
  const made = madeAt(s)
  return limit > 0 && made > 0 && now - made > limit
}

/** A limit as the inspector says it: "30 min", "16 h 30", "30 d". */
export function spanText(seconds: number): string {
  if (seconds < 3600) return `${Math.round(seconds / 60)} min`
  if (seconds < 2 * 86_400) {
    const m = Math.round((seconds % 3600) / 60)
    return `${Math.floor(seconds / 3600)} h${m ? ` ${String(m).padStart(2, '0')}` : ''}`
  }
  return `${Math.round(seconds / 86_400)} d`
}

const TIER_NAME: Record<SourceTier, string> = { static: 'Static', cycled: 'Cycled', updated: 'Updated', event: 'Event', perishable: 'Perishable' }

/** Its tier and what the tier means for its age: "Perishable · old after 16 h 30". */
export function tierText(s: Source): { tier: string; rule: string } | null {
  if (!s.tier) return null
  const rule =
    s.tier === 'static'
      ? 'never out of date'
      : s.tier === 'event'
        ? 'each item to its end'
        : s.staleAfterS
          ? `out of date after ${spanText(s.staleAfterS)}`
          : s.maxAgeS
            ? `old after ${spanText(s.maxAgeS)}`
            : s.tier === 'cycled'
              ? 'to its effective end'
              : ''
  return { tier: TIER_NAME[s.tier], rule }
}

/** "3 d", "12 min", "now": how old a source's data is, in the menu's few characters. */
export function ageText(seconds: number): string {
  const s = Math.max(0, seconds)
  if (s < 60) return 'now'
  if (s < 3600) return `${Math.floor(s / 60)} min`
  if (s < 86_400) return `${Math.floor(s / 3600)} h`
  return `${Math.floor(s / 86_400)} d`
}

/** What a source's row says instead of an age when it can't be drawn as it should. */
export function stateText(state: SourceState): string | null {
  switch (state) {
    case 'needsKey':
      return 'Needs key'
    case 'refused':
      return 'Refused'
    case 'starting':
      return 'Fetching'
    case 'unreachable':
      return 'Unreachable'
    default:
      return null
  }
}

/** Points from the wire: millionths of a degree, each the difference from the one before, the first from 0, 0. */
export function decodeCoords(coords: readonly number[]): [number, number][] {
  const out: [number, number][] = []
  let lat = 0
  let lon = 0
  for (let i = 0; i + 1 < coords.length; i += 2) {
    lat += coords[i]
    lon += coords[i + 1]
    out.push([lat / 1e6, lon / 1e6])
  }
  return out
}

/** Groups in menu order: the known ones first as GROUP_ORDER has them, any other after, by name. */
export function groupsOf(sources: Source[]): { group: string; sources: Source[] }[] {
  const by = new Map<string, Source[]>()
  for (const s of sources) by.set(s.group, [...(by.get(s.group) ?? []), s])
  const rank = (g: string) => {
    const i = GROUP_ORDER.indexOf(g)
    return i < 0 ? GROUP_ORDER.length : i
  }
  return [...by.entries()]
    .sort(([a], [b]) => rank(a) - rank(b) || a.localeCompare(b))
    .map(([group, list]) => ({ group, sources: list.sort((a, b) => a.name.localeCompare(b.name)) }))
}

/**
 * Who fetches a source, as its inspector says it (MESH_DATA_PLAN.md step 6): a standby laptop says so, with when a
 * store was last heard; no live lease at all means no fetcher is heard, and the data held is all there is, since then.
 */
export function fetcherText(s: Source, time: number, clock: (t: number) => string): { meta: string; cutOff: boolean } | null {
  if (!s.fetcher) return null
  if (s.leaseUntil > 0 && s.leaseUntil <= time) return { meta: `cut off from newer data since ${clock(s.leaseUntil)}`, cutOff: true }
  if (s.fetchRank > 0) return { meta: s.standbySince > 0 ? `standby, no store heard since ${clock(s.standbySince)}` : 'standby', cutOff: false }
  return { meta: '', cutOff: false }
}
