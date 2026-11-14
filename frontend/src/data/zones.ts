import { advance, bearingTo, M_PER_DEG, metresBetween } from './geo'

/**
 * What an area means — Lattice's control-area types (`geoDetails.controlArea.type`) plus a watch
 * area standing in for its engagement / hazard zones:
 *
 * - keepIn: our assets must stay inside.
 * - keepOut: our assets must stay out.
 * - watch: ground we're watching; places no constraint on our assets.
 * - loiter: somewhere to hold; a place, not a rule.
 */
export type ZoneKind = 'keepIn' | 'keepOut' | 'watch' | 'loiter'

export const ZONE_KIND_LABEL: Record<ZoneKind, string> = {
  keepIn: 'Keep-in',
  keepOut: 'Keep-out',
  watch: 'Watch',
  loiter: 'Loiter',
}

export interface LatLon {
  lat: number
  lon: number
}

/**
 * Lattice's `geoShape` narrowed to the two shapes an operator draws: a polygon (its single outer
 * ring, listed open — the closing point is implied, unlike Lattice's) or a circle (Lattice's
 * ellipse with equal axes).
 */
export type ZoneShape = { polygon: LatLon[] } | { circle: { center: LatLon; radiusM: number } }

/** What a zone's floor or ceiling is measured from: mean sea level or the ground under it. */
export type AltRef = 'msl' | 'agl'

/** A floor or a ceiling, in metres. */
export interface Level {
  m: number
  ref: AltRef
}

/** When a zone is in force: from `start` until `end`, in seconds on the node's clock. */
export interface ZoneWindow {
  start: number
  end: number
}

/** An area drawn on the map that means something — Lattice's `TEMPLATE_GEO`, with `noExpiry`. */
export interface Zone {
  id: string
  name: string
  kind: ZoneKind
  shape: ZoneShape
  /** Its floor (absent: the ground) and ceiling (absent: unlimited) (ROUTE_PLANNING_PLAN step 1.1). */
  floor?: Level
  ceiling?: Level
  /** When it is in force, merged and in order. Absent or empty: always. */
  active?: ZoneWindow[]
  /** A keep-out held by the other side. */
  hostile?: boolean
}

/** Windows in order, overlapping or touching ones joined, empty ones dropped (the node's `merge_windows`). */
export function mergeWindows(windows: ZoneWindow[]): ZoneWindow[] {
  const out: ZoneWindow[] = []
  for (const w of [...windows].filter((x) => x.end > x.start).sort((a, b) => a.start - b.start)) {
    const last = out[out.length - 1]
    if (last && w.start <= last.end) last.end = Math.max(last.end, w.end)
    else out.push({ ...w })
  }
  return out
}

/** Whether it is in force at `at`: always when it lists no windows. */
export const activeAt = (zone: Zone, at: number) => !zone.active?.length || zone.active.some((w) => w.start <= at && at < w.end)

/** Whether every window has passed: it stays drawn, dim, and binds nothing again. */
export const expired = (zone: Zone, at: number) => !!zone.active?.length && zone.active.every((w) => w.end <= at)

/**
 * Whether a zone binds something at `altMsl` metres over ground at `groundMsl` (if known), at `at`: not outside
 * its windows, below its floor or above its ceiling. A level above ground over unknown ground binds, the safe
 * side. The node's `zones::applies` is the same rule.
 */
export function appliesAt(zone: Zone, at: number, altMsl?: number, groundMsl?: number): boolean {
  return activeAt(zone, at) && withinLevels(zone, altMsl, groundMsl)
}

/** Whether a height is between a zone's floor and ceiling, whenever it is in force. Unknown heights are within. */
export function withinLevels(zone: Zone, altMsl?: number, groundMsl?: number): boolean {
  if (altMsl === undefined) return true
  const level = (l: Level | undefined) => (!l ? undefined : l.ref === 'msl' ? l.m : groundMsl === undefined ? undefined : groundMsl + l.m)
  const floor = level(zone.floor)
  const ceiling = level(zone.ceiling)
  return !(floor !== undefined && altMsl < floor) && !(ceiling !== undefined && altMsl > ceiling)
}

