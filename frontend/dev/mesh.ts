// The planner's mesh on the globe, for development only (not part of the app's build): what `cargo run -p c2-route
// --release --example mesh_view` writes, or a plan the node kept, in the corridor's frame (s along A→B, d across it,
// metres), drawn where it is on the Earth (`globe.ts`).
//
// A long corridor holds tens of millions of states (5,700 km across the Atlantic: 780,000 points × 24 levels), far
// more than a screen can show. The corridor is cut into stretches along s, and each stretch is drawn at the detail
// its distance from the eye allows: every state close up, a coarser lattice of the mesh's own points further out
// (every 2 km, 4 km, 8 km…, so what is drawn is always real points), a few a pixel at most. A stretch is built when
// first wanted at a detail and kept; building is spread over frames so the camera never waits on it.

import { BoundingSphere, Cartesian3 } from 'cesium'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import { Batch, batchOf, Globe, rgb, solid, type Item, type Rgb } from './globe'

interface MeshFile {
  /** The frame's ends, lat and lon (newer files): s and d are along and across their great circle. */
  frame?: { a: [number, number]; b: [number, number] }
  /** A synthetic scene's title, or the order the node planned: its asset, ends, departure and forecast. */
  meta: {
    title?: string
    asset?: string
    from?: [number, number, number]
    to?: [number, number]
    depart_ms?: number
    planned_ms?: number
    preset?: string
    forecast?: string
    model?: string
  }
  spec: { lateral: number; fine: number; fine_radius: number; width: number; band_step: number }
  length: number
  ceiling: number
  floor_level: boolean
  levels: number[]
  /** s, d, spacing, floor (m MSL or null), one letter a level: o open, t terrain, z zone or hazard, c ceiling */
  nodes: [number, number, number, number | null, string][]
  /** pairs of node indices, flat */
  joins: number[]
  outlines: { name: string; pts: [number, number][] }[]
  /** the search's states in order: s, d, alt, then (newer files) mesh point, level (-1 the floor), seconds since
   * departure, airspeed of the join to it (0 a level change), fuel or charge left, cost so far, seconds exposed */
  route: RawState[]
  /** How far the search got, found or not (newer files): labels expanded at each point, the way to the label that
   * got closest to B (s, d, alt), its distance left along the mesh, and the plan's report in lines. */
  progress?: { expanded_at: number[]; closest: [number, number, number][]; closest_m: number | null; report: string[] }
  /** described points: s, d, alt, why */
  points: [number, number, number, string][]
  result: {
    fuel: number | null
    time_s: number | null
    proven: boolean
    why_none: string
    expanded: number
    labels: number
    search_ms: number
    heuristic_ms: number
    compile_ms: number
    mesh_ms: number
    tries?: number
  }
}

type RawState = [number, number, number, number?, number?, number?, number?, number?, number?, number?]

const C = {
  fine: rgb('#d6d6da'),
  mid: rgb('#9b9ba1'),
  coarse: rgb('#68686e'),
  terrain: rgb('#a0784e'),
  zone: rgb('#c4524a'),
  floor: rgb('#7a6650'),
  join: rgb('#6e6e74'),
  route: rgb('#0a84ff'),
  raw: rgb('#d9a441'),
  effort: rgb('#4ec9b0'),
  closest: rgb('#e05ad0'),
  axis: rgb('#5a5a60'),
}

/** A state's letter as a byte. */
const OPEN = 'o'.charCodeAt(0)
const TERRAIN = 't'.charCodeAt(0)
const CEILING = 'c'.charCodeAt(0)
/** The fewest pixels between drawn points of a lattice before a coarser one is drawn instead. */
const MIN_PX = 3
/** How long building stretches may hold up a frame, ms: longer just after the settings change, when nothing is drawn. */
const BUILD_MS = 12
const BUILD_MS_FIRST = 80
/** The most points kept built, drawn or not, before the least recently drawn are freed. */
const CACHE_POINTS = 12_000_000
/** The coarsest lattice: lateral spacing × 2^(rank − 1). */
const MAX_RANK = 12

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T
const input = (id: string) => $<HTMLInputElement>(id)
const fmtM = (m: number) => `${Math.round(m).toLocaleString('en-GB')} m`

// ---------------------------------------------------------------------------------------------------------------
// The mesh, as arrays

interface Stretch {
  nodes: Int32Array
  joins: Int32Array | null
  /** Its ground points' sphere; `sphere` adds the height of the ceiling, exaggerated. */
  ground: BoundingSphere
  sphere: BoundingSphere
  /** The coarsest lattice any of its points is on. */
  maxRank: number
}

interface Mesh {
  file: MeshFile
  n: number
  L: number
  s: Float64Array
  d: Float64Array
  spacing: Float32Array
  /** m MSL, NaN where none */
  floor: Float32Array
  /** each point's levels' letters, n × L */
  st: Uint8Array
  /** 0 only at full detail; r ≥ 1 on the lattice every lateral × 2^(r − 1) */
  rank: Uint8Array
  base: Float64Array
  up: Float32Array
  joins: Int32Array
  joinCount: number
  stretches: Stretch[]
  stretchOf: Int32Array
  maxRank: number
  all: BoundingSphere
}

