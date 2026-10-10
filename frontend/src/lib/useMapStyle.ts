import { useEffect, useState } from 'react'
import type { MapStyle } from '../map/basemap'

const KEY = 'map-style'

// A style that is no longer offered (an old saved "night") falls back to satellite.
const STYLES: readonly string[] = ['satellite', 'dark'] satisfies MapStyle[]

function load(): MapStyle {
  try {
    const saved = localStorage.getItem(KEY)
    return saved && STYLES.includes(saved) ? (saved as MapStyle) : 'satellite'
  } catch {
    return 'satellite'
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
