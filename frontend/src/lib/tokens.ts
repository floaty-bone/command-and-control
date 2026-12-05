import type { AlertLevel } from '../data/alerts'
import type { Disposition } from '../data/disposition'
import type { ZoneKind } from '../data/zones'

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

// The map's disposition colours: index.css's hues as light, luminous tints, since the map draws its marks as thin
// lit lines with a glow rather than as filled shapes (the panels keep the quieter tokens). Assumed friendly shares
// friendly's colour and pending shares unknown's, as MIL-STD-2525 frames do.
export const DISPOSITION_COLOR: Record<Disposition, number> = {
  friendly: 0x5ce1ff,
  assumedFriendly: 0x5ce1ff,
  neutral: 0x5cffae,
  suspicious: 0xffae5c,
  hostile: 0xff5c7c,
  unknown: 0xffe866,
  pending: 0xffe866,
}

/** Orders on the map (objective stakes, legs, search paths): a pale blue apart from friendly's cyan. */
/** A colour number as CSS: `0x8ab4ff` as `#8ab4ff`. */
export const hex = (c: number) => `#${c.toString(16).padStart(6, '0')}`

export const OBJECTIVE_COLOR = '#8ab4ff'

/** The map marks' keyline and needle: near black, opaque, so an edge is a hard edge rather than a haze. */
export const INK = 0x0b0b0c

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

/**
 * A zone's colour says what it is: keep-in green, keep-out red, watch yellow, loiter violet. Pure neon hues, drawn
 * nearly clear on the map so they stay vivid instead of muddying the grey ground; used in the panels alike.
 */
export const ZONE_KIND_COLOR: Record<ZoneKind, string> = {
  keepIn: '#00ff9c',
  keepOut: '#ff1f5a',
  watch: '#f2ff1f',
  loiter: '#b84dff',
}

/** The index.css custom property each alert level is drawn in, for DOM UI. */
export const ALERT_VAR: Record<AlertLevel, string> = {
  warning: 'var(--warning)',
  caution: 'var(--caution)',
  advisory: 'var(--advisory)',
}
