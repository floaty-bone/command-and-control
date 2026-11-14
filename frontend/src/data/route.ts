/**
 * What an order's route is planned for (ROUTE_PLANNING_PLAN step 1.2): a preset of the planner's settings and what
 * the operator changed from it. The table itself (units, bounds, defaults per preset, meaning) is the node's, served
 * by its `routeSettings` query, so the screen, the agent and the node read one table.
 */

/** One setting, as the node's table gives it. */
export interface RouteSetting {
  key: string
  group: 'objective' | 'limits' | 'search' | 'replan' | 'assign'
  unit: string
  kind: 'number' | 'choice' | 'list' | 'time'
  min: number
  max: number
  /** A choice's options, tightest first. */
  options: string[]
  /** The word for no value ("vehicle", "auto", "off", "none", "now"), where a setting may have none. */
  none: string
  agent: 'free' | 'tighten' | 'never'
  meaning: string
  /** Its value in each built-in preset: a number, or a choice's option (or a list's text). Absent is `none`. */
  numbers: Record<string, number>
  texts: Record<string, string>
}

export interface PresetInfo {
  id: string
  name: string
  meaning: string
}

export interface RouteTable {
  settings: RouteSetting[]
  presets: PresetInfo[]
}

/** A preset an operator saved: a built-in one with settings changed, which every node sees. */
export interface SavedPreset {
  id: string
  name: string
  /** The built-in preset it changes. */
  base: string
  settings: Record<string, number>
  choices: Record<string, string>
}

/** An order's plan: the preset it names ("auto", a built-in one or a saved one's id), and what differs from it. */
export interface Plan {
  preset: string
  settings: Record<string, number>
  choices: Record<string, string>
}

/** How the node's refusal starts when no route can fly clear of a threat's reach (`options::NO_AVOIDING_ROUTE`). */
export const NO_AVOIDING_ROUTE = 'No route avoids'
/** How the node's refusal starts when the asset doesn't hold its critical data along the route (`readiness::NOT_READY`,
 *  MESH_DATA_PLAN.md step 1): an operator may give it anyway. */
export const NOT_READY = 'Not ready:'

export const AUTO = 'auto'
/** A built-in preset's id in the rail's Settings (step 5.1): kept apart from every entity's, so selecting one never selects anything else. */
export const BUILTIN = 'route-preset:'
export const AUTO_PLAN: Plan = { preset: AUTO, settings: {}, choices: {} }

/** A setting's value: a number, a choice's option or a list's text, or null for its `none`. */
export type Value = number | string | null

/** One point of the route the asset flies, as its node planned it. */
export interface FlightPoint {
  lat: number
  lon: number
  /** Metres. */
  altM: number
  /** When it is there, ms since the epoch; 0 for unknown. */
  timeMs: number
  airspeedMps: number
  why: string
  /** Fuel (kg) or energy (Wh) left there (step 4.2). */
  fuelLeft?: number
  /** The lowest it may fly there, m MSL. */
  minSafeAltM?: number
  /** Inside a threat's reach, from here to the next point. */
  exposed?: boolean
  /** Seen by a line-of-sight threat outside its reach, from here to the next point (step 4.3). */
  visible?: boolean
}

/** What a route costs, in its vehicle's unit (kg of fuel, or Wh). */
export interface FlightCost {
  total: number
  /** By term: fuel, time, hazards, exposure, level_changes, turns. */
  terms: Record<string, number>
  timeS: number
  fuelUsed: number
  /** Percent of a full load left at B. */
  reserveAtB: number
  exposedS: number
  /** Seconds seen by a line-of-sight threat outside its reach. */
  visibleS: number
  /** The share of the time within line-of-sight threats' detection ranges the ground hides, 0–1. */
  hiddenShare: number
}

/** A limit a route is at or within 10% of (step 4.4): the setting, its value, how far off it the route stays (both in the setting's unit), and where ("at B", "legs 3–5", "SAM-1, leg 7"). */
export interface Binding {
  setting: string
  value: number
  margin: number
  where: string
}

/** A route besides the planned one: another cost index, or the direct line at its best altitude. */
export interface FlightOption {
  label: string
  /** The settings it differs in. */
  settings: Record<string, number>
  /** Absent where it has no route: the direct line closed, `note` saying by what. */
  cost?: FlightCost
  points: FlightPoint[]
  note?: string
  binding?: Binding[]
  /** Planned for an agent (step 5.2): why only a person may give it. */
  authority?: string
}

/** One setting swept (step 4.4): from, to, in `steps` values. */
export interface SweepAxis {
  setting: string
  from: number
  to: number
  steps: number
}

