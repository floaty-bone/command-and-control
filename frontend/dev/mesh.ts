// The planner's mesh in 3D, for development only (not part of the app's build): what `cargo run -p c2-route
// --release --example mesh_view` writes, in the corridor's frame. x is along the line A→B, z across it, y height
// (exaggerated); kilometres.

import * as THREE from 'three'
import { OrbitControls } from 'three/addons/controls/OrbitControls.js'
import { ClientRole, EventType } from '../src/gen/c2/v1alpha/api_pb'
import { Template } from '../src/gen/c2/v1alpha/entity_pb'
import { TaskStatus, type Task } from '../src/gen/c2/v1alpha/task_pb'
import { NodeClient } from '../src/lib/nodeClient'
import type { Globe } from './globe'

interface MeshFile {
  /** A synthetic scene's title, or the order the node planned: its asset, ends, departure and forecast. */
  /** The frame's ends, lat and lon (newer files): s and d are along and across their great circle. */
  frame?: { a: [number, number]; b: [number, number] }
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
  fine: new THREE.Color('#d6d6da'),
  mid: new THREE.Color('#9b9ba1'),
  coarse: new THREE.Color('#68686e'),
  terrain: new THREE.Color('#7a5a3a'),
  zone: new THREE.Color('#a8433b'),
  floor: new THREE.Color('#5a4a3a'),
  join: new THREE.Color('#4a4a4e'),
  route: new THREE.Color('#0a84ff'),
  raw: new THREE.Color('#d9a441'),
  effort: new THREE.Color('#4ec9b0'),
  closest: new THREE.Color('#e05ad0'),
  axis: new THREE.Color('#38383a'),
}

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T
const input = (id: string) => $<HTMLInputElement>(id)
const km = (m: number) => m / 1000
const fmtM = (m: number) => `${Math.round(m).toLocaleString('en-GB')} m`

// ---------------------------------------------------------------------------------------------------------------
// Scene

const view = $('view')
const renderer = new THREE.WebGLRenderer({ antialias: true })
renderer.setPixelRatio(window.devicePixelRatio)
renderer.setClearColor('#19191b')
view.prepend(renderer.domElement)
const scene = new THREE.Scene()
const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 5000)
const controls = new OrbitControls(camera, renderer.domElement)
controls.enableDamping = true
controls.dampingFactor = 0.15

function resize() {
  const r = view.getBoundingClientRect()
  renderer.setSize(r.width, r.height)
  camera.aspect = r.width / Math.max(1, r.height)
  camera.updateProjectionMatrix()
}
new ResizeObserver(resize).observe(view)

const group = new THREE.Group()
scene.add(group)

let data: MeshFile | null = null
/** What each drawn state point is, for the hover card. */
let shown: { node: number; level: number }[] = []
let statesObj: THREE.Points | null = null
let routeObj: THREE.Points | null = null
let rawObj: THREE.Points | null = null

/** Adds what was made to the flat scene; on the globe it is drawn already. */
function put(o: THREE.Object3D | null) {
  if (o) group.add(o)
}

function clear() {
  globe?.clear()
  for (const o of [...group.children]) {
    group.remove(o)
    const g = (o as THREE.Mesh).geometry
    g?.dispose()
  }
}

/** Drawn on the globe instead of in the flat scene (`globe.ts`); the same points and lines either way. */
let globe: Globe | null = null
let onGlobe = false
/** The world positions of the last points drawn on the globe, for picking. */
let lastWorld: Float64Array | null = null
let statesWorld: Float64Array | null = null
let routeWorld: Float64Array | null = null
let rawWorld: Float64Array | null = null
/** The most states drawn on the globe at once: past it, every nth. */
const GLOBE_STATES_MAX = 3_000_000

