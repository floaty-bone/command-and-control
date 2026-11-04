import { decodeWxTile, type WxTile } from '../../lib/wxTile'
import { objectUrl } from '../../lib/useNodePicture'
import type { WeatherRun, WeatherTileRef } from '../../data/sources'

/**
 * The weather a page draws (WEATHER_PLAN.md step 2): the tiles its node holds or fetches from a peer, read as
 * `c2-wx` reads them on the node. A value anywhere is bilinear between grid points, linear in height between
 * pressure levels by each level's geopotential height there, and linear in time between the two forecast hours
 * round the time shown. The fine grid (0.25°, over the assets' reach and what operators look at) is read first;
 * the world grid (1°) everywhere else.
 */

/** Decoded tiles by object id, the newest last; a tile is the same bytes wherever it came from. */
const tiles = new Map<string, Promise<WxTile>>()
const MAX_TILES = 160

export function loadTile(id: string): Promise<WxTile> {
  const held = tiles.get(id)
  if (held) {
    tiles.delete(id)
    tiles.set(id, held)
    return held
  }
  const p = fetch(objectUrl(id))
    .then((r) => {
      if (!r.ok) throw new Error(`tile ${id}: ${r.status}`)
      return r.arrayBuffer()
    })
    .then((b) => decodeWxTile(new Uint8Array(b)))
  p.catch(() => tiles.delete(id))
  tiles.set(id, p)
  while (tiles.size > MAX_TILES) tiles.delete(tiles.keys().next().value as string)
  return p
}

/** What a value is read from at one forecast hour: a tile and the hour's place in it. */
interface At {
  tile: WxTile
  step: number
}

/** One grid (fine or world) at the time shown: the tiles at the two hours round it. */
interface Layer {
  a: At[]
  b: At[]
  frac: number
}

/** The fine squares' side, degrees: the lattice every node cuts on. */
const SQUARE = 5

const key = (lat0: number, lon0: number) => `${Math.round(lat0)},${Math.round(lon0)}`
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

/** The weather of one model at one time, ready to read. */
export class WxFrame {
  readonly model: string
  readonly runMs: number
  readonly timeMs: number
  /** The forecast hour shown, from the run. */
  readonly hour: number
  private fine: Layer | null
  private world: Layer | null
  private fineBySquare = new Map<string, [At | undefined, At | undefined]>()
  /** The box the fine grid covers at this time, degrees: south, west, north, east; null without one. */
  readonly fineBox: [number, number, number, number] | null
  /**
   * Regional hazard grids read first for the fields they carry, where they hold a value (DAFS's GTG and IFI over
   * the US): the model's own derived icing and turbulence only where they don't reach.
   */
  private overlays: { frame: WxFrame; fields: Set<string> }[] = []

  private constructor(model: string, runMs: number, timeMs: number, fine: Layer | null, world: Layer | null) {
    this.model = model
    this.runMs = runMs
    this.timeMs = timeMs
    this.hour = (timeMs - runMs) / 3_600_000
    this.fine = fine
    this.world = world
    let box: [number, number, number, number] | null = null
    if (fine) {
      for (const at of fine.a) {
        const t = at.tile
        const k = key(t.lat0, t.lon0)
        this.fineBySquare.set(k, [at, this.fineBySquare.get(k)?.[1]])
        const n = t.lat0 + (t.nlat - 1) * t.dlat
        const e = t.lon0 + (t.nlon - 1) * t.dlon
        box = box ? [Math.min(box[0], t.lat0), Math.min(box[1], t.lon0), Math.max(box[2], n), Math.max(box[3], e)] : [t.lat0, t.lon0, n, e]
      }
      for (const at of fine.b) {
        const k = key(at.tile.lat0, at.tile.lon0)
        const had = this.fineBySquare.get(k)
        if (had) had[1] = at
      }
    }
    this.fineBox = box
  }

  /** The model a field's value at a point comes from: a regional grid's where it holds one, else this one's. */
  sourceAt(name: string, lat: number, lon: number, altM: number): string {
    for (const o of this.overlays) if (o.fields.has(name) && !Number.isNaN(o.frame.value(name, lat, lon, altM))) return o.frame.model
    return this.model
  }

  /** Whether anything is held to draw. */
  get empty(): boolean {
    return !this.fine && !this.world
  }

  /**
   * The frame of a model's run at a time: its tiles fetched (through the page's node) and decoded. Null when the
   * run holds nothing at that time.
   */
  static async load(run: WeatherRun, timeMs: number, overlays: WeatherRun[] = []): Promise<WxFrame | null> {
    // Read in order of precedence: the regional hazard grid, then each region's radar before a satellite estimate.
    overlays = [...overlays].sort((a, b) => precedence(a.model) - precedence(b.model))
    const [base, ...over] = await Promise.all([WxFrame.loadOne(run, timeMs), ...overlays.map((o) => WxFrame.loadOne(o, timeMs).catch(() => null))])
    if (!base) return null
    over.forEach((frame, k) => {
      if (frame) base.overlays.push({ frame, fields: new Set(overlays[k].fields.filter((f) => f !== 'gh')) })
    })
    // The fine pictures cover the regional grids too, so their detail is drawn.
    for (const { frame } of base.overlays) {
      const b = frame.fineBox
      if (!b) continue
      const a = base.fineBox
      ;(base as { fineBox: [number, number, number, number] | null }).fineBox = a
        ? [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]
        : b
    }
    return base
  }

