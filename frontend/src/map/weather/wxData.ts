import { decodeWxTile, type WxField, type WxTile } from '../../lib/wxTile'
import type { WeatherRun, WeatherTileRef } from '../../data/sources'
import type { DecodeAsk } from './wxDecode'

/**
 * The weather a page draws (WEATHER_PLAN.md step 2): the tiles its node holds or fetches from a peer, read as
 * `c2-wx` reads them on the node. A value anywhere is smooth between grid points, linear in height between pressure
 * levels by each level's geopotential height there, and linear in time between the two forecast hours round the
 * time shown. The fine grid (0.25°, over the assets' reach and what operators look at) is read first; the world
 * grid (1°) everywhere else.
 *
 * Loading follows the weather apps (Windy, MapTiler, WeatherLayers): only what the layers drawn read is fetched and
 * decoded (one or two fields of a tile's twenty, the regional grids that carry them), in the weather's worker
 * (`wxWorker.ts`), off the page's thread; a
 * picture is read from a plane per square at the height and time shown, worked out once, rather than from every
 * level and both hours at every pixel; and the hours either side are fetched while one is looked at, so stepping
 * through time reads what is already here.
 */

// ---- Tiles ----

/** A tile and the fields decoded of it so far, by object id, the newest last. */
interface Held {
  tile: Promise<WxTile>
  has: Set<string>
}
const tiles = new Map<string, Held>()
// Radar is whole regions at full resolution (some 80 tiles), beside the models' grids.
const MAX_TILES = 400

/** Where the page's node serves objects: `http://host:port/objects/`. */
let objectBase = ''
export const setObjectBase = (base: string) => void (objectBase = base)

/** Decoders side by side (`wxDecode.ts`), so a layer of many tiles decodes on several cores at once. */
const POOL = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 4) - 2))
let decoders: Worker[] | null = null
let nextDecoder = 0
let decodeSeq = 0
const decoding = new Map<number, { resolve: (t: WxTile) => void; reject: (e: Error) => void }>()

/**
 * Fetches a tile and decodes the fields named, in one of the decoders where workers can start workers, else here.
 * The browser keeps its bytes (immutable, by id), so asking again for other fields of it reads them from there.
 */
async function decode(id: string, fields: string[]): Promise<WxTile> {
  if (typeof Worker === 'undefined') {
    const r = await fetch(objectBase + id)
    if (!r.ok) throw new Error(`tile ${id}: ${r.status}`)
    return decodeWxTile(new Uint8Array(await r.arrayBuffer()), new Set(fields))
  }
  decoders ??= Array.from({ length: POOL }, () => {
    const w = new Worker(new URL('./wxDecode.ts', import.meta.url), { type: 'module' })
    w.onmessage = (e: MessageEvent<{ seq: number; tile?: WxTile; error?: string }>) => {
      const asked = decoding.get(e.data.seq)
      decoding.delete(e.data.seq)
      if (e.data.tile) asked?.resolve(e.data.tile)
      else asked?.reject(new Error(e.data.error ?? `tile ${id} not decoded`))
    }
    return w
  })
  const ask: DecodeAsk = { seq: ++decodeSeq, url: objectBase + id, fields }
  return new Promise((resolve, reject) => {
    decoding.set(ask.seq, { resolve, reject })
    decoders![nextDecoder++ % decoders!.length].postMessage(ask)
  })
}

/** A tile with at least the fields named (those it carries), decoded once and kept. */
export function loadTile(id: string, names: ReadonlySet<string>): Promise<WxTile> {
  let held = tiles.get(id)
  if (held) {
    tiles.delete(id)
    tiles.set(id, held)
  }
  const missing = [...names].filter((n) => !held?.has.has(n))
  if (held && !missing.length) return held.tile
  const had = held?.tile.catch(() => null) ?? Promise.resolve(null)
  const tile = Promise.all([had, decode(id, missing)]).then(([t, more]) => {
    if (!t) return more
    // The same tile with more of its fields: the frames reading it see them too.
    t.fields.push(...more.fields.filter((f) => !t.fields.some((g) => g.name === f.name)))
    fieldIndex.delete(t)
    return t
  })
  held = { tile, has: new Set([...(held?.has ?? []), ...missing]) }
  tile.catch(() => tiles.get(id) === held && tiles.delete(id))
  tiles.set(id, held)
  while (tiles.size > MAX_TILES) tiles.delete(tiles.keys().next().value as string)
  return tile
}

