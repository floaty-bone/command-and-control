import { bearingTo, metresBetween, M_PER_DEG } from './geo'
import { keyed } from './contacts'
import { fixOf } from './signals'
import { markedPoint } from './points'
import { assignTask, initialWorld, isActive, stepWorld, type TaskSpec, type World } from './tasks'
import { isRearming, munitionFor } from './supplies'
import { looksSame, uncertaintyAt, type Track } from './tracks'
import { covOf, ellipseOf, fuse, GATE_95, measured, separation, type Cov } from './uncertainty'

/**
 * The sensor picture (SENSOR_PICTURE_PLAN.md), checked without a node or a browser: `npm run check:picture`. The
 * demo's world runs for a while, and what the tracks say about themselves is held against the truth only the
 * simulator knows.
 */

declare const process: { exit(code?: number): never }

let failed = 0
let n = 0
const check = (what: string, ok: boolean, detail = '') => {
  n++
  if (!ok) {
    failed++
    console.log(`FAIL ${what}${detail ? `: ${detail}` : ''}`)
  }
}

/** Whether a track's 95% ellipse holds the true position of the contact it is of. */
function holds(t: Track, world: World): boolean | null {
  const c = world.contacts.find((x) => x.id === t.contactId)
  const e = uncertaintyAt(t, world.time)
  if (!c || !e) return null
  const north = (c.lat - t.lat) * M_PER_DEG
  const east = (c.lon - t.lon) * M_PER_DEG * Math.cos((t.lat * Math.PI) / 180)
  return separation(north, east, covOf(e), { nn: 0, ne: 0, ee: 0 }) <= GATE_95
}

// --- Step 1: location uncertainty ------------------------------------------------------------------

let world = initialWorld([])
let held = 0
let inside = 0
let grew = 0
let unseen = 0
for (let s = 0; s < 600; s++) {
  const before = new Map(world.tracks.map((t) => [t.id, t]))
  world = stepWorld(world, 1)
  for (const t of world.tracks) {
    if (t.trackedBy.length) {
      held++
      if (holds(t, world)) inside++
    }
    // Unseen since the last tick: it should have grown by about its speed for that second, never shrunk.
    const was = before.get(t.id)
    if (was && !t.trackedBy.length && !was.trackedBy.length && was.uncertainty && t.uncertainty && t.speed > 1) {
      unseen++
      const by = t.uncertainty.semiMajorM - was.uncertainty.semiMajorM
      if (by > 0 || t.uncertainty.semiMajorM >= 2000) grew++
    }
  }
}
const share = inside / Math.max(1, held)
check('tracks were held', held > 500, `${held}`)
check('the 95% ellipse holds the truth at least 90% of the time', share >= 0.9, `${(share * 100).toFixed(1)}% of ${held}`)
check('it does not hold it every time (it is not padded)', share < 0.995, `${(share * 100).toFixed(1)}%`)
check('an unseen moving track grows', unseen === 0 || grew / unseen > 0.95, `${grew} of ${unseen}`)
console.log(`  held ${held} track-ticks; truth inside 95% ellipse ${(share * 100).toFixed(1)}%; unseen growth ${grew}/${unseen}`)

// Readers grow it the same way: 10 s later, by 10 s of speed.
const moving = world.tracks.find((t) => t.uncertainty && t.speed > 5)
if (moving) {
  const now = uncertaintyAt(moving, moving.uncertaintyAt!)!
  const later = uncertaintyAt(moving, moving.uncertaintyAt! + 10)!
  const want = moving.speed * 0.514444 * 10
  check('a reader grows it by its speed', Math.abs(later.semiMajorM - now.semiMajorM - want) < 1 || later.semiMajorM >= 2000, `${later.semiMajorM - now.semiMajorM} vs ${want}`)
}