function prepare(f: MeshFile, g: Globe): Mesh {
  const n = f.nodes.length
  const L = f.levels.length
  const s = new Float64Array(n)
  const d = new Float64Array(n)
  const spacing = new Float32Array(n)
  const floor = new Float32Array(n)
  const st = new Uint8Array(n * L)
  const rank = new Uint8Array(n)
  const base = new Float64Array(n * 3)
  const up = new Float32Array(n * 3)
  const lat = f.spec.lateral
  const on = (x: number, step: number) => Math.abs(x / step - Math.round(x / step)) < 1e-3
  let maxRank = 0
  for (let i = 0; i < n; i++) {
    const [si, di, sp, fl, letters] = f.nodes[i]
    s[i] = si
    d[i] = di
    spacing[i] = sp
    floor[i] = fl === null ? NaN : fl
    for (let l = 0; l < L; l++) st[i * L + l] = letters.charCodeAt(l)
    let r = 0
    while (r < MAX_RANK && on(si, lat * 2 ** r) && on(di, lat * 2 ** r)) r++
    rank[i] = r
    if (r > maxRank) maxRank = r
    g.frame!.place(si, di, base, up, i)
  }
  // Stretches along s, about 120 of them, none shorter than 20 km.
  let smin = Infinity
  let smax = -Infinity
  for (let i = 0; i < n; i++) {
    smin = Math.min(smin, s[i])
    smax = Math.max(smax, s[i])
  }
  const len = Math.max(20_000, (smax - smin) / 120)
  const count = Math.max(1, Math.floor((smax - smin) / len) + 1)
  const stretchOf = new Int32Array(n)
  const sizes = new Int32Array(count)
  for (let i = 0; i < n; i++) sizes[(stretchOf[i] = Math.min(count - 1, Math.floor((s[i] - smin) / len)))]++
  const lists = [...sizes].map((k) => new Int32Array(k))
  const fill = new Int32Array(count)
  for (let i = 0; i < n; i++) lists[stretchOf[i]][fill[stretchOf[i]]++] = i
  const stretches: Stretch[] = []
  for (const nodes of lists) {
    if (!nodes.length) continue
    const pts = new Float64Array(nodes.length * 3)
    let mr = 0
    nodes.forEach((i, k) => {
      pts.set(base.subarray(i * 3, i * 3 + 3), k * 3)
      mr = Math.max(mr, rank[i])
    })
    const ground = BoundingSphere.fromVertices(pts as unknown as number[])
    stretches.push({ nodes, joins: null, ground, sphere: BoundingSphere.clone(ground), maxRank: mr })
  }
  // Stretch numbers after dropping empty ones.
  const renumber = new Int32Array(count).fill(-1)
  let k = 0
  lists.forEach((l, c) => {
    if (l.length) renumber[c] = k++
  })
  for (let i = 0; i < n; i++) stretchOf[i] = renumber[stretchOf[i]]
  const joins = Int32Array.from(f.joins)
  const m: Mesh = {
    file: f,
    n,
    L,
    s,
    d,
    spacing,
    floor,
    st,
    rank,
    base,
    up,
    joins,
    joinCount: joins.length / 2,
    stretches,
    stretchOf,
    maxRank,
    all: BoundingSphere.fromBoundingSpheres(stretches.map((x) => x.ground)),
  }
  // The file's big arrays are kept as typed arrays now.
  f.nodes = []
  f.joins = []
  return m
}

/** Hands each stretch the joins that start in it, once, the first time joins are drawn. */
function joinsByStretch(m: Mesh) {
  if (m.stretches[0].joins) return
  const counts = new Int32Array(m.stretches.length)
  for (let k = 0; k < m.joins.length; k += 2) counts[m.stretchOf[m.joins[k]]]++
  const lists = [...counts].map((c) => new Int32Array(c * 2))
  const fill = new Int32Array(m.stretches.length)
  for (let k = 0; k < m.joins.length; k += 2) {
    const c = m.stretchOf[m.joins[k]]
    lists[c][fill[c]++] = m.joins[k]
    lists[c][fill[c]++] = m.joins[k + 1]
  }
  m.stretches.forEach((x, c) => (x.joins = lists[c]))
}

// ---------------------------------------------------------------------------------------------------------------
// What the controls ask for

interface Settings {
  lo: number
  hi: number
  ex: number
  one: boolean
  cutD: number | null
  cutS: number | null
  half: number
  showOpen: boolean
  showClosed: boolean
  showFloor: boolean
  showEffort: boolean
}