/** What a sweep found: the routes no other beats, then the rest (cost and settings only), each with its swept values as `settings`. */
export interface SweepResult {
  routes: FlightOption[]
  dominated: FlightOption[]
  points: number
  failed: number
  note: string
  ms: number
}

/** The most settings swept at once, and the most points a sweep plans (`c2_route::search::sweep`). */
export const MAX_AXES = 2
export const MAX_POINTS = 25

/** A new axis for a setting: half to double the value it was planned with, within the setting's bounds (its full bounds where the value is 0), 5 steps; held so the sweep stays within `MAX_POINTS`. */
export function newAxis(s: RouteSetting, used: number | undefined, others: SweepAxis[]): SweepAxis {
  const v = used ?? s.numbers.range ?? 0
  const clip = (x: number) => Math.min(s.max, Math.max(s.min, x))
  const [from, to] = v > 0 ? [clip(v / 2), clip(v * 2)] : [s.min, Math.min(s.max, s.min + 5)]
  const room = Math.floor(MAX_POINTS / Math.max(1, others.reduce((n, a) => n * a.steps, 1)))
  return { setting: s.key, from: round(from), to: round(to), steps: Math.max(1, Math.min(5, room)) }
}

const round = (x: number) => Number(x.toPrecision(3))

/**
 * A way out from an order's B, stored on it (ROUTE_PLANNING_PLAN step 4.3c): `back` home, or `lost_link` to the best
 * divert by merit. No points where none was found, `note` saying why.
 */
export interface StoredRoute {
  kind: 'back' | 'lost_link'
  /** "Home", or the divert's name. */
  to: string
  points: FlightPoint[]
  cost?: FlightCost
  note?: string
}

/** The route an order is flown along, from its node: the preset it was planned with (Auto resolved) and its points. */
/** One source's edition a plan read: "GLO-30 · EGM96 v1", revision 3, signed by gw-1. */
export interface DataUsed {
  sourceId: string
  version: string
  revision: number
  madeBy: string
}

export interface FlightRoute {
  preset: string
  points: FlightPoint[]
  modelSource: string
  /** Step 4.2: what it costs, the options beside it, and what the plan says about itself. */
  cost?: FlightCost
  options?: FlightOption[]
  note?: string
  forecastRun?: string
  /** Each versioned source's edition it was planned on (CRITICAL_DATA_PLAN.md step 2): terrain's. */
  dataUsed?: DataUsed[]
  /** When it was planned, seconds on the node's clock. */
  plannedAt?: number
  /** The numeric settings it was planned with. */
  settingsUsed?: Record<string, number>
  /** Its ways out from B (step 4.3c). */
  stored?: StoredRoute[]
  /** The limits it presses against (step 4.4). */
  binding?: Binding[]
  /** Planned for an agent (step 5.2): why only a person may give it. */
  authority?: string
}

/**
 * A better route found in flight, put to the operator (ROUTE_PLANNING_PLAN step 6.1): what it changes, what it saves
 * in one line, and its route from where the asset was. One per order, until used, rejected or withdrawn.
 */
export interface RouteProposal {
  id: string
  /** "direct", "inserted", "level", "speed" or "search". */
  kind: string
  /** "Direct to B", "2 points 3 km left". */
  label: string
  /** "6 min faster, 9% less fuel". */
  saving: string
  route: FlightRoute
  /** Found while its node heard no operator. */
  cutOff?: boolean
}

/** One thing an order's route meets ahead (ROUTE_PLANNING_PLAN step 3.4): a hard limit, never flown past, or a caution. */
export interface RouteFinding {
  id: string
  hard: boolean
  /** "Enters R-12", "Gust 19 m/s", "3 min inside T-0412's reach". */
  what: string
  /** "1,200 m · in 40 min · 12 km ahead · limit 15". */
  detail: string
}

/** What the asset's node found walking one of its orders ahead: the live one from where it is, one for later from its start. */
export interface OrderCheck {
  taskId: string
  live: boolean
  findings: RouteFinding[]
  /** What it couldn't check: "No weather yet". */
  note: string
  /** "GFS 06Z · ECMWF 00Z". */
  forecast: string
  /** How its asset stands with its data along this order's route (MESH_DATA_PLAN.md step 1). */
  ready: ReadyLine[]
}

/** One source along an order's route, as the asset's node holds it. */
export interface ReadyLine {
  sourceId: string
  name: string
  held: number
  wanted: number
  state: 'ok' | 'short' | 'old' | 'bad'
  critical: boolean
  /** A model's: "GFS"; empty for the rest. */
  model: string
  /** When the held run or edition was made: milliseconds since 1970, and seconds on the node's clock; 0 unknown. */
  madeMs: number
  madeAt: number
}

export const GROUP_LABEL: Record<RouteSetting['group'], string> = {
  objective: 'Objective',
  limits: 'Limits',
  search: 'Search',
  replan: 'Re-plan',
  assign: 'Assign',
}