// Merges by overlap: two tracks of one contact from the two pictures overlap; tracks of different contacts
// far apart don't.
const byContact = new Map<string, Track[]>()
for (const t of world.tracks) byContact.set(t.contactId, [...(byContact.get(t.contactId) ?? []), t])
let pairs = 0
let alike = 0
for (const ts of byContact.values()) {
  if (ts.length < 2 || ts.some((t) => !t.trackedBy.length)) continue
  pairs++
  if (looksSame(ts[0], ts[1], world.time)) alike++
}
if (pairs) check('two pictures of one contact look the same', alike === pairs, `${alike} of ${pairs}`)
const apart = world.tracks.filter((t) => t.trackedBy.length)
for (let i = 0; i < apart.length; i++)
  for (let j = i + 1; j < apart.length; j++) {
    const [a, b] = [apart[i], apart[j]]
    if (a.contactId === b.contactId || metresBetween(a.lat, a.lon, b.lat, b.lon) < 1000) continue
    check(`${a.name} and ${b.name}, far apart, aren't offered`, !looksSame(a, b, world.time))
  }

// Two sensors from different sides know it better than either: a camera's long ellipse crossed with another's.
const err = { rangeSigmaM: 5, rangeShare: 0.08, bearingSigmaDeg: 0.3 }
const one = measured(500, 0, err)
const other = measured(500, 90, err)
const area = (c: Cov) => ellipseOf(c).semiMajorM * ellipseOf(c).semiMinorM
check('two holders give a smaller ellipse than either', area(fuse(one, other)) < Math.min(area(one), area(other)) / 2)
check('one camera is long along its line of sight', Math.abs(ellipseOf(one).orientationDeg - 0) < 1 && ellipseOf(one).semiMajorM > 5 * ellipseOf(one).semiMinorM)

// --- Step 2: munitions -----------------------------------------------------------------------------

/** Gives an order and runs until it ends (or `maxS`), noting each thing the asset says on the way. */
function carry(from: World, assetId: string, spec: TaskSpec, maxS = 900) {
  let w = assignTask(from, assetId, spec)
  const id = w.tasks[w.tasks.length - 1].id
  const notes: string[] = []
  for (let s = 0; s < maxS; s++) {
    const t = w.tasks.find((x) => x.id === id)!
    if (!isActive(t)) break
    w = stepWorld(w, 1)
    const note = w.tasks.find((x) => x.id === id)!.note
    if (note && note !== notes[notes.length - 1]) notes.push(note)
  }
  return { world: w, task: w.tasks.find((x) => x.id === id)!, notes }
}
const asset = (w: World, id: string) => w.assets.find((a) => a.id === id)
/** The held track of a ground contact the most sensors hold: one that won't be lost mid-check. */
const steady = (w: World) =>
  [...w.tracks].filter((t) => t.trackedBy.length && t.platform !== 'uav').sort((a, b) => b.trackedBy.length - a.trackedBy.length)[0]