function settings(m: Mesh): Settings {
  const lo = Number(input('lo').value)
  return {
    lo,
    hi: input('one').checked ? lo : Math.max(lo, Number(input('hi').value)),
    ex: Number(input('ex').value),
    one: input('one').checked,
    cutD: input('cutD').checked ? (Number(input('d').value) * m.file.spec.width) / 2 : null,
    cutS: input('cutS').checked ? Number(input('s').value) * m.file.length : null,
    half: Number(input('thick').value) / 2,
    showOpen: input('showOpen').checked,
    showClosed: input('showClosed').checked,
    showFloor: input('showFloor').checked,
    showEffort: input('showEffort').checked && !!m.file.progress,
  }
}

/** The metres between drawn points at a detail: 0 is every point. */
const spacingAt = (m: Mesh, detail: number) => (detail === 0 ? m.file.spec.fine : m.file.spec.lateral * 2 ** (detail - 1))

/** For picking a state: the mesh point and level of each one drawn, by its batch. */
const refs = new WeakMap<Batch, { node: Int32Array; level: Uint8Array }>()

/** A stretch drawn at a detail: its states, floor, search effort and (every point, one level) joins. */
function buildStretch(m: Mesh, x: Stretch, detail: number, o: Settings): Batch | null {
  const { L, s, d, st, rank, base, up, spacing, floor } = m
  const levels = m.file.levels
  const fine = m.file.spec.fine
  const c = x.ground.center
  const inSlice = (i: number) => (o.cutD === null || Math.abs(d[i] - o.cutD) <= o.half) && (o.cutS === null || Math.abs(s[i] - o.cutS) <= o.half)
  const nodes = x.nodes
  const most = nodes.length * (o.hi - o.lo + 1)
  const pos = new Float32Array(most * 3)
  const col = new Uint8Array(most * 4)
  const refN = new Int32Array(most)
  const refL = new Uint8Array(most)
  const at = (out: Float32Array, k: number, i: number, h: number) => {
    out[k * 3] = base[i * 3] + up[i * 3] * h - c.x
    out[k * 3 + 1] = base[i * 3 + 1] + up[i * 3 + 1] * h - c.y
    out[k * 3 + 2] = base[i * 3 + 2] + up[i * 3 + 2] * h - c.z
  }
  const paint = (out: Uint8Array, k: number, rgbv: Rgb, a = 255) => {
    out[k * 4] = rgbv[0]
    out[k * 4 + 1] = rgbv[1]
    out[k * 4 + 2] = rgbv[2]
    out[k * 4 + 3] = a
  }
  let k = 0
  let floors = 0
  let efforts = 0
  const expanded = o.showEffort ? m.file.progress!.expanded_at : null
  for (const i of nodes) {
    if (rank[i] < detail || !inSlice(i)) continue
    if (o.showFloor && !Number.isNaN(floor[i])) floors++
    if (expanded?.[i]) efforts++
    for (let l = o.lo; l <= o.hi; l++) {
      const v = st[i * L + l]
      if (v === CEILING) continue
      const open = v === OPEN
      if (open ? !o.showOpen : !o.showClosed) continue
      at(pos, k, i, levels[l] * o.ex)
      paint(col, k, open ? (spacing[i] <= fine ? C.fine : spacing[i] <= 2 * fine ? C.mid : C.coarse) : v === TERRAIN ? C.terrain : C.zone)
      refN[k] = i
      refL[k] = l
      k++
    }
  }
  const items: Item[] = [{ pos: pos.slice(0, k * 3), col: col.slice(0, k * 4), lines: false, size: detail === 0 ? 3 : 2, pickable: true }]
  if (floors) {
    const fp = new Float32Array(floors * 3)
    const fc = new Uint8Array(floors * 4)
    let f = 0
    for (const i of nodes) {
      if (rank[i] < detail || !inSlice(i) || Number.isNaN(floor[i])) continue
      at(fp, f, i, floor[i] * o.ex)
      paint(fc, f++, C.floor)
    }
    items.push({ pos: fp, col: fc, lines: false, size: 2, pickable: false })
  }
  if (efforts && expanded) {
    let top = 1
    for (const v of expanded) if (v > top) top = v
    const ep = new Float32Array(efforts * 3)
    const ec = new Uint8Array(efforts * 4)
    let e = 0
    for (const i of nodes) {
      if (rank[i] < detail || !inSlice(i) || !expanded[i]) continue
      const b = 0.25 + 0.75 * (Math.log(1 + expanded[i]) / Math.log(1 + top))
      at(ep, e, i, 0)
      paint(ec, e++, [C.effort[0] * b, C.effort[1] * b, C.effort[2] * b])
    }
    items.push({ pos: ep, col: ec, lines: false, size: 3, pickable: false })
  }
  if (o.one && detail === 0) {
    joinsByStretch(m)
    const j = x.joins!
    const h = levels[o.lo] * o.ex
    const jp = new Float32Array(j.length * 3)
    let q = 0
    for (let t = 0; t < j.length; t += 2) {
      const a = j[t]
      const b = j[t + 1]
      if (st[a * L + o.lo] !== OPEN || st[b * L + o.lo] !== OPEN || (!inSlice(a) && !inSlice(b))) continue
      at(jp, q++, a, h)
      at(jp, q++, b, h)
    }
    if (q) items.push({ pos: jp.slice(0, q * 3), col: solid(q, C.join, 0.7), lines: true, size: 1, pickable: false })
  }
  if (!items.some((it) => it.pos.length)) return null
  const batch = new Batch(c, items)
  refs.set(batch, { node: refN.slice(0, k), level: refL.slice(0, k) })
  return batch
}

