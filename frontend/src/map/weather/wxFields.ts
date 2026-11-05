import type { WxReader } from './wxData'

/**
 * The model layers the map can draw, ForeFlight's and Garmin Pilot's set (WEATHER_PLAN.md, *The layers*): wind as
 * moving streaks, and one field at a time: temperature as a heatmap, cloud at the height as SCT / BKN / OVC, icing
 * and turbulence (in EDR) as light / moderate / severe, the freezing level by height. Each class is a flat quiet
 * fill with a hairline where it changes (`wxShader.ts`). What is fine to fly in is left clear, so the map under it
 * still reads, and only what is bad reaches the caution and warning colours. Rain, cloud base, visibility and CAPE
 * aren't drawn: radar, lightning and the surface readout answer those with what is observed.
 */

export type FieldId = 'radar' | 'tops' | 'temperature' | 'clouds' | 'icing' | 'turbulence' | 'freezing'

/** RGBA, 0–255. */
export type Rgba = [number, number, number, number]

export interface FieldDef {
  id: FieldId
  label: string
  /** The value at a point and height (0 for the surface), in `unit`; NaN where not held. */
  value: (f: WxReader, lat: number, lon: number, altM: number) => number
  /** How a value is scaled to the pictures' 0–1: between `lo` and `hi`, on a log scale when `log`. */
  scale: { lo: number; hi: number; log?: boolean }
  /** Where the classes change, ascending, at most four; and each class's fill, one more than the stops. */
  stops: number[]
  fills: Rgba[]
  /** Each class's name in the legend; '' for one left clear. */
  names: string[]
  /** Isolines every this many units, for a field read by its lines (temperature, the freezing level). */
  iso?: number
  /**
   * A heatmap instead of classes: colours at values, smooth between them (each with its own opacity), and the
   * values the legend's bar names, evenly spaced from its first to its last. `stops` then mark only the key lines.
   */
  ramp?: { at: number; rgba: Rgba }[]
  rampLegend?: number[]
  /** How strongly a class edge is drawn, 0–1, and in what colour. */
  edge: number
  edgeColor?: [number, number, number]
  unit: string
  /** Derived from the model's fields rather than forecast as such: said beside it. */
  derived?: boolean
  /** The field of a tile it is read from, to tell whether a model carries it; alternatives split by '|'. */
  needs: string
  /** Every field of a tile its value reads: all that is fetched and decoded while it is drawn. */
  reads: string[]
  /** A value as the readout at the pointer writes it: "18.4 °C", "6.2 km". */
  text: (v: number) => string
}

const CLEAR: Rgba = [0, 0, 0, 0]
/** The interface's own: --caution, --warning, and the quiet light grey. */
const CAUTION: [number, number, number] = [255, 159, 10]
const WARNING: [number, number, number] = [255, 69, 58]
const LIGHT: [number, number, number] = [228, 228, 234]

const K = 273.15
const SEVERITY = ['', 'Light', 'Moderate', 'Severe']
const SEVERITY_FILLS: Rgba[] = [CLEAR, [...LIGHT, 34], [...CAUTION, 56], [...WARNING, 80]]