let w2 = initialWorld([])
for (let s = 0; s < 30; s++) w2 = stepWorld(w2, 1)
const target = steady(w2)
check('a steady track to engage', !!target)
if (target) {
  const at: TaskSpec = { type: 'engage', trackId: target.id, trackName: target.name }

  // A ground robot fires once, 20 rounds, and is done.
  const robot = carry(w2, 'g6', at)
  check('a ground robot strikes once and completes', robot.task.status === 'complete', `${robot.task.status} ${robot.task.error?.message ?? ''}`)
  check('it says what it fired', robot.notes.some((x) => x.startsWith('Fired 20 Rounds')), robot.notes.join(' | '))
  check('it spent one engagement', asset(robot.world, 'g6')?.munitions?.[0].quantity === 180)

  // A quadcopter drops first; then, its drop gone, it won't spend itself unless a person says so.
  const drop = carry(w2, 'q8', at)
  check('a quadcopter drops and completes', drop.task.status === 'complete' && drop.notes.some((x) => x.startsWith('Dropped 1 Drop')), drop.notes.join(' | '))
  const refused = assignTask(drop.world, 'q8', at)
  const r = refused.tasks[refused.tasks.length - 1]
  check('a one-way attack nobody allowed is refused', r.status === 'rejected' && r.error?.message === 'HOTEL-8 would not come back', r.error?.message)
  check('what it would fire now is itself', munitionFor(asset(drop.world, 'q8')!)?.oneWay === true)
  const oneWay = carry(drop.world, 'q8', { ...at, oneWay: true })
  check('allowed, it is expended on the track', oneWay.task.status === 'complete' && oneWay.notes.includes(`Expended on ${target.name}`), oneWay.notes.join(' | '))
  const after = stepWorld(oneWay.world, 1)
  check('and is gone from the picture', !asset(after, 'q8'))

  // BRAVO-2 is flown by its firmware: it has no one-way to spend.
  check("BRAVO-2 carries no one-way", !asset(w2, 'a2')?.munitions?.some((m) => m.oneWay))

  // An empty asset is refused.
  const empty = { ...w2, assets: w2.assets.map((a) => (a.id === 'g6' ? { ...a, munitions: a.munitions?.map((m) => ({ ...m, quantity: 0 })) } : a)) }
  const none = assignTask(empty, 'g6', at)
  check('an asset with nothing to fire is refused', none.tasks[none.tasks.length - 1].error?.message === 'No munitions')

  // The delta wing flies sorties: deliver, home, turned round, back, deliver again.
  let deliveries = 0
  let seen = ''
  let w3 = assignTask(w2, 'a1', at)
  const sid = w3.tasks[w3.tasks.length - 1].id
  let rearmed = false
  let refusedWhileRearming = ''
  for (let s = 0; s < 1200 && deliveries < 2; s++) {
    w3 = stepWorld(w3, 1)
    const t = w3.tasks.find((x) => x.id === sid)!
    if (!isActive(t)) break
    if (t.note !== seen && t.note?.startsWith('Delivered')) deliveries++
    seen = t.note ?? ''
    const a1 = asset(w3, 'a1')!
    if (isRearming(a1, w3.time) && !refusedWhileRearming) {
      rearmed = true
      const probe = assignTask(w3, 'a1', { type: 'moveTo', point: { lat: 31.05, lon: -7.91 } })
      refusedWhileRearming = probe.tasks[probe.tasks.length - 1].error?.message ?? 'not refused'
    }
  }
  check('the delta wing delivers, is turned round at home, and delivers again', deliveries >= 2 && rearmed, `${deliveries} deliveries, rearmed ${rearmed}`)
  check('being turned round, it takes no other order', refusedWhileRearming === 'Rearming', refusedWhileRearming)
  console.log(`  strikes: robot ${robot.notes.length} notes; quadcopter dropped then expended; delta wing ${deliveries} deliveries`)
}

// --- Step 4: signals -------------------------------------------------------------------------------

{
  let w = initialWorld([])
  /** For each emitter, ticks it was keyed and in some receiver's reach, and ticks it was heard then; and when off. */
  const on = new Map<string, { inReach: number; heard: number; offHeard: number }>()
  let bearings = 0
  let within3 = 0
  const seenLines = new Set<string>()
  for (let s = 0; s < 600; s++) {
    w = stepWorld(w, 1)
    for (const c of w.contacts) {
      if (!c.emitter) continue
      const tally = on.get(c.id) ?? { inReach: 0, heard: 0, offHeard: 0 }
      const sig = w.signals.find((x) => Math.abs(x.freqMHz - c.emitter!.freqMHz) <= 0.05)
      const heardNow = sig?.lastHeard === w.time
      if (keyed(c.emitter, w.time)) {
        tally.inReach++
        if (heardNow) tally.heard++
      } else if (heardNow) tally.offHeard++
      on.set(c.id, tally)
      // Every new line: how far off the true bearing from where it was taken, in its own sigmas.
      for (const l of sig?.lines ?? []) {
        const key = `${sig!.id}:${l.assetId}:${l.at}`
        if (l.at !== w.time || seenLines.has(key)) continue
        seenLines.add(key)
        bearings++
        const truth = bearingTo(l.origin.lat, l.origin.lon, c.lat, c.lon)
        if (Math.abs(((l.bearingDeg - truth + 540) % 360) - 180) <= 3 * l.sigmaDeg) within3++
      }
    }
  }
  for (const [id, t] of on) {
    check(`${id} is heard while it transmits`, t.heard > 0, JSON.stringify(t))
    check(`${id} is never heard while silent`, t.offHeard === 0, JSON.stringify(t))
  }
  check('bearings were taken', bearings > 50, `${bearings}`)
  // 99.7% for independent draws; a receiver's errors wander together, so a run's share varies more.
  check('a bearing is within 3 sigma of the truth 98.5% of the time', within3 / Math.max(1, bearings) >= 0.985, `${within3} of ${bearings}`)
  const hidden = w.contacts.filter((c) => c.hidden).map((c) => c.id)
  check('what is only heard never becomes a track', !w.tracks.some((t) => hidden.includes(t.contactId)))
  check('a signal for each frequency', w.signals.length >= 3, w.signals.map((s) => `${s.name} ${s.freqMHz}`).join(', '))
  console.log(`  signals: ${w.signals.map((s) => `${s.name} ${s.freqMHz} MHz ${s.lines.length} lines`).join('; ')}; ${within3}/${bearings} bearings within 3σ`)
}

