import type { WxFrame } from './wxData'

/**
 * The weather the map can draw (WEATHER_PLAN.md step 2): wind as moving streaks, and one field at a time in the
 * classes a crew reads it in, each class a flat quiet fill with a hairline where it changes (`wxShader.ts`): cloud
 * as SCT / BKN / OVC, ceiling and visibility as MVFR / IFR / LIFR, icing and turbulence as light / moderate /
 * severe, temperature in bands with isotherms every 5 °C. What is fine to fly in is left clear, so the map under it
 * still reads, and only what is bad reaches the caution and warning colours.
 */

export type FieldId = 'clouds' | 'rain' | 'ceiling' | 'visibility' | 'icing' | 'turbulence' | 'storms' | 'temperature' | 'freezing'

/** RGBA, 0–255. */
export type Rgba = [number, number, number, number]

export interface FieldDef {
  id: FieldId
  label: string
  /** The value at a point and height (0 for the surface), in `unit`; NaN where not held. */
  value: (f: WxFrame, lat: number, lon: number, altM: number) => number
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
  /** The field of a tile it is read from, to tell whether a model carries it. */
  needs: string
}

const CLEAR: Rgba = [0, 0, 0, 0]
/** The interface's own: --caution, --warning, and the quiet light grey. */
const CAUTION: [number, number, number] = [255, 159, 10]
const WARNING: [number, number, number] = [255, 69, 58]
const LIGHT: [number, number, number] = [228, 228, 234]
const COOL: [number, number, number] = [120, 168, 240]

const K = 273.15
/** Aviation's flight-rule limits: ceiling 500, 1,000 and 3,000 ft; visibility 1, 3 and 5 statute miles. */
const FT = 0.3048
const SM = 1609.344
const RULES = ['LIFR', 'IFR', 'MVFR', '']
const RULE_FILLS: Rgba[] = [[...WARNING, 72], [...CAUTION, 56], [...LIGHT, 30], CLEAR]
const SEVERITY = ['', 'Light', 'Moderate', 'Severe']
const SEVERITY_FILLS: Rgba[] = [CLEAR, [...LIGHT, 34], [...CAUTION, 56], [...WARNING, 80]]

export const FIELDS: FieldDef[] = [
  {
    id: 'clouds',
    needs: 'tcc',
    label: 'Clouds',
    // Total cover, at every height: what a crew reads first, and on both grids alike. Cloud at a level is the
    // sounding's (step 6).
    value: (f, lat, lon) => f.value('tcc', lat, lon, 0),
    scale: { lo: 0, hi: 100 },
    // Oktas: FEW below 3/8, SCT 3–4, BKN 5–7, OVC 8.
    stops: [31.25, 56.25, 93.75],
    fills: [CLEAR, [...LIGHT, 22], [...LIGHT, 44], [...LIGHT, 70]],
    names: ['', 'SCT', 'BKN', 'OVC'],
    edge: 0.4,
    unit: '',
  },
  {
    id: 'rain',
    needs: 'prate',
    label: 'Rain',
    value: (f, lat, lon) => f.value('prate', lat, lon, 0),
    scale: { lo: 0.02, hi: 50, log: true },
    stops: [0.2, 2.5, 7.6],
    fills: [CLEAR, [...COOL, 40], [...COOL, 80], [...COOL, 125]],
    names: ['', 'Light', 'Moderate', 'Heavy'],
    edge: 0.45,
    edgeColor: COOL,
    unit: 'mm/h',
  },
  {
    id: 'ceiling',
    needs: 'ceil',
    label: 'Cloud base',
    value: (f, lat, lon) => f.value('ceil', lat, lon, 0),
    scale: { lo: 30, hi: 5000, log: true },
    stops: [500 * FT, 1000 * FT, 3000 * FT],
    fills: RULE_FILLS,
    names: RULES,
    edge: 0.4,
    unit: '',
  },
  {
    id: 'visibility',
    needs: 'vis',
    label: 'Visibility',
    value: (f, lat, lon) => f.value('vis', lat, lon, 0),
    scale: { lo: 50, hi: 30000, log: true },
    stops: [1 * SM, 3 * SM, 5 * SM],
    fills: RULE_FILLS,
    names: RULES,
    edge: 0.4,
    unit: '',
  },
  {
    id: 'icing',
    needs: 'ice',
    label: 'Icing',
    value: (f, lat, lon, alt) => f.value('ice', lat, lon, Math.max(alt, 1)),
    scale: { lo: 0, hi: 3 },
    stops: [0.5, 1.5, 2.5],
    fills: SEVERITY_FILLS,
    names: SEVERITY,
    edge: 0.4,
    unit: '',
    derived: true,
  },
  {
    id: 'turbulence',
    needs: 'turb',
    label: 'Turbulence',
    value: (f, lat, lon, alt) => f.value('turb', lat, lon, Math.max(alt, 1)),
    // Ellrod's index: about 4 light, 8 moderate, 12 severe.
    scale: { lo: 0, hi: 24 },
    stops: [4, 8, 12],
    fills: SEVERITY_FILLS,
    names: SEVERITY,
    edge: 0.4,
    unit: '',
    derived: true,
  },
  {
    id: 'storms',
    needs: 'ts',
    label: 'Thunderstorms',
    value: (f, lat, lon) => f.value('ts', lat, lon, 0),
    scale: { lo: 0, hi: 3 },
    stops: [0.5, 1.5, 2.5],
    fills: SEVERITY_FILLS,
    names: ['', 'Low', 'Medium', 'High'],
    edge: 0.4,
    unit: '',
    derived: true,
  },
  {
    id: 'temperature',
    needs: 't2',
    label: 'Temperature',
    value: (f, lat, lon, alt) => (alt > 0 ? f.value('t', lat, lon, alt) : f.value('t2', lat, lon, 0)) - K,
    scale: { lo: -60, hi: 50 },
    // A heatmap, read at a glance: violet and blue below freezing, through teal and green to a muted ochre and
    // brown when hot, never the interface's caution orange or warning red, so heat can't be read as an alert. The
    // 0 °C line, where icing starts, is drawn crisp over it.
    ramp: [
      { at: -40, rgba: [96, 72, 168, 120] },
      { at: -20, rgba: [72, 104, 206, 115] },
      { at: -5, rgba: [80, 160, 214, 105] },
      { at: 5, rgba: [96, 178, 164, 100] },
      { at: 15, rgba: [128, 184, 112, 100] },
      { at: 25, rgba: [204, 190, 104, 105] },
      { at: 35, rgba: [204, 142, 92, 115] },
      { at: 45, rgba: [168, 96, 84, 125] },
    ],
    rampLegend: [-20, 0, 20, 40],
    stops: [0],
    fills: [CLEAR, CLEAR],
    names: [],
    edge: 0.6,
    unit: '°C',
  },
  {
    id: 'freezing',
    needs: 'frz',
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
    iso: 500,
    edge: 0,
    unit: 'm',
  },
]

export const fieldById = (id: string | null): FieldDef | undefined => FIELDS.find((f) => f.id === id)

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
export function windAt(f: WxFrame, lat: number, lon: number, altM: number): [number, number] {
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
