import { INITIAL_ZONES, type LatLon, type Zone, type ZoneKind } from '../data/zones'

// Zones outlive a session, the way Lattice's `noExpiry` geo-entities outlive any one operation.
// Kept in this browser's storage: this app is single-user and local, with no backend to share
// zones through. Alerts aren't stored — the first tick re-derives them from the zones.
const KEY = 'zones'
const KINDS: ZoneKind[] = ['keepIn', 'keepOut', 'watch', 'loiter']

const isPoint = (p: unknown): p is LatLon =>
  typeof p === 'object' && p !== null && Number.isFinite((p as LatLon).lat) && Number.isFinite((p as LatLon).lon)

/** Whether stored data is a zone this version can draw; anything else is dropped rather than trusted. */
function isZone(z: unknown): z is Zone {
  if (typeof z !== 'object' || z === null) return false
  const { id, name, kind, shape } = z as Zone
  if (typeof id !== 'string' || typeof name !== 'string' || !KINDS.includes(kind)) return false
  if (typeof shape !== 'object' || shape === null) return false
  if ('polygon' in shape) return Array.isArray(shape.polygon) && shape.polygon.length >= 3 && shape.polygon.every(isPoint)
  if ('circle' in shape) return isPoint(shape.circle?.center) && Number.isFinite(shape.circle.radiusM) && shape.circle.radiusM > 0
  return false
}

/** The saved zones, or the seeded ones on first run (or if storage is unavailable or unreadable). */
export function loadZones(): Zone[] {
  try {
    const raw = localStorage.getItem(KEY)
    if (raw === null) return INITIAL_ZONES
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter(isZone) : INITIAL_ZONES
  } catch {
    return INITIAL_ZONES
  }
}

export function saveZones(zones: Zone[]) {
  try {
    localStorage.setItem(KEY, JSON.stringify(zones))
  } catch {
    /* storage unavailable (private window, quota): zones just won't survive a reload */
  }
}