function pointsOf(pos: number[], col: number[], size: number): THREE.Points | null {
  if (onGlobe) {
    lastWorld = globe!.points(pos, col, size)
    return null
  }
  const g = new THREE.BufferGeometry()
  g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3))
  g.setAttribute('color', new THREE.Float32BufferAttribute(col, 3))
  const m = new THREE.PointsMaterial({ size, sizeAttenuation: false, vertexColors: true })
  return new THREE.Points(g, m)
}

function linesOf(pos: number[], color: THREE.Color, opacity = 1): THREE.LineSegments | null {
  if (onGlobe) {
    globe!.lines(pos, [color.r, color.g, color.b], opacity)
    return null
  }
  const g = new THREE.BufferGeometry()
  g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3))
  return new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color, transparent: opacity < 1, opacity }))
}

// ---------------------------------------------------------------------------------------------------------------
// Build what the controls ask for

function build() {
  if (!data) return
  const d = data
  clear()
  const ex = Number(input('ex').value)
  const y = (alt: number) => km(alt) * ex
  const lo = Number(input('lo').value)
  const hi = input('one').checked ? lo : Math.max(lo, Number(input('hi').value))
  const half = Number(input('thick').value) / 2
  const halfW = d.spec.width / 2
  const cutD = input('cutD').checked ? Number(input('d').value) * halfW : null
  const cutS = input('cutS').checked ? Number(input('s').value) * d.length : null
  const inSlice = (s: number, dd: number) =>
    (cutD === null || Math.abs(dd - cutD) <= half) && (cutS === null || Math.abs(s - cutS) <= half)
  const showOpen = input('showOpen').checked
  const showClosed = input('showClosed').checked

  // States
  const pos: number[] = []
  const col: number[] = []
  shown = []
  const fine = d.spec.fine
  d.nodes.forEach(([s, dd, spacing, , states], i) => {
    if (!inSlice(s, dd)) return
    for (let l = lo; l <= hi; l++) {
      const st = states[l]
      if (st === 'c') continue
      const open = st === 'o'
      if ((open && !showOpen) || (!open && !showClosed)) continue
      const c = open ? (spacing <= fine ? C.fine : spacing <= 2 * fine ? C.mid : C.coarse) : st === 't' ? C.terrain : C.zone
      pos.push(km(s), y(d.levels[l]), km(dd))
      col.push(c.r, c.g, c.b)
      shown.push({ node: i, level: l })
    }
  })
  // On the globe, every nth past the most it draws at once.
  const every = onGlobe ? Math.ceil(shown.length / GLOBE_STATES_MAX) : 1
  if (every > 1) {
    const p2: number[] = []
    const c2: number[] = []
    const kept: typeof shown = []
    for (let i = 0; i < shown.length; i += every) {
      p2.push(pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2])
      c2.push(col[i * 3], col[i * 3 + 1], col[i * 3 + 2])
      kept.push(shown[i])
    }
    shown = kept
    statesObj = pointsOf(p2, c2, 2)
  } else statesObj = pointsOf(pos, col, shown.length > 20_000 ? 2 : 3)
  statesWorld = onGlobe ? lastWorld : null
  put(statesObj)

  // Joins, on one level
  if (input('one').checked) {
    const jp: number[] = []
    const alt = y(d.levels[lo])
    for (let k = 0; k < d.joins.length; k += 2) {
      const a = d.nodes[d.joins[k]]
      const b = d.nodes[d.joins[k + 1]]
      if (a[4][lo] !== 'o' || b[4][lo] !== 'o') continue
      if (!inSlice(a[0], a[1]) && !inSlice(b[0], b[1])) continue
      jp.push(km(a[0]), alt, km(a[1]), km(b[0]), alt, km(b[1]))
    }
    put(linesOf(jp, C.join, 0.7))
  }

  // Terrain floor
  if (input('showFloor').checked) {
    const fp: number[] = []
    const fc: number[] = []
    for (const [s, dd, , floor] of d.nodes) {
      if (floor === null || !inSlice(s, dd)) continue
      fp.push(km(s), y(floor), km(dd))
      fc.push(C.floor.r, C.floor.g, C.floor.b)
    }
    put(pointsOf(fp, fc, 2))
  }

  // Zones: the outline at the ground and the ceiling, joined every 30°
  if (input('showZones').checked) {
    const zp: number[] = []
    const top = y(d.ceiling)
    for (const o of d.outlines) {
      for (let i = 0; i + 1 < o.pts.length; i++) {
        const [s0, d0] = o.pts[i]
        const [s1, d1] = o.pts[i + 1]
        zp.push(km(s0), 0, km(d0), km(s1), 0, km(d1))
        zp.push(km(s0), top, km(d0), km(s1), top, km(d1))
        if (i % 6 === 0) zp.push(km(s0), 0, km(d0), km(s0), top, km(d0))
      }
    }
    put(linesOf(zp, C.zone, 0.8))
  }

  // The line A→B at the ground, and the corridor's edges
  const ap: number[] = [0, 0, 0, km(d.length), 0, 0]
  for (const side of [-1, 1]) ap.push(0, 0, km(side * halfW), km(d.length), 0, km(side * halfW))
  put(linesOf(ap, C.axis))

  // Search path: every state the A* took, mesh point by mesh point, level changes as steps where they were made
  rawObj = null
  rawWorld = null
  if (input('showRaw').checked && d.route.length > 1) {
    const rp: number[] = []
    const pp: number[] = []
    const pc: number[] = []
    for (let i = 0; i < d.route.length; i++) {
      const [s, dd, a] = d.route[i]
      pp.push(km(s), y(a), km(dd))
      pc.push(C.raw.r, C.raw.g, C.raw.b)
      if (i + 1 < d.route.length) {
        const [s1, d1, a1] = d.route[i + 1]
        rp.push(km(s), y(a), km(dd), km(s1), y(a1), km(d1))
      }
    }
    put(linesOf(rp, C.raw, 0.8))
    rawObj = pointsOf(pp, pc, 4)
    rawWorld = onGlobe ? lastWorld : null
    put(rawObj)
  }

  // Search effort: each point the search expanded, on the ground, brighter the more labels it expanded there
  const pr = d.progress
  if (pr && input('showEffort').checked) {
    const most = Math.max(1, ...pr.expanded_at)
    const ep: number[] = []
    const ec: number[] = []
    pr.expanded_at.forEach((n, i) => {
      if (!n) return
      const [s, dd] = d.nodes[i]
      if (!inSlice(s, dd)) return
      const k = 0.25 + 0.75 * (Math.log(1 + n) / Math.log(1 + most))
      ep.push(km(s), 0, km(dd))
      ec.push(C.effort.r * k, C.effort.g * k, C.effort.b * k)
    })
    put(pointsOf(ep, ec, 3))
  }

  // The way to the label that got closest to B
  if (pr && input('showClosest').checked && pr.closest.length > 1) {
    const cp: number[] = []
    for (let i = 0; i + 1 < pr.closest.length; i++) {
      const [s0, d0, a0] = pr.closest[i]
      const [s1, d1, a1] = pr.closest[i + 1]
      cp.push(km(s0), y(a0), km(d0), km(s1), y(a1), km(d1))
    }
    put(linesOf(cp, C.closest))
  }

  // The report over the view
  const rep = $('report')
  if (pr && input('showReport').checked) {
    const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;')
    rep.innerHTML = pr.report
      .map((l) => (l.startsWith('Plan') ? `<span class="h">${esc(l)}</span>` : /^\s*Reading:/.test(l) ? `<span class="r">${esc(l)}</span>` : esc(l)))
      .join('\n')
    rep.style.display = 'block'
  } else rep.style.display = 'none'

  // Route as flown: straight between its waypoints (turns, level points, ends of ramps)
  routeObj = null
  routeWorld = null
  if (input('showRoute').checked && d.points.length > 1) {
    const rp: number[] = []
    for (let i = 0; i + 1 < d.points.length; i++) {
      const [s0, d0, a0] = d.points[i]
      const [s1, d1, a1] = d.points[i + 1]
      rp.push(km(s0), y(a0), km(d0), km(s1), y(a1), km(d1))
    }
    put(linesOf(rp, C.route))
    const pp: number[] = []
    const pc: number[] = []
    for (const [s, dd, a] of d.points) {
      pp.push(km(s), y(a), km(dd))
      pc.push(C.route.r, C.route.g, C.route.b)
    }
    routeObj = pointsOf(pp, pc, 6)
    routeWorld = onGlobe ? lastWorld : null
    put(routeObj)
  }

  // Slice planes, faint
  const sp: number[] = []
  const topY = y(d.ceiling)
  if (cutD !== null)
    for (const dd of [cutD - half, cutD + half])
      sp.push(0, 0, km(dd), km(d.length), 0, km(dd), 0, topY, km(dd), km(d.length), topY, km(dd))
  if (cutS !== null)
    for (const s of [cutS - half, cutS + half])
      sp.push(km(s), 0, -km(halfW), km(s), 0, km(halfW), km(s), topY, -km(halfW), km(s), topY, km(halfW))
  if (sp.length) put(linesOf(sp, C.mid, 0.35))

  // Readouts
  $('loV').textContent = fmtM(d.levels[lo])
  $('hiV').textContent = fmtM(d.levels[hi])
  $('dV').textContent = cutD === null ? '—' : `${(cutD / 1000).toFixed(1)} km`
  $('sV').textContent = cutS === null ? '—' : `${(cutS / 1000).toFixed(1)} km`
  $('thickV').textContent = fmtM(half * 2)
  $('exV').textContent = `${ex}×`
  $('status').textContent = `${shown.length.toLocaleString('en-GB')} states shown${every > 1 ? ` (every ${every}th on the globe)` : ''}`
}