  private static async loadOne(run: WeatherRun, timeMs: number): Promise<WxFrame | null> {
    // An observation (radar) is one picture at its own time: shown as it is near now, not at all ahead or behind.
    const observed = isObservation(run)
    if (observed && Math.abs(timeMs - run.runMs) > OBSERVED_MS) return null
    const h = observed ? 0 : (timeMs - run.runMs) / 3_600_000
    const layer = async (refs: WeatherTileRef[], like?: Layer | null): Promise<Layer | null> => {
      // A tile names only its first and last hour; the hours between are its own (hourly on the fine grid near the
      // run, 3-hourly further on and on the world grid). So the blocks round the time are read, and the time is
      // bracketed by the steps they really hold.
      const before = Math.max(-Infinity, ...refs.filter((r) => r.firstHour <= h).map((r) => r.firstHour))
      const after = Math.min(Infinity, ...refs.filter((r) => r.lastHour >= h).map((r) => r.lastHour))
      const near = refs.filter((r) => r.lastHour >= before && r.firstHour <= after)
      if (!near.length) return null
      const got = (await Promise.all(near.map((r) => loadTile(r.objectId).catch(() => null)))).filter((x): x is WxTile => !!x)
      const hours = [...new Set(got.flatMap((tile) => tile.steps))].sort((x, y) => x - y)
      // Drawn beside the world grid, the fine one is read between the same two hours: the world's are 3-hourly,
      // the fine grid's hourly near the run, and blended between different hours the two would disagree along the
      // fine grid's edge. (A planner on the node reads every hour; this is only how the map draws it.)
      const same: [number, number, number] | null = like ? [like.a[0].tile.steps[like.a[0].step], like.b[0].tile.steps[like.b[0].step], like.frac] : null
      const br = same && hours.includes(same[0]) && hours.includes(same[1]) ? same : bracket(hours, h)
      if (!br) return null
      const [h0, h1, frac] = br
      const at = (hour: number): At[] =>
        got.flatMap((tile) => {
          const step = tile.steps.indexOf(hour)
          return step >= 0 ? [{ tile, step }] : []
        })
      const a = at(h0)
      if (!a.length) return null
      const b = h1 === h0 ? a : at(h1)
      return { a, b: b.length ? b : a, frac: b.length ? frac : 0 }
    }
    const world = await layer(run.tiles.filter((t) => t.overview))
    const fine = await layer(run.tiles.filter((t) => !t.overview), world)
    if (!fine && !world) return null
    return new WxFrame(run.model, run.runMs, timeMs, fine, world)
  }

  /** Whether the fine grid holds a point. */
  hasFine(lat: number, lon: number): boolean {
    const lon1 = wrap(lon)
    return this.fineBySquare.has(key(Math.floor((lat + 90) / SQUARE) * SQUARE - 90, Math.floor((lon1 + 180) / SQUARE) * SQUARE - 180))
  }

  /**
   * A field at a point, at `altM` metres above sea level for a field on every level (a surface field ignores it);
   * NaN where nothing held has it.
   */
  value(name: string, lat: number, lon: number, altM: number): number {
    for (const o of this.overlays) {
      if (!o.fields.has(name)) continue
      const v = o.frame.value(name, lat, lon, altM)
      if (!Number.isNaN(v)) return v
    }
    const lon1 = wrap(lon)
    const s0 = Math.floor((lat + 90) / SQUARE) * SQUARE - 90
    const w0 = Math.floor((lon1 + 180) / SQUARE) * SQUARE - 180
    const sq = this.fineBySquare.get(key(s0, w0))
    const fine = sq && this.fine ? blend(sq[0], sq[1], this.fine.frac, name, lat, lon1, altM) : NaN
    if (Number.isNaN(fine)) return this.worldValue(name, lat, lon1, altM)
    // Over the last degree before the fine grid ends, it hands over to the world grid gradually, so the two
    // models' resolutions don't meet in a straight line.
    let d = FEATHER
    if (!this.fineBySquare.has(key(s0 - SQUARE, w0))) d = Math.min(d, lat - s0)
    if (!this.fineBySquare.has(key(s0 + SQUARE, w0))) d = Math.min(d, s0 + SQUARE - lat)
    if (!this.fineBySquare.has(key(s0, wrap(w0 - SQUARE)))) d = Math.min(d, lon1 - w0)
    if (!this.fineBySquare.has(key(s0, wrap(w0 + SQUARE)))) d = Math.min(d, w0 + SQUARE - lon1)
    if (d >= FEATHER) return fine
    const world = this.worldValue(name, lat, lon1, altM)
    if (Number.isNaN(world)) return fine
    const t = d / FEATHER
    const k = t * t * (3 - 2 * t)
    return world + (fine - world) * k
  }