// ---------------------------------------------------------------------------------------------------------------
// Choosing what to draw, each frame

let globe: Globe | null = null
let mesh: Mesh | null = null
let opts: Settings | null = null
/** Stretches built, by "stretch:detail", with the frame each was last drawn in. */
const built = new Map<string, { batch: Batch | null; used: number }>()
let builtPoints = 0
let frameNo = 0
let fresh = true
/** What is drawn whatever the camera: the route, the search, zones, the corridor's line and edges, slices. */
let statics: Batch[] = []
let routeBatch: Batch | null = null
let rawBatch: Batch | null = null
let lastStatus = ''

function forget() {
  for (const v of built.values()) v.batch?.destroy()
  built.clear()
  builtPoints = 0
  fresh = true
}

function draw(fs: Parameters<NonNullable<Globe['onDraw']>>[0]): Batch[] {
  const m = mesh
  const o = opts
  const g = globe!
  if (!m || !o) return statics
  frameNo++
  const eye = g.viewer.camera.positionWC
  const shown: Batch[] = []
  const wanted: { c: number; detail: number; dist: number }[] = []
  let states = 0
  let full = 0
  let visible = 0
  m.stretches.forEach((x, c) => {
    if (!g.visible(fs, x.sphere)) return
    visible++
    const dist = Math.max(1, Cartesian3.distance(eye, x.sphere.center) - x.sphere.radius)
    const mpp = g.metresPerPixel(dist)
    let detail = 0
    while (detail < x.maxRank && spacingAt(m, detail) / mpp < MIN_PX) detail++
    const have = built.get(`${c}:${detail}`)
    if (have) {
      have.used = frameNo
      if (have.batch) shown.push(have.batch)
      states += have.batch ? have.batch.items[0].pos.length / 3 : 0
      if (detail === 0) full++
      return
    }
    wanted.push({ c, detail, dist })
    // Until it is built, the nearest detail already built stands in.
    for (let k = 1; k <= MAX_RANK; k++) {
      const near = built.get(`${c}:${detail + k}`) ?? built.get(`${c}:${detail - k}`)
      if (near) {
        near.used = frameNo
        if (near.batch) shown.push(near.batch)
        break
      }
    }
  })
  // Build the nearest wanted first, for as long as the frame can spare.
  wanted.sort((a, b) => a.dist - b.dist)
  const until = performance.now() + (fresh ? BUILD_MS_FIRST : BUILD_MS)
  let left = wanted.length
  for (const w of wanted) {
    if (performance.now() > until) break
    const batch = buildStretch(m, m.stretches[w.c], w.detail, o)
    built.set(`${w.c}:${w.detail}`, { batch, used: frameNo })
    builtPoints += batch?.size ?? 0
    if (batch) shown.push(batch)
    states += batch ? batch.items[0].pos.length / 3 : 0
    if (w.detail === 0) full++
    left--
  }
  fresh = false
  if (left) setTimeout(() => g.redraw(), 0)
  // Free the least recently drawn past the budget.
  if (builtPoints > CACHE_POINTS) {
    const old = [...built.entries()].filter(([, v]) => v.used < frameNo).sort((a, b) => a[1].used - b[1].used)
    for (const [key, v] of old) {
      if (builtPoints <= CACHE_POINTS * 0.75) break
      v.batch?.destroy()
      builtPoints -= v.batch?.size ?? 0
      built.delete(key)
    }
  }
  const text =
    `${states.toLocaleString('en-GB')} states shown of ${(m.n * m.L).toLocaleString('en-GB')}` +
    (visible ? ` · every point in ${full} of ${visible} stretches in view` : '') +
    (left ? ` · building ${left}` : '')
  if (text !== lastStatus) {
    lastStatus = text
    $('status').textContent = text
  }
  return [...statics, ...shown]
}

// ---------------------------------------------------------------------------------------------------------------
// The lines and marked points, drawn whatever the camera