/** How the preset reads in the order header: "Auto", "Contested", "Night low". */
export function presetName(id: string, table: RouteTable | null, saved: SavedPreset[]): string {
  if (id === AUTO) return 'Auto'
  return table?.presets.find((p) => p.id === id)?.name ?? saved.find((s) => s.id === id)?.name ?? id
}

/** The built-in preset a plan's values stand on. Auto is shown as Range: the node picks Contested past a threat. */
export function baseOf(plan: Plan, saved: SavedPreset[]): string {
  if (plan.preset === AUTO) return 'range'
  return saved.find((s) => s.id === plan.preset)?.base ?? plan.preset
}

/** The preset's own value for a setting, before the order's changes: the built-in one's, under a saved one's. */
export function presetValue(s: RouteSetting, plan: Plan, saved: SavedPreset[]): Value {
  const mine = saved.find((p) => p.id === plan.preset)
  if (mine) {
    if (s.key in mine.settings) return mine.settings[s.key]
    if (s.key in mine.choices) return ownText(s, mine.choices[s.key])
  }
  const base = baseOf(plan, saved)
  if (base in s.numbers) return s.numbers[base]
  if (base in s.texts) return s.texts[base]
  return null
}

/** A choice's text as a value: a number set to its `none` is none. */
const ownText = (s: RouteSetting, text: string): Value => (s.kind === 'choice' || (s.kind === 'list' && text && text !== s.none) ? text : null)

/** Whether the order changed this setting from its preset: what is lit. */
export const isChanged = (plan: Plan, key: string) => key in plan.settings || key in plan.choices

/** The value the order plans with. */
export function valueOf(s: RouteSetting, plan: Plan, saved: SavedPreset[]): Value {
  if (s.key in plan.settings) return plan.settings[s.key]
  if (s.key in plan.choices) return ownText(s, plan.choices[s.key])
  return presetValue(s, plan, saved)
}

/** The plan with one setting set; set back to the preset's own value, it is no longer a change. */
export function setValue(plan: Plan, s: RouteSetting, v: Value, saved: SavedPreset[]): Plan {
  const settings = { ...plan.settings }
  const choices = { ...plan.choices }
  delete settings[s.key]
  delete choices[s.key]
  const next = { ...plan, settings, choices }
  if (v === presetValue(s, plan, saved)) return next
  if (typeof v === 'number') settings[s.key] = v
  else if (v === null) choices[s.key] = s.none
  else choices[s.key] = v
  return next
}

/** The plan with one setting back at its preset's value: one click on a lit label. */
export function reset(plan: Plan, key: string): Plan {
  const settings = { ...plan.settings }
  const choices = { ...plan.choices }
  delete settings[key]
  delete choices[key]
  return { ...plan, settings, choices }
}

/** A plan on a new preset: what the operator changed is kept, unless it is what the new preset sets anyway. */
export function choosePreset(plan: Plan, preset: string, table: RouteTable, saved: SavedPreset[]): Plan {
  let next: Plan = { preset, settings: {}, choices: {} }
  for (const s of table.settings) if (isChanged(plan, s.key)) next = setValue(next, s, valueOf(s, plan, saved), saved)
  return next
}

/** Whether anything differs from a plain Auto order: what lights the header's tool. */
export const isSet = (plan: Plan) => plan.preset !== AUTO || Object.keys(plan.settings).length > 0 || Object.keys(plan.choices).length > 0

/** How many settings the order changes. */
export const changes = (plan: Plan) => Object.keys(plan.settings).length + Object.keys(plan.choices).length

const trim = (n: number) => (Number.isInteger(n) ? String(n) : String(Number(n.toFixed(3))))

