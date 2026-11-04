import type { WxFrame } from './wxData'

/**
 * The weather the map can draw (WEATHER_PLAN.md step 2): wind as moving streaks, and one field at a time as a
 * translucent drape. Quiet by design: clouds are white by cover, rain blue, and icing, turbulence and
 * thunderstorms run from clear through grey, reaching the warning colour only at severe. What is fine to fly in
 * is left clear, so the map under it still reads.
 */

export type FieldId = 'clouds' | 'rain' | 'ceiling' | 'visibility' | 'icing' | 'turbulence' | 'storms' | 'temperature' | 'freezing'

/** RGBA, 0–255. */
export type Rgba = [number, number, number, number]

export interface FieldDef {
  id: FieldId
  label: string
  /** The value at a point and height (0 for the surface), in the unit the legend shows; NaN where not held. */
  value: (f: WxFrame, lat: number, lon: number, altM: number) => number
  color: (v: number) => Rgba
  /** Three values the legend names, low to high, and how each is written. */
  legend: [number, number, number]
  unit: string
  /** Derived from the model's fields rather than forecast as such: said beside it. */
  derived?: boolean
  /** The field of a tile it is read from, to tell whether a model carries it. */
  needs: string
}

const CLEAR: Rgba = [0, 0, 0, 0]
/** The map's warning colour, as --warning. */
const WARNING: [number, number, number] = [255, 69, 58]
const clamp01 = (x: number) => Math.min(1, Math.max(0, x))
const mix = (a: number, b: number, t: number) => a + (b - a) * t

/**
 * Clear well below the first stop, then grey deepening to the second, reddening to the warning colour at the
 * third. Every ramp starts from clear, so an edge fades in rather than stepping.
 */
function hazard(v: number, light: number, moderate: number, severe: number): Rgba {
  if (!(v > light * 0.5)) return CLEAR
  if (v < moderate) {
    const t = clamp01((v - light * 0.5) / (moderate - light * 0.5))
    return [200, 200, 205, Math.round(mix(0, 110, t))]
  }
  if (v < severe) {
    const t = clamp01((v - moderate) / (severe - moderate))
    return [Math.round(mix(200, WARNING[0], t * t)), Math.round(mix(200, WARNING[1], t * t)), Math.round(mix(205, WARNING[2], t * t)), Math.round(mix(110, 150, t))]
  }
  return [...WARNING, 160]
}

const K = 273.15

/** The surface or the level: a field kept on every level, or its surface fellow at 0. */
const atLevel = (level: string, surface: string) => (f: WxFrame, lat: number, lon: number, alt: number) =>
  alt > 0 ? f.value(level, lat, lon, alt) : f.value(surface, lat, lon, 0)

export const FIELDS: FieldDef[] = [
  {
    id: 'clouds',
    needs: 'tcc',
    label: 'Clouds',
    // Total cover, at every height: what a crew reads first, and on both grids alike. Cloud at a level is the
    // sounding's (step 6).
    value: (f, lat, lon) => f.value('tcc', lat, lon, 0),
    color: (v) => (v > 5 ? [236, 236, 240, Math.round(190 * clamp01((v - 5) / 95) ** 1.3)] : CLEAR),
    legend: [25, 50, 100],
    unit: '%',
  },
  {
    id: 'rain',
    needs: 'prate',
    label: 'Rain',
    value: (f, lat, lon) => f.value('prate', lat, lon, 0),
    color: (v) => {
      if (!(v > 0.05)) return CLEAR
      const t = clamp01(Math.log10(v / 0.05) / 2.3)
      return [Math.round(mix(120, 70, t)), Math.round(mix(170, 130, t)), Math.round(mix(235, 245, t)), Math.round(190 * Math.min(1, t * 1.6))]
    },
    legend: [0.5, 2, 10],
    unit: 'mm/h',
  },
  {
    id: 'ceiling',
    needs: 'ceil',
    label: 'Cloud base',
    value: (f, lat, lon) => f.value('ceil', lat, lon, 0),
    color: (v) => {
      if (!(v < 1500) || v < 0) return CLEAR
      if (v < 150) return [...WARNING, 140]
      return [228, 228, 232, Math.round(mix(0, 150, 1 - (v - 150) / 1350))]
    },
    legend: [150, 500, 1500],
    unit: 'm',
  },
  {
    id: 'visibility',
    needs: 'vis',
    label: 'Visibility',
    value: (f, lat, lon) => f.value('vis', lat, lon, 0),
    color: (v) => {
      if (!(v < 8000)) return CLEAR
      if (v < 800) return [...WARNING, 140]
      return [228, 228, 232, Math.round(mix(0, 160, 1 - (v - 800) / 7200))]
    },
    legend: [800, 3000, 8000],
    unit: 'm',
  },
  {
    id: 'icing',
    needs: 'ice',
    label: 'Icing',
    value: (f, lat, lon, alt) => f.value('ice', lat, lon, Math.max(alt, 1)),
    color: (v) => hazard(v, 1, 2, 3),
    legend: [1, 2, 3],
    unit: '',
    derived: true,
  },
  {
    id: 'turbulence',
    needs: 'turb',
    label: 'Turbulence',
    value: (f, lat, lon, alt) => f.value('turb', lat, lon, Math.max(alt, 1)),
    color: (v) => hazard(v, 4, 8, 12),
    legend: [4, 8, 12],
    unit: '',
    derived: true,
  },
  {
    id: 'storms',
    needs: 'ts',
    label: 'Thunderstorms',
    value: (f, lat, lon) => f.value('ts', lat, lon, 0),
    color: (v) => hazard(v, 1, 2, 3),
    legend: [1, 2, 3],
    unit: '',
    derived: true,
  },
  {
    id: 'temperature',
    needs: 't2',
    label: 'Temperature',
    value: (f, lat, lon, alt) => atLevel('t', 't2')(f, lat, lon, alt) - K,
    color: (v) => {
      if (Number.isNaN(v)) return CLEAR
      // Cool blue through grey at freezing to a muted warm: a field shown alone, so it may use the range.
      const t = clamp01((v + 30) / 70)
      const at0 = 30 / 70
      if (t < at0) {
        const u = t / at0
        return [Math.round(mix(70, 190, u)), Math.round(mix(120, 192, u)), Math.round(mix(220, 200, u)), 80]
      }
      const u = (t - at0) / (1 - at0)
      return [Math.round(mix(190, 235, u)), Math.round(mix(192, 140, u)), Math.round(mix(200, 70, u)), 80]
    },
    legend: [-20, 0, 30],
    unit: '°C',
  },
  {
    id: 'freezing',
    needs: 'frz',
    label: 'Freezing level',
    value: (f, lat, lon) => f.value('frz', lat, lon, 0),
    color: (v) => {
      if (Number.isNaN(v) || v > 5000) return CLEAR
      const t = clamp01(1 - v / 5000)
      return [Math.round(mix(200, 150, t)), Math.round(mix(210, 190, t)), Math.round(mix(225, 240, t)), Math.round(mix(0, 150, t))]
    },
    legend: [0, 2500, 5000],
    unit: 'm',
  },
]

export const fieldById = (id: string | null): FieldDef | undefined => FIELDS.find((f) => f.id === id)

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

/** A legend value as written: "1,500", "0.5". */
export function legendText(v: number): string {
  return Math.abs(v) < 10 && !Number.isInteger(v) ? String(v) : v.toLocaleString('en-GB')
}