function buildStatics(m: Mesh, o: Settings) {
  for (const b of statics) b.destroy()
  statics = []
  routeBatch = null
  rawBatch = null
  const g = globe!
  const f = m.file
  const y = (alt: number) => alt * o.ex
  const halfW = f.spec.width / 2
  const lines = (flat: number[], c: Rgb, alpha = 1) => {
    if (!flat.length) return
    const world = g.lineWorld(flat)
    const b = batchOf([{ world, col: solid(world.length / 3, c, alpha), lines: true, size: 1 }])
    if (b) statics.push(b)
  }

  // Zones: the outline at the ground and the ceiling, joined every 30°
  if (input('showZones').checked) {
    const zp: number[] = []
    const top = y(f.ceiling)
    for (const ol of f.outlines)
      for (let i = 0; i + 1 < ol.pts.length; i++) {
        const [s0, d0] = ol.pts[i]
        const [s1, d1] = ol.pts[i + 1]
        zp.push(s0, d0, 0, s1, d1, 0, s0, d0, top, s1, d1, top)
        if (i % 6 === 0) zp.push(s0, d0, 0, s0, d0, top)
      }
    lines(zp, C.zone, 0.8)
  }

  // The line A→B at the ground, and the corridor's edges
  const ap = [0, 0, 0, f.length, 0, 0]
  for (const side of [-1, 1]) ap.push(0, side * halfW, 0, f.length, side * halfW, 0)
  lines(ap, C.axis)

  // Slice planes, faint
  const sp: number[] = []
  const top = y(f.ceiling)
  if (o.cutD !== null)
    for (const dd of [o.cutD - o.half, o.cutD + o.half]) sp.push(0, dd, 0, f.length, dd, 0, 0, dd, top, f.length, dd, top)
  if (o.cutS !== null)
    for (const s of [o.cutS - o.half, o.cutS + o.half]) sp.push(s, -halfW, 0, s, halfW, 0, s, -halfW, top, s, halfW, top)
  lines(sp, C.mid, 0.35)

  // The way to the label that got closest to B
  const pr = f.progress
  if (pr && input('showClosest').checked && pr.closest.length > 1) {
    const cp: number[] = []
    for (let i = 0; i + 1 < pr.closest.length; i++) {
      const [s0, d0, a0] = pr.closest[i]
      const [s1, d1, a1] = pr.closest[i + 1]
      cp.push(s0, d0, y(a0), s1, d1, y(a1))
    }
    lines(cp, C.closest)
  }

  /** A path drawn as lines through points, the points pickable. */
  const path = (pts: [number, number, number][], c: Rgb, size: number): Batch | null => {
    const lp: number[] = []
    for (let i = 0; i + 1 < pts.length; i++) lp.push(pts[i][0], pts[i][1], y(pts[i][2]), pts[i + 1][0], pts[i + 1][1], y(pts[i + 1][2]))
    const lw = g.lineWorld(lp)
    const pw = g.pointWorld(pts.flatMap(([s, d, a]) => [s, d, y(a)]))
    const b = batchOf([
      { world: lw, col: solid(lw.length / 3, c, 0.8), lines: true, size: 1 },
      { world: pw, col: solid(pw.length / 3, c), lines: false, size, pickable: true },
    ])
    if (b) statics.push(b)
    return b
  }
  // Search path: every state the A* took
  if (input('showRaw').checked && f.route.length > 1) rawBatch = path(f.route.map((p) => [p[0], p[1], p[2]]), C.raw, 4)
  // Route as flown: straight between its waypoints (turns, level points, ends of ramps)
  if (input('showRoute').checked && f.points.length > 1) routeBatch = path(f.points.map((p) => [p[0], p[1], p[2]]), C.route, 6)
}

function build() {
  if (!mesh || !globe) return
  const m = mesh
  const o = settings(m)
  const exChanged = !opts || opts.ex !== o.ex
  opts = o
  if (exChanged) {
    globe.setExaggeration(o.ex)
    for (const x of m.stretches) x.sphere = new BoundingSphere(x.ground.center, x.ground.radius + m.file.ceiling * o.ex)
  }
  forget()
  buildStatics(m, o)

  // The report over the view
  const rep = $('report')
  const pr = m.file.progress
  if (pr && input('showReport').checked) {
    const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;')
    rep.innerHTML = pr.report
      .map((l) => (l.startsWith('Plan') ? `<span class="h">${esc(l)}</span>` : /^\s*Reading:/.test(l) ? `<span class="r">${esc(l)}</span>` : esc(l)))
      .join('\n')
    rep.style.display = 'block'
  } else rep.style.display = 'none'

  const levels = m.file.levels
  $('loV').textContent = fmtM(levels[o.lo])
  $('hiV').textContent = fmtM(levels[o.hi])
  $('dV').textContent = o.cutD === null ? '—' : `${(o.cutD / 1000).toFixed(1)} km`
  $('sV').textContent = o.cutS === null ? '—' : `${(o.cutS / 1000).toFixed(1)} km`
  $('thickV').textContent = fmtM(o.half * 2)
  $('exV').textContent = `${o.ex}×`
  globe.redraw()
}

// ---------------------------------------------------------------------------------------------------------------
// Facts, views, hover