export const FIELDS: FieldDef[] = [
  {
    id: 'radar',
    needs: 'dbz',
    reads: ['dbz'],
    label: 'Radar',
    // What is falling now: MRMS over the US, OPERA over Europe, H SAF's satellite estimate where no radar reaches.
    value: (f, lat, lon) => f.value('dbz', lat, lon, 0),
    scale: { lo: 0, hi: 75 },
    // The ramp every pilot reads (green, yellow, red, magenta), muted to the map's strength; clear under 10 dBZ.
    ramp: [
      { at: 9, rgba: [70, 150, 90, 0] },
      { at: 12, rgba: [70, 150, 90, 95] },
      { at: 20, rgba: [70, 165, 85, 135] },
      { at: 30, rgba: [64, 140, 64, 160] },
      { at: 36, rgba: [214, 196, 70, 175] },
      { at: 42, rgba: [226, 146, 56, 185] },
      { at: 48, rgba: [214, 72, 60, 195] },
      { at: 55, rgba: [176, 50, 70, 205] },
      { at: 62, rgba: [186, 84, 196, 215] },
    ],
    rampLegend: [10, 30, 50, 70],
    stops: [],
    fills: [CLEAR],
    names: [],
    text: (v) => `${Math.round(v)} dBZ`,
    edge: 0,
    unit: 'dBZ',
  },
  {
    id: 'tops',
    needs: 'etop|ctop',
    reads: ['etop', 'ctop'],
    label: 'Tops',
    // How high the weather reaches (WEATHER_PLAN.md step 4): the storms' echo tops where MRMS sees them (the US), the
    // model's cloud tops elsewhere. A heatmap in flight levels, quiet low down and clearer as it climbs past where
    // we fly, so towering cells stand out without the alert colours.
    value: (f, lat, lon) => {
      const e = f.value('etop', lat, lon, 0)
      if (!Number.isNaN(e)) return e > 0 ? e : NaN
      return f.value('ctop', lat, lon, 0)
    },
    scale: { lo: 0, hi: 15000 },
    ramp: [
      { at: 1500, rgba: [150, 160, 176, 0] },
      { at: 3000, rgba: [150, 160, 176, 60] },
      { at: 6000, rgba: [120, 150, 200, 95] },
      { at: 9000, rgba: [120, 120, 210, 125] },
      { at: 12000, rgba: [170, 110, 210, 150] },
      { at: 15000, rgba: [230, 230, 240, 170] },
    ],
    rampLegend: [3000, 6000, 9000, 12000],
    stops: [],
    fills: [CLEAR],
    names: [],
    text: (v) => `FL${String(Math.round(v / 0.3048 / 100)).padStart(3, '0')}`,
    edge: 0,
    unit: 'm',
  },
  {
    id: 'temperature',
    needs: 't2',
    reads: ['t', 't2'],
    label: 'Temperature',
    value: (f, lat, lon, alt) => (alt > 0 ? f.value('t', lat, lon, alt) : f.value('t2', lat, lon, 0)) - K,
    scale: { lo: -60, hi: 50 },
    // A heatmap, read at a glance: violet and blue below freezing, through teal and green to a muted ochre and
    // brown when hot, never the interface's caution orange or warning red, so heat can't be read as an alert. The
    // 0 °C line, where icing starts, is drawn crisp over it.
    // A new hue every 5 °C, so a few degrees across a valley show; each step a clear move round the wheel at the
    // same quiet strength, from violet through blue, cyan, teal, green, olive, ochre to a muted brick.
    ramp: [
      { at: -40, rgba: [150, 110, 200, 135] },
      { at: -30, rgba: [118, 92, 196, 135] },
      { at: -20, rgba: [84, 92, 204, 135] },
      { at: -15, rgba: [70, 112, 214, 135] },
      { at: -10, rgba: [64, 138, 222, 135] },
      { at: -5, rgba: [68, 166, 222, 135] },
      { at: 0, rgba: [84, 190, 210, 135] },
      { at: 5, rgba: [80, 186, 170, 135] },
      { at: 10, rgba: [88, 182, 128, 135] },
      { at: 15, rgba: [128, 188, 100, 135] },
      { at: 20, rgba: [176, 194, 92, 135] },
      { at: 25, rgba: [212, 190, 96, 135] },
      { at: 30, rgba: [218, 160, 96, 135] },
      { at: 35, rgba: [206, 128, 98, 140] },
      { at: 40, rgba: [184, 100, 104, 145] },
      { at: 45, rgba: [150, 80, 110, 150] },
    ],
    rampLegend: [-20, 0, 20, 40],
    stops: [0],
    fills: [CLEAR, CLEAR],
    names: [],
    text: (v) => `${v.toFixed(1).replace('-', '−')} °C`,
    edge: 0.6,
    unit: '°C',
  },
  {
    id: 'clouds',
    needs: 'cc|tcc',
    reads: ['cc', 'tcc', 'rh'],
    label: 'Clouds',
    // As ForeFlight's Clouds layer: the model's cover at the height chosen; at the surface, the total. A model that
    // gives no cloud on its levels (ECMWF's open data) has it worked out from humidity, as the gateway now does.
    value: (f, lat, lon, alt) => {
      if (alt <= 0) return f.value('tcc', lat, lon, 0)
      const cc = f.value('cc', lat, lon, alt)
      return Number.isNaN(cc) ? cloudOfRh(f.value('rh', lat, lon, alt), cloudRhAt(alt)) : cc
    },
    scale: { lo: 0, hi: 100 },
    // In colour, as Garmin and the weather apps draw cloud cover: clear below a few tenths, then pale cyan through
    // sky blue and blue to a deep violet where it is overcast, so cover reads at a glance over the dark map.
    ramp: [
      { at: 12, rgba: [150, 214, 240, 0] },
      { at: 25, rgba: [150, 214, 240, 70] },
      { at: 50, rgba: [96, 170, 236, 110] },
      { at: 75, rgba: [72, 116, 222, 145] },
      { at: 100, rgba: [116, 84, 204, 175] },
    ],
    rampLegend: [25, 50, 75, 100],
    // Oktas, drawn as hairlines where the class changes: FEW below 3/8, SCT 3–4, BKN 5–7, OVC 8.
    stops: [31.25, 56.25, 93.75],
    fills: [CLEAR, CLEAR, CLEAR, CLEAR],
    // The colour bar is the legend; the class is in the readout.
    names: [],
    text: (v) => {
      const cls = v >= 93.75 ? 'OVC' : v >= 56.25 ? 'BKN' : v >= 31.25 ? 'SCT' : v >= 12.5 ? 'FEW' : 'clear'
      return `${Math.round(v)} % · ${cls}`
    },
    edge: 0.25,
    unit: '',
  },
  {
    id: 'icing',
    needs: 'ice',
    reads: ['ice'],
    label: 'Icing',
    value: (f, lat, lon, alt) => f.value('ice', lat, lon, Math.max(alt, 1)),
    scale: { lo: 0, hi: 3 },
    stops: [0.5, 1.5, 2.5],
    fills: SEVERITY_FILLS,
    names: SEVERITY,
    text: (v) => SEVERITY[Math.round(v)] || 'None',
    edge: 0.4,
    unit: '',
    derived: true,
  },
  {
    id: 'turbulence',
    needs: 'edr|turb',
    reads: ['edr', 'turb'],
    label: 'Turbulence',
    // In EDR, as GTG and ForeFlight grade it: light from 0.15, moderate 0.22, severe 0.34.
    value: (f, lat, lon, alt) => {
      const a = Math.max(alt, 1)
      const edr = f.value('edr', lat, lon, a)
      return Number.isNaN(edr) ? edrOfIndex(f.value('turb', lat, lon, a)) : edr
    },
    scale: { lo: 0, hi: 0.6 },
    stops: [0.15, 0.22, 0.34],
    fills: SEVERITY_FILLS,
    names: SEVERITY,
    text: (v) => `EDR ${v.toFixed(2)}`,
    edge: 0.4,
    unit: '',
    derived: true,
  },
  {
    id: 'freezing',
    needs: 'frz',
    reads: ['frz'],
    label: 'Freezing level',
    value: (f, lat, lon) => f.value('frz', lat, lon, 0),
    scale: { lo: 0, hi: 6000 },
    // A heatmap by height: icy at the ground, fading out as the freezing level rises past where we fly, with a
    // line every 500 m to read it by.
    ramp: [
      { at: 0, rgba: [210, 228, 250, 130] },
      { at: 1000, rgba: [140, 186, 240, 115] },
      { at: 2500, rgba: [92, 150, 214, 90] },
      { at: 4000, rgba: [80, 130, 180, 50] },
      { at: 5000, rgba: [80, 130, 180, 0] },
    ],
    rampLegend: [0, 2000, 4000],
    stops: [],
    fills: [CLEAR],
    names: [],
    text: (v) => metres(v),
    iso: 500,
    edge: 0,
    unit: 'm',
  },
]

