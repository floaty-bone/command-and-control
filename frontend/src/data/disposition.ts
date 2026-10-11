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

export const DISPOSITION_LABEL: Record<Disposition, string> = {
  friendly: 'Friendly',
  assumedFriendly: 'Assumed Friendly',
  neutral: 'Neutral',
  suspicious: 'Suspicious',
  hostile: 'Hostile',
  unknown: 'Unknown',
  pending: 'Pending',
}
