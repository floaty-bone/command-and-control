/**
 * Who something belongs to, as Lattice's `milView.disposition` has it. Shared by our own assets and
 * by the tracks they sense, so the whole picture is coloured on one scale.
 */
export type Disposition =
  | 'friendly'
  | 'assumedFriendly'
  | 'neutral'
  | 'suspicious'
  | 'hostile'
  | 'unknown'
  | 'pending'

/**
 * MIL-STD-2525 frame shapes, which carry disposition by outline alone — so a symbol still reads
 * correctly to anyone who can't tell the colours apart. Suspicious shares hostile's diamond, and
 * pending shares unknown's quatrefoil, as the standard has them.
 */
export type Frame = 'circle' | 'diamond' | 'square' | 'quatrefoil'
export const FRAME: Record<Disposition, Frame> = {
  friendly: 'circle',
  assumedFriendly: 'circle',
  neutral: 'square',
  suspicious: 'diamond',
  hostile: 'diamond',
  unknown: 'quatrefoil',
  pending: 'quatrefoil',
}

/** What an operator can classify a track as, most threatening first. */
export const CLASSIFY_OPTIONS: Disposition[] = ['hostile', 'suspicious', 'unknown', 'neutral', 'friendly']

export const DISPOSITION_LABEL: Record<Disposition, string> = {
  friendly: 'Friendly',
  assumedFriendly: 'Assumed Friendly',
  neutral: 'Neutral',
  suspicious: 'Suspicious',
  hostile: 'Hostile',
  unknown: 'Unknown',
  pending: 'Pending',
}