// ---- A frame: one model (and the regional grids over it) at one time ----

/** What a value is read from at one forecast hour: a tile and the hour's place in it. */
interface At {
  tile: WxTile
  step: number
}

/**
 * One square of a grid at the time shown: its tiles at the two hours round it, as that square holds them. Squares
 * are bracketed each by their own hours: a square fetched later or in other blocks than its neighbours is read
 * between its own two hours rather than dropped (dropped, the grid under it showed through in a straight-edged hole).
 */
interface Square {
  a: At
  b: At
  frac: number
  /** Planes worked out for a field at a height, by field and height: read for every pixel, so no key is built. */
  planes: Map<string, Map<number, Float32Array | null>>
  /** Which of its four neighbours the fine grid doesn't hold (1 south, 2 north, 4 west, 8 east): where it feathers. */
  open: number
}

/** The fine squares' side, degrees: the lattice every node cuts on. */
const SQUARE = 5

/** A fine square's key from its south-west corner: a number, as it is read for every pixel drawn. */
const key = (lat0: number, lon0: number) => Math.round(lat0 + 90) * 1000 + Math.round(lon0 + 180)
const wrap = (lon: number) => ((((lon + 180) % 360) + 360) % 360) - 180

/** The two held hours round `h` and how far between them; null outside what is held. */
function bracket(hours: number[], h: number): [number, number, number] | null {
  if (!hours.length) return null
  if (h <= hours[0]) return Math.abs(h - hours[0]) < 0.5 ? [hours[0], hours[0], 0] : null
  for (let k = 1; k < hours.length; k++) {
    if (hours[k] >= h) {
      const [h0, h1] = [hours[k - 1], hours[k]]
      return [h0, h1, h1 > h0 ? (h - h0) / (h1 - h0) : 0]
    }
  }
  return null
}

/** The fields a map layer reads, so only they are fetched and decoded; every layer on levels reads their heights. */
export function fieldsRead(reads: string[]): Set<string> {
  return new Set([...reads, 'gh'])
}

/** The tiles a run needs at a time: per square, the blocks of hours round it. */
function refsAt(run: WeatherRun, h: number): WeatherTileRef[] {
  const bySquare = new Map<string, WeatherTileRef[]>()
  for (const r of run.tiles) {
    const k = `${r.overview ? 1 : 0}|${r.lat0}|${r.lon0}`
    const list = bySquare.get(k)
    if (list) list.push(r)
    else bySquare.set(k, [r])
  }
  const out: WeatherTileRef[] = []
  for (const refs of bySquare.values()) {
    // A tile names only its first and last hour; the hours between are its own (hourly on the fine grid near the
    // run, 3-hourly further on and on the world grid). So the blocks round the time are read, and the time is
    // bracketed by the steps they really hold.
    let before = -Infinity
    let after = Infinity
    for (const r of refs) {
      if (r.firstHour <= h) before = Math.max(before, r.firstHour)
      if (r.lastHour >= h) after = Math.min(after, r.lastHour)
    }
    for (const r of refs) if (r.lastHour >= before && r.firstHour <= after) out.push(r)
  }
  return out
}

/** A regional grid read over the model: a hazard grid (DAFS) or an observation (radar). */
interface Overlay {
  frame: WxFrame
  fields: Set<string>
  observed: boolean
}

/** A box of the globe, degrees: south, west, north, east. */
export type Box4 = [number, number, number, number]

/**
 * What the map reads a frame through, for a view: a regional hazard grid (GTG, IFI) is read only where it covers
 * the whole view, as where it ended beside the model's own estimate the map showed a straight line.
 */
export interface WxReader {
  value(name: string, lat: number, lon: number, altM: number): number
  /** The model a field's value at a point comes from: a regional grid's where it holds one, else this one's. */
  sourceAt(name: string, lat: number, lon: number, altM: number): string
}

const hourOf = (run: WeatherRun, timeMs: number) => (isObservation(run) ? 0 : (timeMs - run.runMs) / 3_600_000)