// --- Step 5: fixes from bearings -------------------------------------------------------------------

{
  let w = initialWorld([])
  /** For each emitter: fixes made, and how many held its true position in their 95% ellipse. */
  const fixes = new Map<string, { n: number; inside: number; size: number[] }>()
  /** Where each contact was at each second, to judge a fix by where its emitter was when its bearings were taken. */
  const was = new Map<number, Map<string, { lat: number; lon: number }>>()
  const judged = new Map<string, number>()
  for (let s = 0; s < 900; s++) {
    w = stepWorld(w, 1)
    was.set(w.time, new Map(w.contacts.map((c) => [c.id, { lat: c.lat, lon: c.lon }])))
    for (const c of w.contacts) {
      const sig = c.emitter && w.signals.find((x) => Math.abs(x.freqMHz - c.emitter!.freqMHz) <= 0.05)
      if (!sig?.fixed || sig.lat === undefined || sig.lon === undefined || !sig.uncertainty || sig.uncertaintyAt === undefined) continue
      // Each fix once, as it is made.
      if (judged.get(sig.id) === sig.uncertaintyAt) continue
      judged.set(sig.id, sig.uncertaintyAt)
      const then = was.get(sig.uncertaintyAt)?.get(c.id) ?? c
      const f = fixes.get(c.id) ?? { n: 0, inside: 0, size: [] }
      f.n++
      f.size.push(sig.uncertainty.semiMajorM)
      const north = (then.lat - sig.lat) * M_PER_DEG
      const east = (then.lon - sig.lon) * M_PER_DEG * Math.cos((sig.lat * Math.PI) / 180)
      if (separation(north, east, covOf(sig.uncertainty), { nn: 0, ne: 0, ee: 0 }) <= GATE_95) f.inside++
      fixes.set(c.id, f)
    }
  }
  const median = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)] ?? 0
  for (const [id, f] of fixes) console.log(`  ${id}: ${f.n} fixes, ${f.inside} with the truth inside, median ±${Math.round(median(f.size))} m`)
  const hiddenFixed = fixes.get('c6')
  check('the hidden transmitter is located', !!hiddenFixed && hiddenFixed.n > 5, JSON.stringify(hiddenFixed))
  // Not 95%: a fix's ellipse is a little overconfident, since in a short burst each receiver's bearing error barely
  // changes and the bearings are taken up to 5 s apart. Over five runs it held 84 to 100% (SENSOR_PICTURE_PLAN step 5).
  if (hiddenFixed) check('its fix holds it in the 95% ellipse at least 80% of the time', hiddenFixed.inside / hiddenFixed.n >= 0.8, `${hiddenFixed.inside} of ${hiddenFixed.n}`)
  const all = [...fixes.values()].reduce((a, f) => ({ n: a.n + f.n, inside: a.inside + f.inside }), { n: 0, inside: 0 })
  check('fixes overall hold the truth at least 85% of the time', all.inside / Math.max(1, all.n) >= 0.85, `${all.inside} of ${all.n}`)

  // Parallel bearings, and bearings that meet behind a receiver, fix nothing.
  const line = (assetId: string, lat: number, lon: number, bearingDeg: number) => ({ assetId, origin: { lat, lon }, bearingDeg, sigmaDeg: 3, maxRangeM: 8000, at: 0, rssiDbm: -70 })
  check('parallel bearings fix nothing', fixOf([line('a', 31.05, -7.92, 90), line('b', 31.06, -7.92, 90)]) === null)
  check('bearings meeting behind a receiver fix nothing', fixOf([line('a', 31.05, -7.92, 45), line('b', 31.05, -7.90, 135)]) === null)
  const crossing = fixOf([line('a', 31.05, -7.92, 45), line('b', 31.05, -7.90, 315)])
  check('crossing bearings fix between them, ahead of both', !!crossing && crossing.lat > 31.05 && crossing.lon > -7.92 && crossing.lon < -7.9)
}

