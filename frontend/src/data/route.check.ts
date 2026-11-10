/**
 * The route settings grid's rules, run headless: `npm run check:route`. A changed value is lit and one click on its
 * label resets it; setting a value back to the preset's is no change; a new preset keeps what was changed; values
 * typed are read against the setting's kind and bounds. The table is a slice of the node's (`c2-route` settings.rs).
 */
import {
  AUTO_PLAN,
  choosePreset,
  formatValue,
  isChanged,
  isSet,
  parseTime,
  parseValue,
  presetValue,
  reset,
  setValue,
  valueOf,
  type RouteSetting,
  type RouteTable,
  type SavedPreset,
  copyName,
  duplicate,
  filledBy,
  planStanding,
  presetPlan,
  withPlan,
  changes,
} from './route'
import { assignTask, initialWorld, stepWorld } from './tasks'
import { metresBetween, KNOT_MS } from './geo'

const setting = (s: Partial<RouteSetting> & Pick<RouteSetting, 'key'>): RouteSetting => ({
  group: 'limits',
  unit: '',
  kind: 'number',
  min: 0,
  max: 1000,
  options: [],
  none: '',
  agent: 'tighten',
  meaning: '',
  numbers: {},
  texts: {},
  ...s,
})

const floor = setting({ key: 'floor', unit: 'm AGL', max: 5000, numbers: { range: 300, fastest: 300, contested: 60, contested_low: 30 } })
const divert = setting({ key: 'max_time_to_divert', unit: 'min', min: 5, max: 600, none: 'off', numbers: { range: 30, fastest: 30 } })
const icing = setting({ key: 'icing_tolerance', kind: 'choice', options: ['none', 'trace', 'light', 'moderate'], texts: { range: 'none', fastest: 'none', contested: 'none', contested_low: 'none' } })
const bands = setting({ key: 'bands', kind: 'list', unit: 'm MSL', max: 20000, none: 'none' })
const arrive = setting({ key: 'arrive_at', kind: 'time', max: 4.1e12, none: 'none', agent: 'free' })
const table: RouteTable = {
  settings: [floor, divert, icing, bands, arrive],
  presets: [
    { id: 'range', name: 'Range', meaning: '' },
    { id: 'contested', name: 'Contested', meaning: '' },
  ],
}
const saved: SavedPreset[] = [{ id: 'preset-1', name: 'Night low', base: 'contested', settings: { floor: 45 }, choices: { max_time_to_divert: 'off' } }]

let failed = 0
const expect = (what: string, ok: boolean, got?: unknown) => {
  if (!ok) {
    failed++
    console.log(`FAIL ${what}${got === undefined ? '' : `: ${JSON.stringify(got)}`}`)
  }
}

// Auto stands on Range's values, and nothing is lit.
expect('auto floor', valueOf(floor, AUTO_PLAN, []) === 300)
expect('auto unlit', !isChanged(AUTO_PLAN, 'floor') && !isSet(AUTO_PLAN))

// A value changed is lit; a click on its label puts it back.
let p = setValue(AUTO_PLAN, floor, 150, [])
expect('changed lit', isChanged(p, 'floor') && valueOf(floor, p, []) === 150 && isSet(p), p)
p = reset(p, 'floor')
expect('reset unlit', !isChanged(p, 'floor') && valueOf(floor, p, []) === 300 && !isSet(p), p)

// Set back to the preset's own value by hand, it is no longer a change.
p = setValue(setValue(AUTO_PLAN, floor, 150, []), floor, 300, [])
expect('back to preset unlit', !isChanged(p, 'floor'), p)

// A number set to its word for none travels as a choice; a choice and a list as text.
p = setValue(AUTO_PLAN, divert, null, [])
expect('none as a choice', p.choices.max_time_to_divert === 'off' && valueOf(divert, p, []) === null && formatValue(divert, null) === 'off', p)
p = setValue(p, icing, 'trace', [])
p = setValue(p, bands, '1500,3000', [])
expect('choice and list', p.choices.icing_tolerance === 'trace' && formatValue(bands, valueOf(bands, p, [])) === '1500, 3000', p)

// A new preset keeps what was changed, unless the new preset sets it anyway.
p = choosePreset(setValue(AUTO_PLAN, floor, 60, []), 'contested', table, [])
expect('preset absorbs its own value', p.preset === 'contested' && !isChanged(p, 'floor'), p)
p = choosePreset(setValue(AUTO_PLAN, floor, 150, []), 'contested', table, [])
expect('preset keeps a change', isChanged(p, 'floor') && valueOf(floor, p, []) === 150, p)

// A saved preset's own values stand over its base's, and an order's over those.
const night = { preset: 'preset-1', settings: {}, choices: {} }
expect('saved preset', presetValue(floor, night, saved) === 45 && valueOf(divert, night, saved) === null && valueOf(icing, night, saved) === 'none')
p = setValue(night, floor, 45, saved)
expect('saved preset own value unlit', !isChanged(p, 'floor'), p)

// Typed values are read against the kind and bounds.
const read = (s: RouteSetting, t: string) => parseValue(s, t)
expect('number', JSON.stringify(read(floor, ' 120 ')) === '{"value":120}')
const over = read(floor, '9000')
expect('out of bounds', 'error' in over && over.error === 'Within 0–5000 m AGL', over)
expect('not a number', 'error' in read(floor, 'low'))
expect('none word', JSON.stringify(read(divert, 'OFF')) === '{"value":null}')
expect('no none for floor', 'error' in read(floor, ''))
expect('choice', JSON.stringify(read(icing, 'Light')) === '{"value":"light"}' && 'error' in read(icing, 'heavy'))
expect('list', JSON.stringify(read(bands, '1500, 3000')) === '{"value":"1500,3000"}' && 'error' in read(bands, '1500, x'))
const at = parseTime('06/11/2026 14:30')
expect('time', at !== null && new Date(at).getHours() === 14 && formatValue(arrive, at) === '06/11/2026 14:30', at)
expect('bad time', parseTime('31/02/2026 14:30') === null && parseTime('06/11/2026 25:00') === null)