/** Why these levels can't stand, or null: a floor not below its ceiling on the same reference. */
export function levelsProblem(floor: Level | undefined, ceiling: Level | undefined): string | null {
  if (floor && ceiling && floor.ref === ceiling.ref && floor.m >= ceiling.m) {
    return `Floor ${floor.m.toLocaleString('en-GB')} m is not below the ceiling ${ceiling.m.toLocaleString('en-GB')} m`
  }
  return null
}

const two = (n: number) => String(n).padStart(2, '0')
const clock = (s: number) => {
  const d = new Date(s * 1000)
  return `${two(d.getHours())}:${two(d.getMinutes())}`
}
const day = (s: number) => {
  const d = new Date(s * 1000)
  return `${two(d.getDate())}/${two(d.getMonth() + 1)}`
}

/** "14:00–16:30", with the day when it isn't `today`'s, and the end's day when it runs past midnight. */
export function windowText(w: ZoneWindow, today: number): string {
  const sameDay = (a: number, b: number) => new Date(a * 1000).toDateString() === new Date(b * 1000).toDateString()
  const start = sameDay(w.start, today) ? clock(w.start) : `${day(w.start)} ${clock(w.start)}`
  const end = sameDay(w.end, w.start) ? clock(w.end) : `${day(w.end)} ${clock(w.end)}`
  return `${start}–${end}`
}

/** "0–3,000 m MSL", "500 m AGL – 3,000 m MSL", "Above 300 m AGL", or null with neither. */
export function levelsText(zone: Zone): string | null {
  const { floor, ceiling } = zone
  if (!floor && !ceiling) return null
  const m = (l: Level) => `${l.m.toLocaleString('en-GB')} m`
  const r = (l: Level) => l.ref.toUpperCase()
  if (floor && ceiling) return floor.ref === ceiling.ref ? `${floor.m.toLocaleString('en-GB')}–${m(ceiling)} ${r(ceiling)}` : `${m(floor)} ${r(floor)} – ${m(ceiling)} ${r(ceiling)}`
  if (ceiling) return `0–${m(ceiling)} ${r(ceiling)}`
  return `Above ${m(floor!)} ${r(floor!)}`
}

/** The hover card's line: "Active 14:00–16:30 · 0–3,000 m MSL", or null for a zone with neither. */
export function limitsText(zone: Zone, now: number): string | null {
  const times = zone.active?.length ? `Active ${zone.active.map((w) => windowText(w, now)).join(', ')}` : null
  const parts = [times, levelsText(zone)].filter(Boolean)
  return parts.length ? parts.join(' · ') : null
}

/** Whether something is in a zone's volume: inside its shape, between its floor and ceiling. */
export const isInside = (zone: Zone, at: { lat: number; lon: number; alt?: number }) => contains(zone, at.lat, at.lon) && withinLevels(zone, at.alt)

/** Polygon vertices as metres east/north of a reference point, in the same flat frame as geo.ts. */
const toLocal = (points: LatLon[], ref: LatLon) => {
  const cos = Math.cos((ref.lat * Math.PI) / 180)
  return points.map((p) => ({ x: (p.lon - ref.lon) * M_PER_DEG * cos, y: (p.lat - ref.lat) * M_PER_DEG }))
}

/** Whether a point lies inside the zone — Lattice's `COMPARATOR_WITHIN`. */
export function contains(zone: Zone, lat: number, lon: number): boolean {
  if ('circle' in zone.shape) {
    const { center, radiusM } = zone.shape.circle
    return metresBetween(lat, lon, center.lat, center.lon) <= radiusM
  }
  // Ray cast eastward from the point, counting edge crossings; odd means inside.
  const ring = toLocal(zone.shape.polygon, { lat, lon })
  let inside = false
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
    const a = ring[i]
    const b = ring[j]
    if (a.y > 0 !== b.y > 0 && a.x + ((0 - a.y) * (b.x - a.x)) / (b.y - a.y) > 0) inside = !inside
  }
  return inside
}

/**
 * Whether any two non-adjacent edges of a chain of points cross: the chain as drawn so far
 * (`closed` false), or the finished ring including its closing edge (`closed` true). A polygon
 * whose edges cross has no single inside, so containment and area would both lie about it.
 */