// --- Step 6: points of interest --------------------------------------------------------------------

{
  // A run makes only a few glimpses: four runs, to have enough to judge their ellipses by.
  let w = initialWorld([])
  let made = 0
  let closed = 0
  let insideEllipse = 0
  const seen = new Set<string>()
  for (let s = 0; s < 3600; s++) {
    if (s % 900 === 0) {
      w = initialWorld([])
      seen.clear()
    }
    w = stepWorld(w, 1)
    for (const p of w.points) {
      if (seen.has(p.id)) {
        if (p.state === 'tracked' && !seen.has(`${p.id}:closed`)) {
          seen.add(`${p.id}:closed`)
          closed++
        }
        continue
      }
      seen.add(p.id)
      made++
      const c = w.contacts.find((x) => x.id === p.contactId)
      if (c && p.uncertainty) {
        const north = (c.lat - p.lat) * M_PER_DEG
        const east = (c.lon - p.lon) * M_PER_DEG * Math.cos((p.lat * Math.PI) / 180)
        if (separation(north, east, covOf(p.uncertainty), { nn: 0, ne: 0, ee: 0 }) <= GATE_95) insideEllipse++
      }
    }
  }
  console.log(`  points: ${made} glimpses, ${closed} closed as tracked, ${insideEllipse} with the contact inside their ellipse`)
  check('contacts at the edge of a sensor make points', made > 0)
  check('a glimpse is closed when a track opens on it', closed > 0)
  check('a glimpse holds its contact in its ellipse at least 85% of the time', insideEllipse / Math.max(1, made) >= 0.85, `${insideEllipse} of ${made}`)
  check('nothing only heard makes a point', !w.points.some((p) => w.contacts.find((c) => c.id === p.contactId)?.hidden))

  // An operator's mark, investigated: the asset goes there.
  const mark = markedPoint(w.points, 'poi-op', 31.06, -7.93, 'Operator', w.time)
  let m = { ...w, points: [...w.points, mark] }
  const before = asset(m, 'h7')!
  m = assignTask(m, 'h7', { type: 'investigate', trackId: mark.id, trackName: mark.name })
  for (let s = 0; s < 120; s++) m = stepWorld(m, 1)
  const after = asset(m, 'h7')!
  const order = m.tasks[m.tasks.length - 1]
  check('an asset sent to investigate a point goes there', isActive(order) && metresBetween(after.lat, after.lon, mark.lat, mark.lon) < metresBetween(before.lat, before.lon, mark.lat, mark.lon), `${order.status} ${order.error?.message ?? ''}`)
  // Dismissed, the order looking at it ends.
  m = { ...m, points: m.points.map((p) => (p.id === mark.id ? { ...p, state: 'dismissed' as const } : p)) }
  m = stepWorld(m, 1)
  const ended = m.tasks.find((t) => t.id === order.id)!
  check('dismissing a point ends the order looking at it', ended.status === 'failed' && ended.error?.message === 'Point dismissed', `${ended.status} ${ended.error?.message}`)
}

console.log(failed ? `${failed} of ${n} failed` : `ok ${n} checks`)
process.exit(failed ? 1 : 0)