  private worldValue(name: string, lat: number, lon: number, altM: number): number {
    const w = this.world
    if (!w) return NaN
    const a = w.a.find((x) => covers(x.tile, lat, lon))
    const b = w.b.find((x) => covers(x.tile, lat, lon))
    return blend(a, b, w.frac, name, lat, lon, altM)
  }
}

/** Degrees over which the fine grid hands over to the world grid at its edge. */
const FEATHER = 1

function covers(t: WxTile, lat: number, lon: number): boolean {
  const n = t.lat0 + (t.nlat - 1) * t.dlat
  const e = t.lon0 + (t.nlon - 1) * t.dlon
  return lat >= t.lat0 && lat <= n && lon >= t.lon0 && lon <= e
}

function blend(a: At | undefined, b: At | undefined, frac: number, name: string, lat: number, lon: number, altM: number): number {
  if (!a) return NaN
  const va = atStep(a, name, lat, lon, altM)
  if (frac === 0 || !b) return va
  const vb = atStep(b, name, lat, lon, altM)
  return Number.isNaN(vb) ? va : va + (vb - va) * frac
}

/** Field lookups by tile, so a frame's thousands of reads don't search the field list each time. */
const fieldIndex = new WeakMap<WxTile, Map<string, number>>()
function fieldOf(t: WxTile, name: string) {
  let m = fieldIndex.get(t)
  if (!m) {
    m = new Map(t.fields.map((f, k) => [f.name, k]))
    fieldIndex.set(t, m)
  }
  const k = m.get(name)
  return k === undefined ? undefined : t.fields[k]
}

function bilinear(t: WxTile, values: Float32Array, perLevel: boolean, step: number, level: number, lat: number, lon: number): number {
  const fi = (lat - t.lat0) / t.dlat
  const fj = (lon - t.lon0) / t.dlon
  const i0 = Math.min(Math.max(Math.floor(fi), 0), t.nlat - 2)
  const j0 = Math.min(Math.max(Math.floor(fj), 0), t.nlon - 2)
  const di = Math.min(Math.max(fi - i0, 0), 1)
  const dj = Math.min(Math.max(fj - j0, 0), 1)
  const nlev = perLevel ? t.levels.length : 1
  const base = (step * nlev + (perLevel ? level : 0)) * t.nlat
  const row0 = (base + i0) * t.nlon + j0
  const row1 = row0 + t.nlon
  const v00 = values[row0], v01 = values[row0 + 1], v10 = values[row1], v11 = values[row1 + 1]
  return (v00 * (1 - dj) + v01 * dj) * (1 - di) + (v10 * (1 - dj) + v11 * dj) * di
}

function atStep({ tile: t, step }: At, name: string, lat: number, lon: number, altM: number): number {
  const f = fieldOf(t, name)
  if (!f) return NaN
  if (!f.perLevel || !t.levels.length) return bilinear(t, f.values, false, step, 0, lat, lon)
  const gh = fieldOf(t, 'gh')
  if (!gh) return NaN
  // Levels run from the ground up, so heights rise with the index.
  let below = -1
  let hBelow = NaN
  for (let l = 0; l < t.levels.length; l++) {
    const h = bilinear(t, gh.values, true, step, l, lat, lon)
    if (Number.isNaN(h)) continue
    if (h >= altM) {
      if (below < 0) return bilinear(t, f.values, true, step, l, lat, lon)
      const a = bilinear(t, f.values, true, step, below, lat, lon)
      const b = bilinear(t, f.values, true, step, l, lat, lon)
      return a + (b - a) * (h > hBelow ? (altM - hBelow) / (h - hBelow) : 0)
    }
    below = l
    hBelow = h
  }
  return below < 0 ? NaN : bilinear(t, f.values, true, step, below, lat, lon)
}

/** How long an observation is shown either side of its time, ms. */
const OBSERVED_MS = 60 * 60_000

/** Whether a run is one observed picture (radar) rather than a forecast: its only hour is its own. */
export const isObservation = (r: WeatherRun) => r.tiles.length > 0 && r.tiles.every((t) => t.firstHour === 0 && t.lastHour === 0) && !r.fields.includes('u')

/** Which overlay is read first where several hold a value: a radar network before the satellite estimate. */
const PRECEDENCE = ['DAFS', 'MRMS', 'OPERA', 'H SAF']
const precedence = (model: string) => {
  const k = PRECEDENCE.indexOf(model)
  return k < 0 ? PRECEDENCE.length : k
}

/** Whether a run is a model's (wind and the rest) rather than a regional hazard grid's (DAFS: icing, turbulence). */
const isModel = (r: WeatherRun) => r.fields.includes('u') || r.fields.includes('u10')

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

/** The time span a run holds, ms: from its first held hour to its last. */
export function spanOf(run: WeatherRun): [number, number] | null {
  if (!run.tiles.length) return null
  const first = Math.min(...run.tiles.map((t) => t.firstHour))
  const last = Math.max(...run.tiles.map((t) => t.lastHour))
  return [run.runMs + first * 3_600_000, run.runMs + last * 3_600_000]
}
