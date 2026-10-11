import type { Asset } from './assets'

/** Lattice's `healthStatus`, without NOT_READY: fine, degraded, or not usable. */
export type Health = 'healthy' | 'warn' | 'fail'

export const HEALTH_LABEL: Record<Health, string> = { healthy: 'Healthy', warn: 'Warning', fail: 'Failed' }

/** One subsystem's state, as Lattice's `health.components[]`: a name, a health and a message. */
export interface Component {
  id: string
  name: string
  health: Health
  /** Why it isn't healthy, short enough for a row: "Low: 24%". Empty when it is. */
  message: string
}

/** Battery falls into warn here and fail here, as percentages. */
export const BATTERY_WARN = 40
export const BATTERY_FAIL = 15

const RANK: Record<Health, number> = { healthy: 0, warn: 1, fail: 2 }

/**
 * The asset's components, worked out from its state. Datalink, Sensor and Mobility have nothing
 * that can go wrong yet (links and sensors arrive in steps 4 and 5), so they read healthy; they're
 * listed anyway so the panel already has the shape it will keep.
 */
export function componentsOf(asset: Asset): Component[] {
  const pct = Math.round(asset.battery)
  const battery: Component =
    asset.battery < BATTERY_FAIL
      ? { id: 'battery', name: 'Battery', health: 'fail', message: `Critical: ${pct}%` }
      : asset.battery < BATTERY_WARN
        ? { id: 'battery', name: 'Battery', health: 'warn', message: `Low: ${pct}%` }
        : { id: 'battery', name: 'Battery', health: 'healthy', message: '' }
  return [
    battery,
    { id: 'datalink', name: 'Datalink', health: 'healthy', message: '' },
    { id: 'sensor', name: 'Sensor', health: 'healthy', message: '' },
    { id: 'mobility', name: 'Mobility', health: 'healthy', message: '' },
  ]
}

/** The roll-up: the worst of the components (Lattice's `healthStatus`). */
export const healthOf = (asset: Asset): Health =>
  componentsOf(asset).reduce<Health>((w, c) => (RANK[c.health] > RANK[w] ? c.health : w), 'healthy')

/** Dot class for a health, reusing the existing palette: green, amber, red. */
export const HEALTH_DOT: Record<Health, string> = { healthy: 'active', warn: 'pending', fail: 'alert' }
