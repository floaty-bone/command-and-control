import { useCallback, useEffect, useState } from 'react'
import type { FieldId } from '../map/weather/wxFields'
import { FIELDS } from '../map/weather/wxFields'

/**
 * What weather the map draws (WEATHER_PLAN.md step 2): wind, one field, both or neither, none until ticked; the
 * height, the model, and how far ahead of now. Kept across reloads, but the time always starts at now.
 */
export interface WeatherSettings {
  wind: boolean
  field: FieldId | null
  /** Metres above sea level; 0 for the surface. */
  levelM: number
  /** "GFS", "ECMWF": the model drawn, when it is held. */
  model: string
  /** Hours from now the weather is shown at. */
  offsetH: number
  /** The readout at the pointer; off until switched on. */
  probe: boolean
}

const KEY = 'map-weather-1'
const DEFAULTS: WeatherSettings = { wind: false, field: null, levelM: 0, model: 'GFS', offsetH: 0, probe: false }

function restore(): WeatherSettings {
  try {
    const s = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<WeatherSettings>
    return {
      wind: s.wind === true,
      field: FIELDS.some((f) => f.id === s.field) ? (s.field as FieldId) : null,
      levelM: typeof s.levelM === 'number' && s.levelM >= 0 && s.levelM <= 15_000 ? Math.round(s.levelM) : 0,
      model: typeof s.model === 'string' ? s.model : 'GFS',
      offsetH: 0,
      probe: s.probe === true,
    }
  } catch {
    return DEFAULTS
  }
}

export function useWeather(): [WeatherSettings, (change: Partial<WeatherSettings>) => void] {
  const [s, setS] = useState<WeatherSettings>(restore)
  useEffect(() => {
    try {
      const { offsetH: _, ...kept } = s
      localStorage.setItem(KEY, JSON.stringify(kept))
    } catch {
      /* storage unavailable */
    }
  }, [s])
  const change = useCallback((c: Partial<WeatherSettings>) => setS((was) => ({ ...was, ...c })), [])
  return [s, change]
}

/** Whether any weather is drawn. */
export const weatherOn = (s: WeatherSettings) => s.wind || s.field !== null