function facts(m: Mesh) {
  const d = m.file
  const r = d.result
  const meta = d.meta
  const when = (ms?: number) => (ms ? new Date(ms).toLocaleTimeString('en-GB') : '—')
  const order: [string, string][] = [
    ['Asset', callsign(meta.asset ?? '')],
    ['Planned', when(meta.planned_ms)],
    ['From', meta.from ? `${meta.from[0].toFixed(3)}, ${meta.from[1].toFixed(3)} · ${fmtM(meta.from[2])}` : '—'],
    ['To', meta.to ? `${meta.to[0].toFixed(3)}, ${meta.to[1].toFixed(3)}` : '—'],
    ['Length', `${(d.length / 1000).toFixed(1)} km`],
    ['Preset', meta.preset ?? '—'],
    ['Forecast', meta.forecast || 'none held'],
  ]
  const rows: [string, string][] = [
    ...(meta.title ? ([['Scene', meta.title]] as [string, string][]) : order),
    ['Spacing', `${d.spec.fine} / ${d.spec.lateral} m`],
    ['Fine radius', fmtM(d.spec.fine_radius)],
    ['Corridor', `${(d.spec.width / 1000).toFixed(0)} km wide`],
    ['Levels', `${m.L} · every ${d.spec.band_step} m${d.floor_level ? ' + floor' : ''}`],
    ['Points', m.n.toLocaleString('en-GB')],
    ['States', (m.n * m.L).toLocaleString('en-GB')],
    ['Joins', m.joinCount.toLocaleString('en-GB')],
    ['Route', r.fuel === null ? r.why_none : `${r.fuel.toFixed(2)} kg · ${Math.round((r.time_s ?? 0) / 60)} min${r.proven ? '' : ' · not proven'}`],
    ...(d.route.length
      ? ([
          ['Search path', `${d.route.length} states · ${new Set(d.route.map((p) => p[3] ?? `${p[0]},${p[1]}`)).size} pts`],
          ['Waypoints', String(d.points.length)],
        ] as [string, string][])
      : []),
    ['Expanded', r.expanded.toLocaleString('en-GB')],
    ...(d.progress && r.fuel === null
      ? ([['Closest', d.progress.closest_m === null ? 'no way to B' : `${(d.progress.closest_m / 1000).toFixed(1)} km from B`]] as [string, string][])
      : []),
    ['Compile', `${r.compile_ms} ms`],
    ['Heuristic', `${r.heuristic_ms} ms`],
    ['Search', `${r.search_ms} ms`],
    ...(r.tries && r.tries > 1 ? ([['Corridors', `${r.tries} tried`]] as [string, string][]) : []),
  ]
  $('facts').innerHTML = rows.map(([k, v]) => `<div class="kv"><span>${k}</span><span>${v}</span></div>`).join('')
}

function look(v: string) {
  if (!mesh || !globe) return
  // The end view looks along the corridor from the along-track slice (or A).
  if (v === 'end' && input('cutS').checked) {
    const at = Number(input('s').value) * mesh.file.length
    const near = mesh.stretches.filter((x) => Math.abs(mesh!.s[x.nodes[0]] - at) < 60_000)
    if (near.length) return globe.look(v, BoundingSphere.fromBoundingSpheres(near.map((x) => x.sphere)))
  }
  globe.look(v, mesh.all)
}
for (const b of document.querySelectorAll<HTMLButtonElement>('.seg button')) b.onclick = () => look(b.dataset.v!)
window.addEventListener('keydown', (e) => {
  if (e.target instanceof HTMLInputElement && e.target.type !== 'checkbox') return
  if (e.key === '1') look('top')
  if (e.key === '2') look('side')
  if (e.key === '3') look('end')
})

/** A raw search state for the hover card: where, how it was reached, and what the label carried there. */
function rawText(d: MeshFile, i: number): string {
  const [s, dd, a, node, level, t, airspeed, left, cost, exposed] = d.route[i]
  const where = `s ${(s / 1000).toFixed(2)} km · d ${(dd / 1000).toFixed(2)} km`
  const head = `Search state ${i + 1} / ${d.route.length}`
  if (node === undefined) return `${head}\n${fmtM(a)} · ${where}`
  const prev = d.route[i - 1]
  const how = i === 0 ? 'first state' : prev[3] === node ? 'level change here' : `join at ${airspeed!.toFixed(1)} m/s`
  const lvl = level === -1 ? 'floor' : `level ${level! + 1}`
  const mm = Math.floor(t! / 60)
  const ss = Math.round(t! - mm * 60)
  return (
    `${head} · mesh point ${node}\n${fmtM(a)} (${lvl}) · ${how}\n${where}\n` +
    `+${mm}:${String(ss).padStart(2, '0')} · left ${left!.toFixed(2)} · cost ${cost!.toFixed(2)}${exposed ? ` · exposed ${Math.round(exposed)} s` : ''}`
  )
}

const STATE_NAME: Record<string, string> = { o: 'open', t: 'closed: terrain', z: 'closed: zone or hazard', c: 'closed: ceiling' }

const view = $('view')
const hover = $('hover')
let restTimer = 0

