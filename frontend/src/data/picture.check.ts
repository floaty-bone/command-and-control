import { metresBetween, M_PER_DEG } from './geo'
import { initialWorld, stepWorld, type World } from './tasks'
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

console.log(failed ? `${failed} of ${n} failed` : `ok ${n} checks`)
process.exit(failed ? 1 : 0)
