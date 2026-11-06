import { evaluate } from './alerts'
import type { Asset } from './assets'
import { INITIAL_ASSETS } from '../vehicles/fleet'
import { appliesAt, expired, isInside, levelsProblem, limitsText, mergeWindows, objectiveConflict, setZoneLimits, type Zone } from './zones'

/**
 * Zones in three dimensions and time (ROUTE_PLANNING_PLAN step 1.1), checked without a browser: `npm run
 * check:zones`. The same cases as the node's `zones::applies` tests, then the pick warning and the alerts, which
 * are what an operator sees of them.
 */

declare const process: { exit(code?: number): never }

let failed = 0
let n = 0
const eq = (what: string, got: unknown, want: unknown) => {
  n++
  if (JSON.stringify(got) !== JSON.stringify(want)) {
    failed++
    console.log(`FAIL ${what}: got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`)
  }
}

// 14:00 to 16:30 on Friday 6 November 2026, local.
const at = (h: number, m: number) => new Date(2026, 10, 6, h, m).getTime() / 1000
const r12: Zone = {
  id: 'z-r12',
  name: 'R-12',
  kind: 'keepOut',
  shape: { circle: { center: { lat: 31.05, lon: -7.9 }, radiusM: 1000 } },
  floor: { m: 100, ref: 'agl' },
  ceiling: { m: 3000, ref: 'msl' },
  active: [{ start: at(14, 0), end: at(16, 30) }],
}

// The rule, as the node has it.
eq('inside its window and levels', appliesAt(r12, at(15, 0), 1000, 500), true)
eq('before its window', appliesAt(r12, at(13, 59), 1000, 500), false)
eq('at the end of its window', appliesAt(r12, at(16, 30), 1000, 500), false)
eq('above its ceiling', appliesAt(r12, at(15, 0), 3100, 500), false)
eq('below its floor over this ground', appliesAt(r12, at(15, 0), 550, 500), false)
eq('ground unknown: an AGL floor binds', appliesAt(r12, at(15, 0), 550), true)
eq('height unknown: in force binds', appliesAt(r12, at(15, 0)), true)
eq('not expired inside', expired(r12, at(15, 0)), false)
eq('expired after the last window', expired(r12, at(16, 30)), true)
eq('a zone without windows is always in force', appliesAt({ ...r12, active: undefined }, 0, 1000, 500), true)

// Overlapping windows merge, as they are saved.
eq(
  'overlapping windows merge',
  mergeWindows([
    { start: 50, end: 60 },
    { start: 10, end: 20 },
    { start: 15, end: 30 },
    { start: 30, end: 40 },
    { start: 70, end: 70 },
  ]),
  [
    { start: 10, end: 40 },
    { start: 50, end: 60 },
  ],
)
eq('saving windows merges them', setZoneLimits([r12], r12.id, { active: [{ start: 10, end: 30 }, { start: 20, end: 40 }] })[0].active, [{ start: 10, end: 40 }])

// A floor above the ceiling is refused, with the reason; different references can't be compared.
eq('inverted levels refused', levelsProblem({ m: 3000, ref: 'msl' }, { m: 1000, ref: 'msl' }), 'Floor 3,000 m is not below the ceiling 1,000 m')
eq('mixed references pass', levelsProblem({ m: 3000, ref: 'agl' }, { m: 1000, ref: 'msl' }), null)

// The hover card's line.
eq('hover line', limitsText({ ...r12, floor: undefined }, at(12, 0)), 'Active 14:00–16:30 · 0–3,000 m MSL')
eq('hover line, both references', limitsText({ ...r12, active: undefined }, at(12, 0)), '100 m AGL – 3,000 m MSL')
eq('hover line, nothing to say', limitsText({ ...r12, floor: undefined, ceiling: undefined, active: undefined }, 0), null)

// The pick warning: only zones in force on arrival, at the height it flies, count.
const inside = { lat: 31.05, lon: -7.9 }
eq('pick inside while in force', objectiveConflict([r12], inside.lat, inside.lon, at(15, 0), 1000), 'Inside keep-out R-12')
eq('pick inside, arriving before its window', objectiveConflict([r12], inside.lat, inside.lon, at(13, 0), 1000), null)
eq('pick inside, above its ceiling', objectiveConflict([r12], inside.lat, inside.lon, at(15, 0), 4000), null)
eq('pick inside, after its last window', objectiveConflict([r12], inside.lat, inside.lon, at(17, 0), 1000), null)
const area: Zone = { id: 'z-ao', name: 'AO', kind: 'keepIn', shape: { circle: { center: inside, radiusM: 5000 } }, ceiling: { m: 2000, ref: 'msl' } }
eq('pick in a keep-in, below its ceiling', objectiveConflict([area], inside.lat, inside.lon, at(15, 0), 1500), null)
eq('pick in a keep-in, above its ceiling, has left it', objectiveConflict([area], inside.lat, inside.lon, at(15, 0), 2500), 'Outside keep-in AO')

// Inside means inside its volume: under the ceiling, over the floor.
eq('inside below its ceiling', isInside(r12, { ...inside, alt: 2000 }), true)
eq('not inside above its ceiling', isInside(r12, { ...inside, alt: 5800 }), false)

// The alerts: an asset inside R-12 raises one only while it is in force and at its levels.
const a: Asset = { ...INITIAL_ASSETS[0], lat: inside.lat, lon: inside.lon, alt: 1000 }
const alerting = (asset: Asset, time: number) => evaluate([], 0, [r12], [asset], [], time).alerts.filter((x) => x.zoneId === r12.id).length
eq('alert while in force', alerting(a, at(15, 0)), 1)
eq('no alert before its window', alerting(a, at(13, 0)), 0)
eq('no alert above its ceiling', alerting({ ...a, alt: 3500 }, at(15, 0)), 0)
eq('no alert once expired', alerting(a, at(17, 0)), 0)

console.log(failed ? `${failed} of ${n} failed` : `ok ${n} checks`)
process.exit(failed ? 1 : 0)