/** The weather of one model at one time, ready to read. */
export class WxFrame {
  readonly model: string
  readonly runMs: number
  readonly timeMs: number
  /** The forecast hour shown, from the run. */
  readonly hour: number
  private fine = new Map<number, Square>()
  private world: Square[]
  /** The world square last read, tried first: the next point read is nearly always in the same one. */
  private lastWorld: Square | undefined
  /**
   * The world squares by their lattice, when they share one (a region's radar squares, 10° or 20°), and the box
   * round them all: a point outside every square is answered without trying each (radar is some 30 per network).
   */
  private worldSide = 0
  private worldBySquare = new Map<number, Square>()
  private worldBox: [number, number, number, number] = [90, 180, -90, -180]
  /**
   * Regional hazard grids read first for the fields they carry, where they hold a value (DAFS's GTG and IFI over
   * the US): the model's own derived icing and turbulence only where they don't reach.
   */
  private overlays: Overlay[] = []
  /**
   * Fields an observation is drawn for at this time (radar near now): only what was observed, never the model's
   * forecast of it beside. Past the observation's hour, the model's forecast radar is drawn instead, as the EFBs do.
   */
  private observedOnly = new Set<string>()

  private constructor(model: string, runMs: number, timeMs: number, fine: Square[], world: Square[]) {
    this.model = model
    this.runMs = runMs
    this.timeMs = timeMs
    this.hour = (timeMs - runMs) / 3_600_000
    for (const sq of fine) this.fine.set(key(sq.a.tile.lat0, sq.a.tile.lon0), sq)
    for (const sq of fine) {
      const s0 = Math.round(sq.a.tile.lat0)
      const w0 = Math.round(sq.a.tile.lon0)
      sq.open =
        (this.fine.has(key(s0 - SQUARE, w0)) ? 0 : 1) |
        (this.fine.has(key(s0 + SQUARE, w0)) ? 0 : 2) |
        (this.fine.has(key(s0, wrap(w0 - SQUARE))) ? 0 : 4) |
        (this.fine.has(key(s0, wrap(w0 + SQUARE))) ? 0 : 8)
    }
    this.world = world
    const sides = new Set(world.map((sq) => Math.round((sq.a.tile.nlat - 1) * sq.a.tile.dlat * 1000) / 1000))
    if (sides.size === 1) {
      const side = [...sides][0]
      if (world.every((sq) => Math.abs(sq.a.tile.lat0 / side - Math.round(sq.a.tile.lat0 / side)) < 1e-6 && Math.abs(sq.a.tile.lon0 / side - Math.round(sq.a.tile.lon0 / side)) < 1e-6)) {
        this.worldSide = side
        for (const sq of world) this.worldBySquare.set(key(sq.a.tile.lat0, sq.a.tile.lon0), sq)
      }
    }
    for (const { a: { tile: t } } of world) {
      const b = this.worldBox
      b[0] = Math.min(b[0], t.lat0)
      b[1] = Math.min(b[1], t.lon0)
      b[2] = Math.max(b[2], t.lat0 + (t.nlat - 1) * t.dlat)
      b[3] = Math.max(b[3], t.lon0 + (t.nlon - 1) * t.dlon)
    }
  }

  /**
   * The frame as the map reads it over `view`: the fine grid where it is held, handing over to the world's at its
   * edge; a regional hazard grid (DAFS) only if it covers all of the view, as its values can't be blended into the
   * model's; observations wherever they are.
   */
  reader(view: Box4 | null): WxReader {
    // The fine grid hands over to the world's at its edge (`FEATHER`): on the same levels and scale, they agree.
    const fine = true
    const overlays = this.overlays.filter((o) => o.observed || (!!view && covered(o.frame.fine, view)))
    return {
      value: (name, lat, lon, altM) => this.read(name, lat, lon, altM, fine, overlays),
      sourceAt: (name, lat, lon, altM) => {
        for (const o of overlays) if (o.fields.has(name) && !Number.isNaN(o.frame.value(name, lat, lon, altM))) return o.frame.model
        return this.model
      },
    }
  }

  /** Whether anything is held to draw. */
  get empty(): boolean {
    return !this.fine.size && !this.world.length
  }

