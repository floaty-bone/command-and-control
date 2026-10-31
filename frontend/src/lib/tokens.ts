import type { AlertLevel } from '../data/alerts'
import type { Disposition } from '../data/disposition'

// Mirrors the color tokens in index.css for canvas (Three.js) drawing.
export const COLORS = {
  text: 0xf5f5f7,
  secondary: 0x98989d,
  accent: 0x0a84ff,
  green: 0x30d158,
  red: 0xff453a,
  bg: 0x19191b,
} as const

/** The index.css custom property each disposition is drawn in, for DOM (non-canvas) UI. */
export const DISPOSITION_VAR: Record<Disposition, string> = {
  friendly: 'var(--friendly)',
  assumedFriendly: 'var(--friendly)',
  neutral: 'var(--neutral)',
  suspicious: 'var(--suspicious)',
  hostile: 'var(--hostile)',
  unknown: 'var(--unknown)',
  pending: 'var(--unknown)',
}

// Mirrors the disposition tokens in index.css. Assumed friendly shares friendly's colour and
// pending shares unknown's, as MIL-STD-2525 frames do.
export const DISPOSITION_COLOR: Record<Disposition, number> = {
  friendly: 0x64d2ff,
  assumedFriendly: 0x64d2ff,
  neutral: 0x30d158,
  suspicious: 0xff9f0a,
  hostile: 0xff453a,
  unknown: 0xffd60a,
  pending: 0xffd60a,
}

/**
 * An asset we are out of contact with, on the map: the secondary grey, which already means "not
 * current" everywhere else in the interface. Deliberately not a disposition colour — it is not a
 * claim about what the thing is, but about what we know of it.
 */
export const OFFLINE_COLOR = 0x98989d

// Mirrors the alert-level tokens in index.css, for the map.
export const ALERT_COLOR: Record<AlertLevel, string> = {
  warning: '#ff453a',
  caution: '#ff9f0a',
  advisory: '#f5f5f7',
}

/** The index.css custom property each alert level is drawn in, for DOM UI. */
export const ALERT_VAR: Record<AlertLevel, string> = {
  warning: 'var(--warning)',
  caution: 'var(--caution)',
  advisory: 'var(--advisory)',
}
