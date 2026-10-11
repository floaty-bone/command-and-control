import type { MapStyle } from '../map/basemap'

interface Props {
  value: MapStyle
  onChange: (style: MapStyle) => void
}

/** Satellite | Dark. */
export default function MapStylePicker({ value, onChange }: Props) {
  const option = (label: string, style: MapStyle) => (
    <button className="btn" aria-pressed={value === style} onClick={() => onChange(style)}>
      {label}
    </button>
  )

  return (
    <div className="segmented" role="group" aria-label="Basemap">
      {option('Satellite', 'satellite')}
      {option('Dark', 'dark')}
    </div>
  )
}