  /**
   * The frame of a model's run at a time, with the regional grids that carry any of `names` over it: their tiles
   * fetched (through the page's node) and the fields named decoded. Null when the run holds nothing at that time.
   */
  static async load(run: WeatherRun, timeMs: number, overlays: WeatherRun[], previous: WxFrame | null, names: ReadonlySet<string>): Promise<WxFrame | null> {
    // Read in order of precedence: the regional hazard grid, then each region's radar before a satellite estimate.
    overlays = overlays.filter((o) => o.fields.some((f) => f !== 'gh' && names.has(f))).sort((a, b) => precedence(a.model) - precedence(b.model))
    const [model, ...over] = await Promise.all([WxFrame.loadOne(run, timeMs, names), ...overlays.map((o) => WxFrame.loadOne(o, timeMs, names).catch(() => null))])
    // Radar and the hazard grids stand on their own: drawn while the model's run is still coming in, or past it.
    const base = model ?? (over.some((o) => o) ? new WxFrame(run.model, run.runMs, timeMs, [], []) : null)
    if (!base) return null
    over.forEach((frame, k) => {
      // A picture whose tiles didn't all come keeps the one before on screen, whole, rather than dropping out or
      // showing holes, until the next comes in whole.
      const had = frame ? null : previous?.overlays.find((o) => o.frame.model === overlays[k].model)
      const observed = isObservation(overlays[k])
      const kept = frame ? { frame, fields: new Set(overlays[k].fields.filter((f) => f !== 'gh')), observed } : had && Math.abs(timeMs - had.frame.runMs) <= OBSERVED_MS ? had : null
      if (!kept) return
      base.overlays.push(kept)
      // Radar alone is drawn only where observed; an analysis of the surface (RTMA) wins where it is, the model
      // answering elsewhere.
      if (observed) for (const f of kept.fields) if (f === 'dbz' || f === 'etop') base.observedOnly.add(f)
    })
    return base
  }

  /**
   * Fetches and decodes what a frame at `timeMs` would read, without making one: the hours either side of the one
   * shown, so stepping to them reads what is already here.
   */
  static prefetch(run: WeatherRun, timeMs: number, overlays: WeatherRun[], names: ReadonlySet<string>) {
    for (const r of [run, ...overlays.filter((o) => o.fields.some((f) => f !== 'gh' && names.has(f)))]) {
      if (isObservation(r)) continue
      for (const ref of refsAt(r, hourOf(r, timeMs))) loadTile(ref.objectId, names).catch(() => {})
    }
  }

  private static async loadOne(run: WeatherRun, timeMs: number, names: ReadonlySet<string>): Promise<WxFrame | null> {
    // An observation (radar) is one picture at its own time: shown as it is near now, not at all ahead or behind.
    const observed = isObservation(run)
    if (observed && Math.abs(timeMs - run.runMs) > OBSERVED_MS) return null
    const h = hourOf(run, timeMs)
    const refs = refsAt(run, h)
    if (!refs.length) return null
    const got = await Promise.all(refs.map((r) => loadTile(r.objectId, names).catch(() => null)))
    // An observation is one picture: all of it or none (the one before stays), never part of it.
    if (observed && got.some((t) => !t)) throw new Error(`${run.model}: ${got.filter((t) => !t).length} tiles didn't come`)
    const bySquare = new Map<string, { overview: boolean; tiles: WxTile[] }>()
    refs.forEach((r, k) => {
      const t = got[k]
      if (!t) return
      const sk = `${r.overview ? 1 : 0}|${r.lat0}|${r.lon0}`
      const sq = bySquare.get(sk)
      if (sq) sq.tiles.push(t)
      else bySquare.set(sk, { overview: r.overview, tiles: [t] })
    })
    const fine: Square[] = []
    const world: Square[] = []
    for (const { overview, tiles: ts } of bySquare.values()) {
      const hours = [...new Set(ts.flatMap((t) => t.steps))].sort((x, y) => x - y)
      const br = bracket(hours, h)
      if (!br) continue
      const at = (hour: number): At | null => {
        for (const tile of ts) {
          const step = tile.steps.indexOf(hour)
          if (step >= 0) return { tile, step }
        }
        return null
      }
      const a = at(br[0])
      const b = at(br[1])
      if (!a || !b) continue
      ;(overview ? world : fine).push({ a, b, frac: br[2], planes: new Map(), open: 0 })
    }
    if (!fine.length && !world.length) return null
    return new WxFrame(run.model, run.runMs, timeMs, fine, world)
  }