/** What is under the mouse, once it has come to rest: the route over the search over the states. */
function pick(px: number, py: number) {
  const m = mesh
  const g = globe
  if (!m || !g) return
  const states = g.drawn.filter((b) => refs.has(b))
  const hit = g.nearest([[routeBatch!].filter(Boolean), [rawBatch!].filter(Boolean), states], px, py)
  let text = ''
  if (hit && hit.batch === routeBatch) {
    const [s, dd, a, why] = m.file.points[hit.index]
    text = `Waypoint ${hit.index + 1} / ${m.file.points.length} · ${why}\n${fmtM(a)} · s ${(s / 1000).toFixed(1)} km · d ${(dd / 1000).toFixed(1)} km`
  } else if (hit && hit.batch === rawBatch) text = rawText(m.file, hit.index)
  else if (hit) {
    const r = refs.get(hit.batch)!
    const i = r.node[hit.index]
    const l = r.level[hit.index]
    const fl = m.floor[i]
    text = `${fmtM(m.file.levels[l])} · ${STATE_NAME[String.fromCharCode(m.st[i * m.L + l])]}\ns ${(m.s[i] / 1000).toFixed(2)} km · d ${(m.d[i] / 1000).toFixed(2)} km\nspacing ${m.spacing[i]} m${Number.isNaN(fl) ? '' : ` · floor ${fmtM(fl)}`}`
  }
  if (text) {
    hover.textContent = text
    hover.style.display = 'block'
    hover.style.left = `${px + 12}px`
    hover.style.top = `${py + 12}px`
  } else hover.style.display = 'none'
}

// Picking walks every point drawn, so it waits for the mouse to rest and never runs while dragging.
view.addEventListener('pointermove', (e) => {
  clearTimeout(restTimer)
  hover.style.display = 'none'
  if (e.buttons) return
  const r = view.getBoundingClientRect()
  const [px, py] = [e.clientX - r.left, e.clientY - r.top]
  restTimer = window.setTimeout(() => pick(px, py), 80)
})
view.addEventListener('pointerleave', () => {
  clearTimeout(restTimer)
  hover.style.display = 'none'
})
view.addEventListener('wheel', () => (hover.style.display = 'none'), { passive: true })

// ---------------------------------------------------------------------------------------------------------------
// Load

/** Where the frame's ends are: the file's own, else the order's ends. */
function frameOf(d: MeshFile): [[number, number], [number, number]] | null {
  if (d.frame) return [d.frame.a, d.frame.b]
  if (d.meta.from && d.meta.to) return [[d.meta.from[0], d.meta.from[1]], d.meta.to]
  return null
}

async function load(d: MeshFile) {
  const ends = frameOf(d)
  if (!ends) {
    $('status').textContent = 'This file has no frame to place it on the globe'
    return
  }
  if (!globe) {
    globe = new Globe($('globeView'))
    globe.onDraw = draw
  }
  $('status').textContent = 'Placing the mesh…'
  await new Promise((r) => setTimeout(r, 0))
  forget()
  mesh = null
  opts = null
  globe.setFrame(ends[0], ends[1])
  const m = prepare(d, globe)
  mesh = m
  const top = m.L - 1
  for (const id of ['lo', 'hi']) input(id).max = String(top)
  input('lo').value = '0'
  input('hi').value = String(top)
  // A plan that found nothing opens on how far its search got.
  const failed = d.result.fuel === null && !!d.progress
  for (const id of ['showEffort', 'showClosest', 'showReport']) input(id).checked = failed
  input('showOpen').checked = !failed
  facts(m)
  build()
  look('iso')
}

for (const id of ['lo', 'hi', 'one', 'cutD', 'd', 'cutS', 's', 'thick', 'showOpen', 'showClosed', 'showFloor', 'showZones', 'showRoute', 'showRaw', 'showEffort', 'showClosest', 'showReport', 'ex'])
  input(id).addEventListener('input', build)

view.addEventListener('dragover', (e) => e.preventDefault())
view.addEventListener('drop', async (e) => {
  e.preventDefault()
  const f = e.dataTransfer?.files[0]
  if (f) await load(JSON.parse(await f.text()))
})

/** Loads a mesh file by its URL; false when there is none. */
async function loadUrl(url: string): Promise<boolean> {
  try {
    $('status').textContent = 'Loading…'
    const r = await fetch(url, { cache: 'no-store' })
    // A file that isn't there comes back as the dev server's page, not JSON.
    if (!r.ok || !(r.headers.get('content-type') ?? '').includes('json')) return false
    await load(await r.json())
    return true
  } catch (e) {
    console.error(e)
    return false
  }
}

// ---------------------------------------------------------------------------------------------------------------
// Orders: the node's current orders with a planned route, and each asset's latest plan (refused ones too). The node
// writes each plan's corridor to dev/meshes when `C2_MESH_DUMP` is set (npm run dev sets it).

