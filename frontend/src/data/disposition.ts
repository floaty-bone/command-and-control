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
 * The frames that carry disposition by outline alone, so a symbol still reads correctly to anyone who can't tell
 * the colours apart. MIL-STD-2525's four, each squared onto the pixel grid in the brand's brutalist language
 * (BRUTALIST_THREAD_PLAN step 7): friendly the standard's ground rectangle, hostile its diamond, neutral its square,
 * unknown its quatrefoil as a stepped cross. Suspicious shares hostile's, and pending unknown's, as the standard has
 * them. (The NATO symbol mode draws the standard's own frames.)
 */
export type Frame = 'rect' | 'diamond' | 'square' | 'cross'
export const FRAME: Record<Disposition, Frame> = {
  friendly: 'rect',
  assumedFriendly: 'rect',
  neutral: 'square',
  suspicious: 'diamond',
  hostile: 'diamond',
  unknown: 'cross',
  pending: 'cross',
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
