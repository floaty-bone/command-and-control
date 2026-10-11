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