  /** Whether the fine grid holds a point. */
  hasFine(lat: number, lon: number): boolean {
    const lon1 = wrap(lon)
    return this.fine.has(key(Math.floor((lat + 90) / SQUARE) * SQUARE - 90, Math.floor((lon1 + 180) / SQUARE) * SQUARE - 180))
  }

  /**
   * A field at a point, at `altM` metres above sea level for a field on every level (a surface field ignores it);
   * NaN where nothing held has it.
   */
  value(name: string, lat: number, lon: number, altM: number): number {
    return this.read(name, lat, lon, altM, true, this.overlays)
  }

  private read(name: string, lat: number, lon: number, altM: number, useFine: boolean, overlays: Overlay[]): number {
    for (const o of overlays) {
      if (!o.fields.has(name)) continue
      const v = o.frame.value(name, lat, lon, altM)
      if (!Number.isNaN(v)) return v
    }
    if (this.observedOnly.has(name)) return NaN
    const lon1 = wrap(lon)
    if (!useFine) return this.worldValue(name, lat, lon1, altM)
    const s0 = Math.floor((lat + 90) / SQUARE) * SQUARE - 90
    const w0 = Math.floor((lon1 + 180) / SQUARE) * SQUARE - 180
    const sq = this.fine.get(key(s0, w0))
    const fine = sq ? read(sq, name, lat, lon1, altM) : NaN
    if (Number.isNaN(fine)) return this.worldValue(name, lat, lon1, altM)
    // Over the last degrees before the fine grid ends, it hands over to the world grid gradually, so the two
    // models' resolutions don't meet in a straight line.
    const open = sq!.open
    if (!open) return fine
    let d = FEATHER
    if (open & 1) d = Math.min(d, lat - s0)
    if (open & 2) d = Math.min(d, s0 + SQUARE - lat)
    if (open & 4) d = Math.min(d, lon1 - w0)
    if (open & 8) d = Math.min(d, w0 + SQUARE - lon1)
    if (d >= FEATHER) return fine
    const world = this.worldValue(name, lat, lon1, altM)
    if (Number.isNaN(world)) return fine
    const t = d / FEATHER
    const k = t * t * (3 - 2 * t)
    return world + (fine - world) * k
  }

  private worldValue(name: string, lat: number, lon: number, altM: number): number {
    const last = this.lastWorld
    let sq = last && covers(last.a.tile, lat, lon) ? last : undefined
    if (!sq) {
      const [s, w, n, e] = this.worldBox
      if (lat < s || lat > n || lon < w || lon > e) return NaN
      const side = this.worldSide
      // On the lattice, the square is named by the point; a square not held there is a gap in the region.
      sq = side ? this.worldBySquare.get(key(Math.floor(lat / side) * side, Math.floor(lon / side) * side)) : this.world.find((x) => covers(x.a.tile, lat, lon))
      if (!sq) return NaN
      this.lastWorld = sq
    }
    return sq ? read(sq, name, lat, lon, altM) : NaN
  }
}

/**
 * Degrees over which the fine grid hands over to the world grid at its edge: half a square, so the two models'
 * resolutions blend into each other instead of meeting in a line.
 */
const FEATHER = 2.5

/** Whether every fine square a view touches is held. */
function covered(fine: Map<number, unknown>, [s, w, n, e]: Box4): boolean {
  if (!fine.size) return false
  for (let lat0 = Math.floor((s + 90) / SQUARE) * SQUARE - 90; lat0 < n; lat0 += SQUARE) {
    for (let lon0 = Math.floor((w + 180) / SQUARE) * SQUARE - 180; lon0 < e; lon0 += SQUARE) {
      if (!fine.has(key(lat0, wrap(lon0)))) return false
    }
  }
  return true
}

function covers(t: WxTile, lat: number, lon: number): boolean {
  const n = t.lat0 + (t.nlat - 1) * t.dlat
  const e = t.lon0 + (t.nlon - 1) * t.dlon
  return lat >= t.lat0 && lat <= n && lon >= t.lon0 && lon <= e
}