/** Whether a model's fields carry what a layer needs (any of its alternatives). */
export const carries = (fields: { has: (f: string) => boolean } | string[], needs: string): boolean =>
  needs.split('|').some((n) => (Array.isArray(fields) ? fields.includes(n) : fields.has(n)))

/**
 * The humidity cloud starts to form at, by height: the gateway's table by pressure level
 * (`c2_wx::derive::CLOUD_RH`), at each level's height in the standard atmosphere. For tiles from before it.
 */
const CLOUD_RH: [number, number][] = [
  [110, 0.98], [760, 0.95], [1460, 0.93], [3010, 0.89], [4210, 0.87], [5570, 0.91], [7190, 0.93], [9160, 0.9], [10360, 0.9], [11790, 0.91],
]
function cloudRhAt(altM: number): number {
  if (altM <= CLOUD_RH[0][0]) return CLOUD_RH[0][1]
  for (let k = 1; k < CLOUD_RH.length; k++) {
    const [z1, r1] = CLOUD_RH[k]
    if (altM <= z1) {
      const [z0, r0] = CLOUD_RH[k - 1]
      return r0 + ((r1 - r0) * (altM - z0)) / (z1 - z0)
    }
  }
  return CLOUD_RH[CLOUD_RH.length - 1][1]
}

/** Cloud cover, %, from relative humidity, %: Sundqvist's scheme, as `c2_wx::derive::cloud_of_rh`. */
function cloudOfRh(rh: number, critical: number): number {
  if (Number.isNaN(rh)) return NaN
  const r = Math.min(rh / 100, 1)
  return r <= critical ? 0 : 100 * (1 - Math.sqrt(Math.max(0, (1 - r) / (1 - critical))))
}

/**
 * EDR from Ellrod's index (×1e-7 s⁻²), on GTG's calibration through its thresholds: 4 light (0.15), 8 moderate,
 * 12 severe (0.34). The same curve as the gateway's (`c2_wx::derive::edr_of_index`), for tiles from before it.
 */
