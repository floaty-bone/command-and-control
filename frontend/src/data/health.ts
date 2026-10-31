import { POWER_LABEL, type Asset } from './assets'
import { sensorOf } from './sensors'

/**
 * Lattice's `healthStatus`, without NOT_READY: fine, degraded, not usable, or not in contact.
 * Offline is its own state rather than the worst kind of failure — nothing is known to be broken,
 * we just aren't hearing it — so it replaces the roll-up instead of ranking against it.
 */
export type Health = 'healthy' | 'warn' | 'fail' | 'offline'

export const HEALTH_LABEL: Record<Health, string> = {
  healthy: 'Healthy',
  warn: 'Warning',
  fail: 'Failed',
  offline: 'Offline',
}

/** One subsystem's state, as Lattice's `health.components[]`: a name, a health and a message. */
export interface Component {
  id: string
  name: string
  health: Health
  /** Why it isn't healthy, short enough for a row: "Low: 24%". Empty when it is. */
  message: string
}

/** Charge or fuel falls into warn here and fail here, as percentages. */
export const BATTERY_WARN = 40
export const BATTERY_FAIL = 15

export const HEALTH_RANK: Record<Health, number> = { healthy: 0, warn: 1, fail: 2, offline: 3 }

/**
 * The asset's components, worked out from its state. The sensor warns when it has been degraded to
 * save power; Mobility has nothing that can go wrong yet, and is listed so the panel already has
 * the shape it will keep.
 *
 * While the link is down the Datalink component carries it; the rest keep reporting the last thing
 * they said, which is all anyone has.
 */
export function componentsOf(asset: Asset): Component[] {
  const datalink: Component =
    asset.link === 'offline'
      ? { id: 'datalink', name: 'Datalink', health: 'offline', message: 'No contact' }
      : { id: 'datalink', name: 'Datalink', health: 'healthy', message: '' }
  // One from outside reports where it is and nothing about itself.
  if (asset.source) return [datalink]
  const pct = Math.round(asset.battery)
  const name = POWER_LABEL[asset.power]
  const battery: Component =
    asset.battery < BATTERY_FAIL
      ? { id: 'battery', name, health: 'fail', message: `Critical: ${pct}%` }
      : asset.battery < BATTERY_WARN
        ? { id: 'battery', name, health: 'warn', message: `Low: ${pct}%` }
        : { id: 'battery', name, health: 'healthy', message: '' }
  const autopilot: Component[] = asset.autopilot
    ? [{ id: 'autopilot', name: 'Autopilot', health: asset.autopilot.health, message: asset.autopilot.message }]
    : []
  return [
    battery,
    datalink,
    ...autopilot,
    sensorComponent(asset),
    { id: 'mobility', name: 'Mobility', health: 'healthy', message: '' },
  ]
}

function sensorComponent(asset: Asset): Component {
  const { state } = sensorOf(asset)
  if (state === 'off') return { id: 'sensor', name: 'Sensor', health: 'offline', message: 'No data' }
  if (state === 'degraded') return { id: 'sensor', name: 'Sensor', health: 'warn', message: 'Degraded: low power' }
  return { id: 'sensor', name: 'Sensor', health: 'healthy', message: '' }
}

/** The roll-up: offline if the link is down, otherwise the worst of the components. */
export const healthOf = (asset: Asset): Health =>
  asset.link === 'offline'
    ? 'offline'
    : componentsOf(asset).reduce<Health>((w, c) => (HEALTH_RANK[c.health] > HEALTH_RANK[w] ? c.health : w), 'healthy')

/** Dot class for a health, reusing the existing palette: green, amber, red, grey. */
export const HEALTH_DOT: Record<Health, string> = { healthy: 'active', warn: 'pending', fail: 'alert', offline: 'idle' }