/** "dd/mm/yyyy HH:MM", local, as the scheduler writes times. */
export function formatTime(ms: number): string {
  const d = new Date(ms)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${p(d.getDate())}/${p(d.getMonth() + 1)}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}`
}

/** Back from "dd/mm/yyyy HH:MM", local; null for anything else. */
export function parseTime(text: string): number | null {
  const m = /^\s*(\d{1,2})\/(\d{1,2})\/(\d{4})\s+(\d{1,2}):(\d{2})\s*$/.exec(text)
  if (!m) return null
  const [d, mo, y, h, mi] = m.slice(1).map(Number)
  const t = new Date(y, mo - 1, d, h, mi)
  return t.getMonth() === mo - 1 && h < 24 && mi < 60 ? t.getTime() : null
}

/** A value as the grid shows it, without its unit: "300", "trace", "vehicle", "1500, 3000". */
export function formatValue(s: RouteSetting, v: Value): string {
  if (v === null) return s.none
  if (typeof v === 'number') return s.kind === 'time' ? formatTime(v) : trim(v)
  if (s.kind === 'list') return v.split(',').map((x) => x.trim()).filter(Boolean).join(', ')
  return v.replace(/_/g, ' ')
}

/**
 * What the operator typed, as a value; or why it can't be. A number within the bounds, the setting's word for none
 * where it has one, a choice's option, a list of numbers, or a time as the scheduler writes it.
 */
export function parseValue(s: RouteSetting, text: string): { value: Value } | { error: string } {
  const t = text.trim()
  if (s.none && (t === '' || t.toLowerCase() === s.none)) return { value: null }
  const bounds = `${trim(s.min)}–${trim(s.max)}${s.unit ? ` ${s.unit}` : ''}`
  if (s.kind === 'choice') {
    const option = s.options.find((o) => o === t.toLowerCase().replace(/ /g, '_'))
    return option ? { value: option } : { error: `One of ${s.options.map((o) => o.replace(/_/g, ' ')).join(', ')}` }
  }
  if (s.kind === 'time') {
    const ms = parseTime(t)
    return ms === null ? { error: 'dd/mm/yyyy HH:MM' } : { value: ms }
  }
  if (s.kind === 'list') {
    const parts = t.split(',').map((x) => x.trim()).filter(Boolean)
    const nums = parts.map(Number)
    if (!parts.length || nums.some((n) => !Number.isFinite(n) || n < s.min || n > s.max)) return { error: `Numbers within ${bounds}, by commas` }
    return { value: nums.map(trim).join(',') }
  }
  const n = Number(t)
  if (t === '' || !Number.isFinite(n)) return { error: s.none ? `A number, or ${s.none}` : 'A number' }
  if (n < s.min || n > s.max) return { error: `Within ${bounds}` }
  return { value: n }
}

/** What a hover on a label says: its meaning, its bounds, and who may change it. */
export function settingHint(s: RouteSetting): string {
  const bounds =
    s.kind === 'number' ? ` · ${trim(s.min)}–${trim(s.max)}${s.unit ? ` ${s.unit}` : ''}${s.none ? ` or ${s.none}` : ''}` : s.kind === 'choice' ? ` · ${s.options.map((o) => o.replace(/_/g, ' ')).join(', ')}` : ''
  const agent = s.agent === 'never' ? ' · a person’s alone' : s.agent === 'tighten' ? ' · the agent may only tighten it' : ''
  return `${s.meaning}${bounds}${agent}`
}

/**
 * What an asset's model fills in the settings it limits (ROUTE_PLANNING_PLAN step 5.1), from its node's Performance:
 * its own value by key, a number or a choice's option. A setting left at `vehicle` is planned with it.
 */
export type VehicleFill = Record<string, number | string>

/** The model's own value for a setting left to the vehicle, where it is known; undefined otherwise. */
export function filledBy(s: RouteSetting, v: Value, vehicle: VehicleFill | null | undefined): number | string | undefined {
  if (v !== null || s.none !== 'vehicle' || !vehicle) return undefined
  return vehicle[s.key]
}

/**
 * A saved preset as a plan on its built-in base (step 5.1): what it sets is what the plan changes, so the grid's lit
 * labels, their reset and `setValue` work on it as they do on an order's.
 */
export const presetPlan = (p: SavedPreset): Plan => ({ preset: p.base, settings: { ...p.settings }, choices: { ...p.choices } })

/** The saved preset with what the grid made of its plan: its base and its changes. */
export const withPlan = (p: SavedPreset, plan: Plan): SavedPreset => ({ ...p, base: plan.preset, settings: { ...plan.settings }, choices: { ...plan.choices } })

/** A name not yet taken: "Range copy", then "Range copy 2". */
export function copyName(name: string, taken: string[]): string {
  const stem = `${name} copy`
  if (!taken.includes(stem)) return stem
  let n = 2
  while (taken.includes(`${stem} ${n}`)) n++
  return `${stem} ${n}`
}

/** An editable copy of a preset, built-in or saved: the same base and changes under a new id and name. */
export function duplicate(of: { name: string; base: string; settings: Record<string, number>; choices: Record<string, string> }, id: string, taken: string[]): SavedPreset {
  return { id, name: copyName(of.name, taken), base: of.base, settings: { ...of.settings }, choices: { ...of.choices } }
}

/** The plan an order starts with once its preset is gone: a saved preset deleted elsewhere falls back to Auto. */
export function planStanding(plan: Plan, table: RouteTable | null, saved: SavedPreset[]): Plan {
  if (plan.preset === AUTO || !table || table.presets.some((p) => p.id === plan.preset) || saved.some((p) => p.id === plan.preset)) return plan
  return { ...plan, preset: AUTO }
}
