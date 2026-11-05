/**
 * A point on the map chosen for its weather (WEATHER_PLAN.md step 6): selected as any item is, by an id that
 * says where it is, so the inspector shows its sounding and the map marks it.
 */

const PREFIX = 'wx:'

export const soundingId = (lat: number, lon: number) => `${PREFIX}${lat.toFixed(4)},${lon.toFixed(4)}`

export function soundingAt(id: string | null): { lat: number; lon: number } | null {
  if (!id?.startsWith(PREFIX)) return null
  const [lat, lon] = id.slice(PREFIX.length).split(',').map(Number)
  return Number.isFinite(lat) && Number.isFinite(lon) ? { lat, lon } : null
}