const callsigns = new Map<string, string>()
const tasks = new Map<string, Task>()
/** Which mesh files exist, by name. */
const exists = new Map<string, boolean>()
let selected: string | null = null
const safe = (id: string) => id.replace(/[^A-Za-z0-9_-]/g, '_')
function callsign(id: string) {
  return callsigns.get(id) ?? id
}
const STATUS: Partial<Record<TaskStatus, string>> = {
  [TaskStatus.CREATED]: 'Created',
  [TaskStatus.SCHEDULED]: 'Scheduled',
  [TaskStatus.SENT]: 'Sent',
  [TaskStatus.MACHINE_RECEIPT]: 'Received',
  [TaskStatus.ACK]: 'Acknowledged',
  [TaskStatus.WILCO]: 'Wilco',
  [TaskStatus.EXECUTING]: 'Executing',
  [TaskStatus.WAITING_FOR_UPDATE]: 'Waiting',
}

function kmOf(t: Task): string {
  const p = t.route?.points
  const a = p?.[0]?.at
  const b = p?.[p.length - 1]?.at
  if (!a || !b) return ''
  const r = Math.PI / 180
  const h = Math.sin(((b.latDeg - a.latDeg) * r) / 2) ** 2 + Math.cos(a.latDeg * r) * Math.cos(b.latDeg * r) * Math.sin(((b.lonDeg - a.lonDeg) * r) / 2) ** 2
  return `${(12742 * Math.asin(Math.sqrt(h))).toFixed(0)} km`
}

async function probe(name: string) {
  try {
    const r = await fetch(`meshes/${name}.json`, { method: 'HEAD', cache: 'no-store' })
    const ok = r.ok && (r.headers.get('content-type') ?? '').includes('json')
    if (ok !== exists.get(name)) {
      exists.set(name, ok)
      renderOrders()
    }
  } catch {
    // The dev server is restarting.
  }
}

function renderOrders() {
  const live = [...tasks.values()]
    .filter((t) => t.route && t.route.points.length > 1 && t.status in STATUS)
    .sort((a, b) => b.taskId.localeCompare(a.taskId))
  const rows: string[] = []
  for (const t of live) {
    const name = safe(t.taskId)
    if (!exists.has(name)) {
      exists.set(name, false)
      void probe(name)
    }
    const has = exists.get(name) === true
    rows.push(
      `<div class="order${has ? '' : ' none'}${selected === name ? ' sel' : ''}" data-f="${has ? name : ''}" title="${has ? '' : 'Planned before the node kept meshes'}">` +
        `<span class="who">${callsign(t.assigneeId)} <span>${t.name || t.taskId}</span></span><span class="what">${kmOf(t)} · ${STATUS[t.status]}</span></div>`,
    )
  }
  if (!live.length) rows.push('<div class="empty">No current order has a route</div>')
  // Each asset's latest plan, refused or not.
  for (const [id] of callsigns) {
    const name = `last-${safe(id)}`
    if (!exists.has(name)) {
      exists.set(name, false)
      void probe(name)
    }
    if (exists.get(name))
      rows.push(`<div class="order${selected === name ? ' sel' : ''}" data-f="${name}"><span class="who">${callsign(id)} <span>latest plan</span></span><span class="what"></span></div>`)
  }
  const el = $('orders')
  el.innerHTML = rows.join('')
  for (const row of el.querySelectorAll<HTMLDivElement>('.order')) {
    const f = row.dataset.f
    if (!f) continue
    row.onclick = async () => {
      selected = f
      renderOrders()
      if (!(await loadUrl(`meshes/${f}.json`))) $('status').textContent = `${f}.json is gone`
    }
  }
}

const NODE_PORT = new URLSearchParams(location.search).get('node') ?? '7070'
const client = new NodeClient(`ws://${location.hostname}:${NODE_PORT}/api`, { role: ClientRole.OPERATOR, name: 'mesh-viewer' })
client.onEntity = (type, e) => {
  if (type === EventType.DELETED) callsigns.delete(e.entityId)
  else if (e.aliases?.name) callsigns.set(e.entityId, e.aliases.name)
  renderOrders()
}
client.onTask = (type, t) => {
  if (type === EventType.DELETED) tasks.delete(t.taskId)
  else tasks.set(t.taskId, t)
  renderOrders()
}
client
  .connect()
  .then(() => client.subscribe({ templates: [Template.ASSET], tasks: true }))
  .catch(() => {
    $('orders').innerHTML = `<div class="empty">No node on port ${NODE_PORT}</div>`
  })
// Plans are written as orders are given, and an asset's latest is rewritten: look again for files every 5 s.
setInterval(() => {
  for (const [k, v] of exists) if (!v || k.startsWith('last-')) exists.delete(k)
  renderOrders()
}, 5000)

// The globe from the start, so it is there before a file is picked.
globe = new Globe($('globeView'))
globe.onDraw = draw
// For headless checks in development.
Object.assign(window, { __meshGlobe: globe })

// What to show first: the file asked for, else the scene the example wrote.
const file = new URLSearchParams(location.search).get('f')
void loadUrl(file ?? 'mesh.json').then((ok) => {
  if (!ok) $('status').textContent = file ? `${file}: not found` : 'Pick an order above'
})
