import { useState } from 'react'
import type { MapStyle } from '../map/basemap'

interface Props {
  value: MapStyle
  onChange: (style: MapStyle) => void
}

/** Satellite | Dark, and for satellite imagery, Day | Night. */
export default function MapStylePicker({ value, onChange }: Props) {
  const satellite = value !== 'dark'
  // Coming back from Dark restores whichever satellite imagery was in use.
  const [lastSatellite, setLastSatellite] = useState<MapStyle>(satellite ? value : 'satellite')

  const option = (label: string, pressed: boolean, style: MapStyle) => (
    <button
      className="btn"
      aria-pressed={pressed}
      onClick={() => {
        if (style !== 'dark') setLastSatellite(style)
        onChange(style)
      }}
    >
      {label}
    </button>
  )

  return (
    <>
      {option('Satellite', satellite, lastSatellite)}
      {option('Dark', !satellite, 'dark')}
      {satellite && (
        <>
          <span className="app__map-controls-divider" />
          {option('Day', value === 'satellite', 'satellite')}
          {option('Night', value === 'night', 'night')}
        </>
      )}
    </>
  )
}