// ---------------------------------------------------------------------------------------------------------------
// Facts, views, hover

function facts(d: MeshFile) {
  const r = d.result
  const m = d.meta
  const when = (ms?: number) => (ms ? new Date(ms).toLocaleTimeString('en-GB') : '—')
  const order: [string, string][] = [
    ['Asset', callsign(m.asset ?? '')],
    ['Planned', when(m.planned_ms)],
    ['From', m.from ? `${m.from[0].toFixed(3)}, ${m.from[1].toFixed(3)} · ${fmtM(m.from[2])}` : '—'],
    ['To', m.to ? `${m.to[0].toFixed(3)}, ${m.to[1].toFixed(3)}` : '—'],
    ['Length', `${(d.length / 1000).toFixed(1)} km`],
    ['Preset', m.preset ?? '—'],
    ['Forecast', m.forecast || 'none held'],
  ]
  const rows: [string, string][] = [
    ...(m.title ? ([['Scene', m.title]] as [string, string][]) : order),
    ['Spacing', `${d.spec.fine} / ${d.spec.lateral} m`],
    ['Fine radius', fmtM(d.spec.fine_radius)],
    ['Corridor', `${(d.spec.width / 1000).toFixed(0)} km wide`],
    ['Levels', `${d.levels.length} · every ${d.spec.band_step} m${d.floor_level ? ' + floor' : ''}`],
    ['Points', d.nodes.length.toLocaleString('en-GB')],
    ['States', (d.nodes.length * d.levels.length).toLocaleString('en-GB')],
    ['Joins', (d.joins.length / 2).toLocaleString('en-GB')],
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
  if (!data) return
  if (onGlobe) {
    globe?.look(v)
    return
  }
  const L = km(data.length)
  const W = km(data.spec.width)
  const cy = (km(data.ceiling) * Number(input('ex').value)) / 2
  const far = Math.max(L, W) * 1.1
  // The end view looks along the corridor at the along-track slice (or A), framing its cross-section.
  const s0 = input('cutS').checked ? Number(input('s').value) * L : 0
  const t = v === 'end' ? new THREE.Vector3(s0, cy, 0) : new THREE.Vector3(L / 2, cy, 0)
  const p =
    v === 'top' ? new THREE.Vector3(L / 2, far * 1.4, 0.001) : v === 'side' ? new THREE.Vector3(L / 2, cy, far * 1.3) : v === 'end' ? new THREE.Vector3(s0 - Math.max(W, cy * 2) * 1.6, cy, 0) : new THREE.Vector3(-L * 0.25, far * 0.7, far * 0.9)
  camera.position.copy(p)
  controls.target.copy(t)
  controls.update()
}
for (const b of document.querySelectorAll<HTMLButtonElement>('.seg button')) b.onclick = () => look(b.dataset.v!)
window.addEventListener('keydown', (e) => {
  if (e.target instanceof HTMLInputElement && e.target.type !== 'checkbox') return
  if (e.key === '1') look('top')
  if (e.key === '2') look('side')
  if (e.key === '3') look('end')
})

const ray = new THREE.Raycaster()
ray.params.Points = { threshold: 0.15 }
const hover = $('hover')
let mouse: { x: number; y: number; px: number; py: number } | null = null
let moved = false
view.addEventListener('pointermove', (e) => {
  const r = view.getBoundingClientRect()
  mouse = { x: ((e.clientX - r.left) / r.width) * 2 - 1, y: -((e.clientY - r.top) / r.height) * 2 + 1, px: e.clientX - r.left, py: e.clientY - r.top }
  moved = true
})
view.addEventListener('pointerleave', () => {
  mouse = null
  hover.style.display = 'none'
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

const STATE_NAME: Record<string, string> ={ o: 'open', t: 'closed: terrain', z: 'closed: zone or hazard', c: 'closed: ceiling' }

function pick() {
  if (!mouse || !data) return
  const d = data
  ray.setFromCamera(new THREE.Vector2(mouse.x, mouse.y), camera)
  // Scale the pick radius to the distance, so it is a few pixels at any zoom.
  ray.params.Points = { threshold: camera.position.distanceTo(controls.target) * 0.006 }
  let text = ''
  let r: { index?: number } | undefined
  let w: { index?: number } | undefined
  let st: { index?: number } | undefined
  if (onGlobe) {
    // Only where the mouse moved: the globe's picking walks every point drawn.
    if (!moved) return
    const n = globe!.nearest([routeWorld, rawWorld, statesWorld], mouse.px, mouse.py)
    if (n?.set === 0) r = n
    else if (n?.set === 1) w = n
    else if (n?.set === 2) st = n
  } else {
    r = routeObj ? ray.intersectObject(routeObj)[0] : undefined
    w = !r && rawObj ? ray.intersectObject(rawObj)[0] : undefined
    st = !r && !w && statesObj ? ray.intersectObject(statesObj)[0] : undefined
  }
  moved = false
  if (r && r.index !== undefined) {
    const [s, dd, a, why] = d.points[r.index]
    text = `Waypoint ${r.index + 1} / ${d.points.length} · ${why}\n${fmtM(a)} · s ${(s / 1000).toFixed(1)} km · d ${(dd / 1000).toFixed(1)} km`
  } else if (w && w.index !== undefined) {
    text = rawText(d, w.index)
  } else if (st) {
    const h = st
    if (h.index !== undefined) {
      const { node, level } = shown[h.index]
      const [s, dd, spacing, floor, states] = d.nodes[node]
      text = `${fmtM(d.levels[level])} · ${STATE_NAME[states[level]]}\ns ${(s / 1000).toFixed(2)} km · d ${(dd / 1000).toFixed(2)} km\nspacing ${spacing} m${floor === null ? '' : ` · floor ${fmtM(floor)}`}`
    }
  }
  if (text) {
    hover.textContent = text
    hover.style.display = 'block'
    hover.style.left = `${mouse.px + 12}px`
    hover.style.top = `${mouse.py + 12}px`
  } else hover.style.display = 'none'
}

// ---------------------------------------------------------------------------------------------------------------
// Load

function load(d: MeshFile) {
  data = d
  const ends = frameOf(d)
  input('globe').disabled = !ends
  input('globe').title = ends ? '' : 'This file has no frame: written before the globe view'
  if (!ends && onGlobe) void setGlobe(false)
  if (ends) globe?.setFrame(ends[0], ends[1])
  const top = d.levels.length - 1
  for (const id of ['lo', 'hi']) input(id).max = String(top)
  input('lo').value = '0'
  input('hi').value = String(top)
  // A plan that found nothing opens on how far its search got.
  const failed = d.result.fuel === null && !!d.progress
  for (const id of ['showEffort', 'showClosest', 'showReport']) input(id).checked = failed
  input('showOpen').checked = !failed
  facts(d)
  build()
  look('iso')
}

for (const id of ['lo', 'hi', 'one', 'cutD', 'd', 'cutS', 's', 'thick', 'showOpen', 'showClosed', 'showFloor', 'showZones', 'showRoute', 'showRaw', 'showEffort', 'showClosest', 'showReport', 'ex'])
  input(id).addEventListener('input', build)

view.addEventListener('dragover', (e) => e.preventDefault())
view.addEventListener('drop', async (e) => {
  e.preventDefault()
  const f = e.dataTransfer?.files[0]
  if (f) load(JSON.parse(await f.text()))
})

/** Loads a mesh file by its URL; false when there is none. */
async function loadUrl(url: string): Promise<boolean> {
  try {
    const r = await fetch(url, { cache: 'no-store' })
    // A file that isn't there comes back as the dev server's page, not JSON.
    if (!r.ok || !(r.headers.get('content-type') ?? '').includes('json')) return false
    load(await r.json())
    return true
  } catch {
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

// What to show first: the file asked for, else the scene the example wrote.
const file = new URLSearchParams(location.search).get('f')
void loadUrl(file ?? 'mesh.json').then((ok) => {
  if (!ok) $('status').textContent = file ? `${file}: not found` : 'Pick an order above'
})

/** Where the frame's ends are: the file's own, else the order's ends. */
function frameOf(d: MeshFile): [[number, number], [number, number]] | null {
  if (d.frame) return [d.frame.a, d.frame.b]
  if (d.meta.from && d.meta.to) return [[d.meta.from[0], d.meta.from[1]], d.meta.to]
  return null
}

const HINT_FLAT = 'Drag to orbit · right-drag to pan · wheel to zoom · 1 top · 2 side · 3 end · drop a mesh JSON here'
const HINT_GLOBE = 'Drag to pan · wheel to zoom · ctrl-drag to tilt · 1 top · 2 side · 3 end · drop a mesh JSON here'

/** Moves the drawing onto the globe or back to the flat scene. */
async function setGlobe(on: boolean) {
  input('globe').checked = on
  if (on && !globe) {
    const { Globe } = await import('./globe')
    globe = new Globe($('globeView'))
  }
  if (!on) globe?.clear()
  onGlobe = on
  $('globeView').style.display = on ? 'block' : 'none'
  view.classList.toggle('globe', on)
  renderer.domElement.style.display = on ? 'none' : 'block'
  $('hint').textContent = on ? HINT_GLOBE : HINT_FLAT
  if (!data) return
  const ends = frameOf(data)
  if (on && ends) globe!.setFrame(ends[0], ends[1])
  build()
  look('iso')
}
input('globe').addEventListener('change', () => void setGlobe(input('globe').checked))

function frame() {
  if (!onGlobe) {
    controls.update()
    renderer.render(scene, camera)
  }
  pick()
  requestAnimationFrame(frame)
}
if (new URLSearchParams(location.search).get('globe') === '1') void setGlobe(true)
resize()
frame()