export function edrOfIndex(ti: number): number {
  if (!Number.isFinite(ti) || ti <= 0) return Number.isNaN(ti) ? NaN : 0
  return 0.15 * Math.pow(ti / 4, 0.745)
}

export const fieldById = (id: string | null): FieldDef | undefined => FIELDS.find((f) => f.id === id)

const metres = (v: number) => `${(Math.round(v / 10) * 10).toLocaleString('en-GB')} m`

/** The class a value falls in, by name; '' for one left clear or a heatmap. */
export function classOf(def: FieldDef, v: number): string {
  let k = 0
  while (k < def.stops.length && v >= def.stops[k]) k++
  return def.names[k] ?? ''
}

/** A value on the pictures' 0–1 scale; NaN stays NaN. */
export function scaled(def: FieldDef, v: number): number {
  const { lo, hi, log } = def.scale
  const t = log ? Math.log(Math.max(v, lo * 1e-3) / lo) / Math.log(hi / lo) : (v - lo) / (hi - lo)
  return Math.min(1, Math.max(0, t))
}

/** A heatmap's colour at a value: straight between its two stops round it. */
export function rampAt(def: FieldDef, v: number): Rgba {
  const r = def.ramp ?? []
  if (!r.length) return CLEAR
  if (v <= r[0].at) return r[0].rgba
  for (let k = 1; k < r.length; k++) {
    if (v <= r[k].at) {
      const t = (v - r[k - 1].at) / (r[k].at - r[k - 1].at)
      return r[k].rgba.map((c, i) => Math.round(r[k - 1].rgba[i] + (c - r[k - 1].rgba[i]) * t)) as Rgba
    }
  }
  return r[r.length - 1].rgba
}

/** Wind at a point and height, m/s: east and north. */
/** The fields of a tile wind reads, aloft and at the surface. */
export const WIND_READS = ['u', 'v', 'u10', 'v10']

export function windAt(f: WxReader, lat: number, lon: number, altM: number): [number, number] {
  if (altM > 0) return [f.value('u', lat, lon, altM), f.value('v', lat, lon, altM)]
  return [f.value('u10', lat, lon, 0), f.value('v10', lat, lon, 0)]
}

/** The heights the map can show weather at, metres above sea level; 0 is the surface. */
export const LEVELS: { m: number; label: string }[] = [
  { m: 0, label: 'Surface' },
  { m: 500, label: '500 m' },
  { m: 1000, label: '1,000 m' },
  { m: 1500, label: '1,500 m' },
  { m: 2000, label: '2,000 m' },
  { m: 3000, label: '3,000 m' },
  { m: 3048, label: 'FL100' },
  { m: 4572, label: 'FL150' },
  { m: 6096, label: 'FL200' },
  { m: 9144, label: 'FL300' },
]

/** The models that give cloud on their levels; for the rest it is worked out from humidity (`c2_wx::derive`). */
const LEVEL_CLOUD_MODELS = ['GFS']

/** Whether a field changes with the height chosen: radar and the freezing level are the same at every altitude. */
export const usesLevel = (def: FieldDef | undefined) => !!def && def.id !== 'radar' && def.id !== 'freezing'

/**
 * What is drawn, in the few words the legend names it by, so the height and time are never guessed at: cloud at
 * the surface is the cover at any height, temperature there is the air's at 2 m, radar is what was observed only
 * near its picture's time and the model's forecast radar beyond it.
 */
export function describe(def: FieldDef, levelM: number, at: { model: string; timeMs: number; observedMs: number | null }): { name: string; detail: string } {
  const h = LEVELS.find((l) => l.m === levelM)?.label ?? `${levelM.toLocaleString('en-GB')} m`
  const hhmm = (ms: number) => {
    const d = new Date(ms)
    return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  }
  switch (def.id) {
    case 'radar':
      return at.observedMs !== null && Math.abs(at.timeMs - at.observedMs) <= 60 * 60_000
        ? { name: 'Radar', detail: `observed ${hhmm(at.observedMs)}` }
        : { name: 'Radar', detail: `forecast · ${at.model}` }
    case 'clouds':
      if (levelM <= 0) return { name: 'Cloud cover', detail: 'any height' }
      return { name: `Clouds at ${h}`, detail: LEVEL_CLOUD_MODELS.includes(at.model) ? '' : 'from humidity' }
    case 'temperature':
      return levelM <= 0 ? { name: 'Temperature', detail: '2 m above ground' } : { name: `Temperature at ${h}`, detail: '' }
    case 'freezing':
      return { name: 'Freezing level', detail: 'height of 0 °C' }
    default:
      return { name: levelM <= 0 ? `${def.label} near the ground` : `${def.label} at ${h}`, detail: def.derived ? 'derived' : '' }
  }
}
