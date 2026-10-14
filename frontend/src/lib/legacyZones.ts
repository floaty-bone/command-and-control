import { INITIAL_ZONES, type LatLon, type Zone, type ZoneKind } from '../data/zones'

// Zones used to be kept in this browser's storage. They live in the node now; this stays only to
// carry what a browser saved across, once (see `takeLegacyZones`).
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

const MIGRATED = 'zones-migrated'

/**
 * Zones this browser kept before they lived in the node, to be published once. Returns nothing once
 * that has happened, so deleting every zone later doesn't bring the old ones back; on a browser that
 * never had any, the seeded ones.
 */
export function takeLegacyZones(): Zone[] {
  try {
    if (localStorage.getItem(MIGRATED) !== null) return []
    const zones = loadZones()
    localStorage.setItem(MIGRATED, '1')
    localStorage.removeItem(KEY)
    return zones
  } catch {
    return []
  }
}
