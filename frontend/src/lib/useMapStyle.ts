import { useEffect, useState } from 'react'
import type { MapStyle } from '../map/basemap'

// v2: the grey terrain style replaced the old dark one, and everyone starts on it once.
const KEY = 'map-style-v2'

// A style that is no longer offered (an old saved "dark" or "night") falls back to terrain.
const STYLES: readonly string[] = ['terrain', 'satellite'] satisfies MapStyle[]

function load(): MapStyle {
  try {
    const saved = localStorage.getItem(KEY)
    return saved && STYLES.includes(saved) ? (saved as MapStyle) : 'terrain'
  } catch {
    return 'terrain'
  }
}

/** The map style, remembered across reloads. */
export function useMapStyle() {
  const [style, setStyle] = useState(load)
  useEffect(() => {
    try {
      localStorage.setItem(KEY, style)
    } catch {
      /* storage unavailable */
    }
  }, [style])
  return [style, setStyle] as const
}

/** What the terrain style draws, each of which the operator can turn off. */
export interface MapLayers {
  places: boolean
  peaks: boolean
  roads: boolean
  rivers: boolean
  builtUp: boolean
  buildings: boolean
  contours: boolean
}

/** How assets and tracks are drawn: the lit marks, or NATO symbols (MIL-STD-2525C) in the same style. */
export type MapSymbols = 'marks' | 'nato'

/** The map's display settings: its brightness (1 as tuned, the darkest by default), its layers and its symbols. */
export interface MapDisplay extends MapLayers {
  brightness: number
  symbols: MapSymbols
}

/** The map as tuned, at its darkest. Rivers are new, so off until asked for: the map looks as it did. */
export const DEFAULT_DISPLAY: MapDisplay = {
  brightness: 0.5,
  symbols: 'marks',
  places: true,
  peaks: true,
  roads: true,
  rivers: false,
  builtUp: true,
  buildings: true,
  contours: true,
}

const DISPLAY_KEY = 'map-display-2'

/** The map's display settings, remembered across reloads; anything unreadable is as tuned. */
export function useMapDisplay() {
  const [display, setDisplay] = useState<MapDisplay>(() => {
    try {
      const saved = JSON.parse(localStorage.getItem(DISPLAY_KEY) ?? '{}') as Partial<MapDisplay>
      const out = { ...DEFAULT_DISPLAY }
      for (const k of Object.keys(DEFAULT_DISPLAY) as (keyof MapDisplay)[]) {
        if (typeof saved[k] === typeof DEFAULT_DISPLAY[k]) (out as Record<string, unknown>)[k] = saved[k]
      }
      out.brightness = Math.min(1.5, Math.max(0.5, out.brightness))
      if (out.symbols !== 'marks' && out.symbols !== 'nato') out.symbols = DEFAULT_DISPLAY.symbols
      return out
    } catch {
      return DEFAULT_DISPLAY
    }
  })
  useEffect(() => {
    try {
      localStorage.setItem(DISPLAY_KEY, JSON.stringify(display))
    } catch {
      /* storage unavailable */
    }
  }, [display])
  return [display, setDisplay] as const
}