// The simulator flies a route from its node point by point, at each point's altitude and airspeed: ALPHA-1 dog-legs
// north then west, climbing 300 m, at 50 m/s rather than its own cruise.
{
  let w = initialWorld([])
  const a1 = w.assets.find((a) => a.id === 'a1')!
  const corner = { lat: a1.lat + 0.02, lon: a1.lon }
  const end = { lat: a1.lat + 0.02, lon: a1.lon - 0.02 }
  w = assignTask(w, 'a1', { type: 'moveTo', point: end })
  const id = w.tasks[w.tasks.length - 1].id
  const flight = {
    preset: 'range',
    modelSource: '',
    points: [
      { lat: a1.lat, lon: a1.lon, altM: a1.alt, timeMs: 0, airspeedMps: 50, why: '' },
      { lat: corner.lat, lon: corner.lon, altM: a1.alt + 300, timeMs: 0, airspeedMps: 50, why: '' },
      { lat: end.lat, lon: end.lon, altM: a1.alt + 300, timeMs: 0, airspeedMps: 50, why: '' },
    ],
  }
  w = { ...w, tasks: w.tasks.map((t) => (t.id === id ? { ...t, flight } : t)) }
  let nearCorner = Infinity
  const speeds = new Set<number>()
  for (let i = 0; i < 600 && w.tasks.find((t) => t.id === id)?.status !== 'complete'; i++) {
    w = stepWorld(w, 1)
    const a = w.assets.find((x) => x.id === 'a1')!
    nearCorner = Math.min(nearCorner, metresBetween(a.lat, a.lon, corner.lat, corner.lon))
    // From the first tick it flies the route; the tick the handshake ends it still flies its last order's speed.
    if (w.tasks.find((t) => t.id === id)?.flightIndex !== undefined) speeds.add(Math.round(a.speed * KNOT_MS))
  }
  const a = w.assets.find((x) => x.id === 'a1')!
  const t = w.tasks.find((x) => x.id === id)!
  expect('route flown to its end', t.status === 'complete' && metresBetween(a.lat, a.lon, end.lat, end.lon) < 300, { status: t.status, m: metresBetween(a.lat, a.lon, end.lat, end.lon) })
  expect('through the corner', nearCorner < 250, nearCorner)
  expect('at its altitude', Math.abs(a.alt - (a1.alt + 300)) < 1, a.alt)
  expect('at its airspeed', speeds.size === 1 && speeds.has(50), [...speeds])
}

// Step 5.1: a saved preset edited as a plan on its base; Duplicate; a deleted preset; the vehicle's fill.
{
  const night = saved[0]
  const p = presetPlan(night)
  expect('saved preset lit where it differs from its base', isChanged(p, 'floor') && !isChanged(p, 'icing_tolerance') && changes(p) === 2, p)
  expect('its value is its own', valueOf(floor, p, []) === 45 && presetValue(floor, p, []) === 60, valueOf(floor, p, []))
  const back = withPlan(night, reset(p, 'floor'))
  expect('reset on a saved preset drops the change', !('floor' in back.settings) && back.base === 'contested' && back.name === 'Night low', back)
  const same = withPlan(night, setValue(p, floor, 60, []))
  expect("set to its base's value is no change", !('floor' in same.settings), same.settings)
  const rebased = withPlan(night, choosePreset(p, 'range', table, []))
  expect('a new base keeps its changes', rebased.base === 'range' && rebased.settings.floor === 45, rebased)
  const copy = duplicate(night, 'preset-2', ['Night low'])
  expect('duplicate copies base and changes', copy.id === 'preset-2' && copy.name === 'Night low copy' && copy.base === 'contested' && copy.settings.floor === 45 && copy.settings !== night.settings, copy)
  expect('copy names not taken', copyName('Range', ['Range copy', 'Range copy 2']) === 'Range copy 3', copyName('Range', ['Range copy', 'Range copy 2']))
  const builtinCopy = duplicate({ name: 'Contested', base: 'contested', settings: {}, choices: {} }, 'preset-3', [])
  expect('a built-in copied stands on it', builtinCopy.base === 'contested' && changes(presetPlan(builtinCopy)) === 0, builtinCopy)
  const onNight = { ...AUTO_PLAN, preset: 'preset-1', settings: { floor: 50 } }
  expect('a plan on a standing preset stays', planStanding(onNight, table, saved) === onNight)
  const gone = planStanding(onNight, table, [])
  expect('a deleted preset goes back to Auto, keeping the changes', gone.preset === 'auto' && gone.settings.floor === 50, gone)
  expect('built-in plan stays', planStanding({ ...AUTO_PLAN, preset: 'contested' }, table, []).preset === 'contested')
  const ceiling = setting({ key: 'ceiling', unit: 'm MSL', max: 20000, none: 'vehicle' })
  expect("the vehicle's ceiling fills a none", filledBy(ceiling, null, { ceiling: 6000 }) === 6000)
  expect('a set ceiling is its own', filledBy(ceiling, 3000, { ceiling: 6000 }) === undefined)
  expect('no model, no fill', filledBy(ceiling, null, null) === undefined && filledBy(divert, null, { max_time_to_divert: 9 }) === undefined)
}

if (failed) throw new Error(`${failed} route grid checks failed`)
console.log('Route grid: lit, reset, presets and typed values as they should be; the simulator flies a route as given')