/** A square's value at a point: smooth across the plane of the field at that height and time. */
function read(sq: Square, name: string, lat: number, lon: number, altM: number): number {
  const p = planeOf(sq, name, altM)
  return p ? smooth(sq.a.tile, p, lat, lon) : NaN
}

/** How many heights a square keeps planes at, per field, as the operator moves between them. */
const MAX_PLANES = 6

/**
 * A field over a square at one height and time, worked out once at every grid point: between the levels round the
 * height by the heights the model gives them there, and between the two hours. A picture then reads one plane per
 * pixel instead of every level at both hours. Null where the square's tiles don't carry the field.
 */
function planeOf(sq: Square, name: string, altM: number): Float32Array | null {
  let byHeight = sq.planes.get(name)
  if (!byHeight) sq.planes.set(name, (byHeight = new Map()))
  const held = byHeight.get(altM)
  if (held !== undefined) return held
  if (byHeight.size >= MAX_PLANES) byHeight.clear()
  const pa = atHeight(sq.a, name, altM)
  let plane = pa
  if (pa && sq.frac > 0 && (sq.b.tile !== sq.a.tile || sq.b.step !== sq.a.step)) {
    const pb = atHeight(sq.b, name, altM)
    if (pb && pb.length === pa.length) {
      plane = new Float32Array(pa.length)
      for (let i = 0; i < pa.length; i++) {
        const va = pa[i]
        const vb = pb[i]
        plane[i] = Number.isNaN(vb) ? va : Number.isNaN(va) ? NaN : va + (vb - va) * sq.frac
      }
    }
  }
  byHeight.set(altM, plane)
  return plane
}

/** A field at one hour of a tile, at a height at every grid point; surface fields as they are. */
function atHeight({ tile: t, step }: At, name: string, altM: number): Float32Array | null {
  const f = fieldOf(t, name)
  if (!f) return null
  const plane = t.nlat * t.nlon
  if (!f.perLevel || !t.levels.length) return f.values.subarray(step * plane, (step + 1) * plane)
  const gh = fieldOf(t, 'gh')
  if (!gh) return null
  const nlev = t.levels.length
  const out = new Float32Array(plane)
  const base = step * nlev * plane
  for (let p = 0; p < plane; p++) {
    // Levels run from the ground up, so heights rise with the index.
    let below = -1
    let hBelow = NaN
    let v = NaN
    let above = false
    for (let l = 0; l < nlev; l++) {
      const o = base + l * plane + p
      const h = gh.values[o]
      if (Number.isNaN(h)) continue
      if (h >= altM) {
        above = true
        if (below < 0) v = f.values[o]
        else {
          const a = f.values[base + below * plane + p]
          const b = f.values[o]
          v = a + (b - a) * (h > hBelow ? (altM - hBelow) / (h - hBelow) : 0)
        }
        break
      }
      below = l
      hBelow = h
    }
    // Above the top level: the top level's value.
    if (!above && below >= 0) v = f.values[base + below * plane + p]
    out[p] = v
  }
  return out
}

/** Field lookups by tile, so a frame's reads don't search the field list each time. */
const fieldIndex = new WeakMap<WxTile, Map<string, WxField>>()
function fieldOf(t: WxTile, name: string): WxField | undefined {
  let m = fieldIndex.get(t)
  if (!m) {
    m = new Map(t.fields.map((f) => [f.name, f]))
    fieldIndex.set(t, m)
  }
  return m.get(name)
}

/**
 * A plane's value at a point, by a cubic through the 4 × 4 points round it, held to the range of the four nearest,
 * so every field is drawn as a smooth surface at any zoom, whatever its spacing: read straight between its points,
 * a grid shows its cells (radar's 5 km as blocks and diamonds, a flat 100 % overcast meeting its surroundings in
 * steps). Where a point round it is missing, or at a tile's edge, straight between the four nearest.
 */