export function edgesCross(points: LatLon[], closed: boolean): boolean {
  // Three points or fewer have no two edges that aren't neighbours.
  if (points.length < 4) return false
  const p = toLocal(points, points[0])
  const edges: [number, number][] = []
  for (let i = 0; i < p.length - 1; i++) edges.push([i, i + 1])
  if (closed) edges.push([p.length - 1, 0])
  const side = (a: { x: number; y: number }, b: { x: number; y: number }, c: { x: number; y: number }) =>
    Math.sign((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x))
  for (let i = 0; i < edges.length; i++) {
    for (let j = i + 1; j < edges.length; j++) {
      const [a, b] = edges[i]
      const [c, d] = edges[j]
      if (a === c || a === d || b === c || b === d) continue // neighbours share a corner, not a crossing
      if (
        side(p[a], p[b], p[c]) !== side(p[a], p[b], p[d]) &&
        side(p[c], p[d], p[a]) !== side(p[c], p[d], p[b])
      ) {
        return true
      }
    }
  }
  return false
}

/** Area in km², for the zone's details. */
export function areaKm2(zone: Zone): number {
  if ('circle' in zone.shape) return (Math.PI * zone.shape.circle.radiusM ** 2) / 1e6
  const ring = toLocal(zone.shape.polygon, zone.shape.polygon[0])
  let twice = 0
  for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) twice += ring[j].x * ring[i].y - ring[i].x * ring[j].y
  return Math.abs(twice) / 2 / 1e6
}

/** Where a zone is centred: a circle's centre, or a polygon's vertex average. */
export function zoneCenter(zone: Zone): LatLon {
  if ('circle' in zone.shape) return zone.shape.circle.center
  const ring = zone.shape.polygon
  return { lat: ring.reduce((s, p) => s + p.lat, 0) / ring.length, lon: ring.reduce((s, p) => s + p.lon, 0) / ring.length }
}

/**
 * The outline as points no more than `spacingM` apart, closed (last equals first). Dense enough to
 * follow the terrain between corners when each point is lifted to the ground height under it.
 */
export function outline(zone: Zone, spacingM = 40, maxPoints = Infinity): LatLon[] {
  if ('circle' in zone.shape) {
    const { center, radiusM } = zone.shape.circle
    const n = Math.min(maxPoints, Math.max(24, Math.ceil((2 * Math.PI * radiusM) / spacingM)))
    return Array.from({ length: n + 1 }, (_, i) => advance(center.lat, center.lon, (i * 360) / n, radiusM))
  }
  const corners = [...zone.shape.polygon, zone.shape.polygon[0]]
  // A big zone's outline is thinned to roughly `maxPoints` samples, so its cost stays bounded.
  if (Number.isFinite(maxPoints)) {
    let perimeterM = 0
    for (let i = 0; i < corners.length - 1; i++) {
      perimeterM += metresBetween(corners[i].lat, corners[i].lon, corners[i + 1].lat, corners[i + 1].lon)
    }
    spacingM = Math.max(spacingM, perimeterM / maxPoints)
  }
  const points: LatLon[] = []
  for (let i = 0; i < corners.length - 1; i++) {
    const a = corners[i]
    const b = corners[i + 1]
    const steps = Math.max(1, Math.ceil(metresBetween(a.lat, a.lon, b.lat, b.lon) / spacingM))
    for (let s = 0; s < steps; s++) {
      const f = s / steps
      points.push({ lat: a.lat + (b.lat - a.lat) * f, lon: a.lon + (b.lon - a.lon) * f })
    }
  }
  points.push(corners[0])
  return points
}

/**
 * Which zone rule an asset sent to this point would break, as a short warning, or null if none:
 * inside a keep-out zone, or (when there are keep-in zones) outside all of them. The same rules the
 * alert engine applies, asked before the order goes rather than after the asset arrives.
 */