function smooth(t: WxTile, values: Float32Array, lat: number, lon: number): number {
  const fi = (lat - t.lat0) / t.dlat
  const fj = (lon - t.lon0) / t.dlon
  const i0 = Math.min(Math.max(Math.floor(fi), 0), t.nlat - 2)
  const j0 = Math.min(Math.max(Math.floor(fj), 0), t.nlon - 2)
  const di = Math.min(Math.max(fi - i0, 0), 1)
  const dj = Math.min(Math.max(fj - j0, 0), 1)
  const row0 = i0 * t.nlon + j0
  const row1 = row0 + t.nlon
  const v00 = values[row0], v01 = values[row0 + 1], v10 = values[row1], v11 = values[row1 + 1]
  const straight = (v00 * (1 - dj) + v01 * dj) * (1 - di) + (v10 * (1 - dj) + v11 * dj) * di
  if (i0 < 1 || j0 < 1 || i0 > t.nlat - 3 || j0 > t.nlon - 3 || Number.isNaN(straight)) return straight
  const c0 = cubic(dj + 1), c1 = cubic(dj), c2 = cubic(1 - dj), c3 = cubic(2 - dj)
  let v = 0
  for (let a = -1; a <= 2; a++) {
    const r = row0 + a * t.nlon
    v += (values[r - 1] * c0 + values[r] * c1 + values[r + 1] * c2 + values[r + 2] * c3) * cubic(Math.abs(di - a))
  }
  if (Number.isNaN(v)) return straight
  return Math.min(Math.max(v, Math.min(v00, v01, v10, v11)), Math.max(v00, v01, v10, v11))
}

/** Catmull-Rom's weight at a distance (0–2) from the point. */
function cubic(x: number): number {
  return x < 1 ? 1.5 * x * x * x - 2.5 * x * x + 1 : -0.5 * x * x * x + 2.5 * x * x - 4 * x + 2
}

/** How long an observation is shown either side of its time, ms. */
export const OBSERVED_MS = 60 * 60_000

/** Whether a run is one observed picture (radar) rather than a forecast: its only hour is its own. */
export const isObservation = (r: WeatherRun) => r.tiles.length > 0 && r.tiles.every((t) => t.firstHour === 0 && t.lastHour === 0) && !r.fields.includes('u')

/** Which overlay is read first where several hold a value: a radar network before the satellite estimate. */
const PRECEDENCE = ['DAFS', 'RTMA', 'HRRR', 'MRMS-ET', 'MRMS', 'OPERA', 'H SAF']
const precedence = (model: string) => {
  const k = PRECEDENCE.indexOf(model)
  return k < 0 ? PRECEDENCE.length : k
}

/**
 * Whether a run is a model's (wind and the rest, aloft) rather than a regional grid read over one: a hazard grid
 * (DAFS), an observation (radar, echo tops), or a model of the surface only (HRRR, RTMA: no levels), which wins over
 * the global models at the surface where it covers (WEATHER_PLAN.md step 4).
 */
const isModel = (r: WeatherRun) => (r.fields.includes('u') || r.fields.includes('u10')) && r.levels.length > 0

/** The latest held run of each model, from the grid sources. */
export function runsOf(sources: { weather?: WeatherRun }[]): WeatherRun[] {
  return latestRuns(sources).filter(isModel)
}

/** The latest held run of each regional hazard grid, read over the model where it holds a value. */
export function hazardRunsOf(sources: { weather?: WeatherRun }[]): WeatherRun[] {
  return latestRuns(sources).filter((r) => !isModel(r))
}

function latestRuns(sources: { weather?: WeatherRun }[]): WeatherRun[] {
  const out = new Map<string, WeatherRun>()
  for (const s of sources) {
    const w = s.weather
    if (!w || !w.tiles.length) continue
    const had = out.get(w.model)
    if (!had || had.runMs < w.runMs) out.set(w.model, w)
  }
  return [...out.values()]
}

/**
 * The time span a run holds, ms: from its first held hour to its last, over the whole map. Where the run has a
 * world grid, that is its span: hours only some squares hold beyond it (the squares round the assets, fetched ahead
 * of the world's) would be drawn alone, as rectangles with nothing round them.
 */
export function spanOf(run: WeatherRun): [number, number] | null {
  const world = run.tiles.filter((t) => t.overview)
  const tiles = world.length ? world : run.tiles
  if (!tiles.length) return null
  const first = Math.min(...tiles.map((t) => t.firstHour))
  const last = Math.max(...tiles.map((t) => t.lastHour))
  return [run.runMs + first * 3_600_000, run.runMs + last * 3_600_000]
}