export function objectiveConflict(zones: Zone[], lat: number, lon: number, at = Date.now() / 1000, altMsl?: number): string | null {
  // Only zones in force at arrival, at the height it will be there, count.
  const out = zones.find((z) => z.kind === 'keepOut' && appliesAt(z, at, altMsl) && contains(z, lat, lon))
  if (out) return `Inside keep-out ${out.name}`
  const keepIns = zones.filter((z) => z.kind === 'keepIn' && activeAt(z, at))
  if (keepIns.length && !keepIns.some((z) => appliesAt(z, at, altMsl) && contains(z, lat, lon))) {
    return `Outside keep-in ${keepIns.map((z) => z.name).join(', ')}`
  }
  return null
}

/** "250 m circle" / "5-corner polygon", for the zone's details: short enough for a narrow panel. */
export function shapeSummary(zone: Zone): string {
  if ('circle' in zone.shape) return `${Math.round(zone.shape.circle.radiusM)} m circle`
  return `${zone.shape.polygon.length}-corner polygon`
}

/** Longest name a zone can have: it's a map label, not a description. */
export const ZONE_NAME_MAX = 20

/** Zones are immutable: an edit replaces the one zone, so the map redraws only that one. */
const edit = (zones: Zone[], id: string, change: Partial<Zone>) =>
  zones.map((z) => (z.id === id ? { ...z, ...change } : z))

export const renameZone = (zones: Zone[], id: string, name: string) =>
  edit(zones, id, { name: name.trim().slice(0, ZONE_NAME_MAX) })

export const setZoneKind = (zones: Zone[], id: string, kind: ZoneKind) => edit(zones, id, { kind })

/** Its levels, times or hostility: what the inspector edits besides the name and kind. */
export const setZoneLimits = (zones: Zone[], id: string, change: Pick<Partial<Zone>, 'floor' | 'ceiling' | 'active' | 'hostile'>) =>
  edit(zones, id, { ...change, ...(change.active ? { active: mergeWindows(change.active) } : {}) })

export const removeZone = (zones: Zone[], id: string) => zones.filter((z) => z.id !== id)

/** ZONE-01, ZONE-02…: one past the highest number already used, so a deleted name isn't reused. */
export function nextZoneName(zones: Zone[]): string {
  const used = zones.map((z) => /^ZONE-(\d+)$/.exec(z.name)?.[1]).map(Number).filter(Number.isFinite)
  return `ZONE-${String(Math.max(0, ...used) + 1).padStart(2, '0')}`
}

/**
 * A new zone from a drawn shape: keep-out, since a line drawn round something is most often "stay
 * out of there", and the operator re-types it in the panel that opens on it.
 */
export const addZone = (zones: Zone[], id: string, shape: ZoneShape): Zone[] => [
  ...zones,
  { id, name: nextZoneName(zones), kind: 'keepOut', shape },
]

/** A strip `halfWidthM` either side of the straight line a→b: a road or a track to watch. */
const corridor = (a: LatLon, b: LatLon, halfWidthM: number): LatLon[] => {
  const along = bearingTo(a.lat, a.lon, b.lat, b.lon)
  const side = (p: LatLon, turn: number) => advance(p.lat, p.lon, along + turn, halfWidthM)
  return [side(a, -90), side(b, -90), side(b, 90), side(a, 90)]
}

// Seeded so the picture means something before anyone draws. Placed against the simulation
// (see docs/items/02-zones/ZONES_PLAN.md): the moving assets leave AO at staggered times in the first six
// minutes, ALPHA-1 flies through NO-GO in the first half minute, and ROAD
// lies over the hostile pickup's westbound leg.
export const INITIAL_ZONES: Zone[] = [
  {
    id: 'z-ao',
    name: 'AO',
    kind: 'keepIn',
    shape: {
      polygon: [
        { lat: 31.07, lon: -7.935 },
        { lat: 31.07, lon: -7.895 },
        { lat: 31.05, lon: -7.885 },
        { lat: 31.035, lon: -7.9 },
        { lat: 31.035, lon: -7.935 },
      ],
    },
  },
  {
    id: 'z-nogo',
    name: 'NO-GO',
    kind: 'keepOut',
    shape: { circle: { center: { lat: 31.0537, lon: -7.8983 }, radiusM: 250 } },
  },
  {
    id: 'z-road',
    name: 'ROAD',
    kind: 'watch',
    shape: { polygon: corridor({ lat: 31.062, lon: -7.93 }, { lat: 31.056, lon: -7.918 }, 150) },
  },
]
