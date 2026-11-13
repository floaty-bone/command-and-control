import type { Candidate } from '../gen/c2/v1alpha/api_pb'
import { bidCells } from '../data/bids'

/** The columns' names over a priced list, aligned with each row's cells; nothing until a bid has come. */
export function BidHead({ list }: { list: Candidate[] }) {
  if (!list.some((c) => bidCells(c))) return null
  return (
    <div className="bid-head" aria-hidden>
      <span className="prop-meta bid">
        <span className="bid__cell">On</span>
        <span className="bid__cell">Left</span>
        <span className="bid__cell">Stay</span>
      </span>
    </div>
  )
}

/**
 * A candidate's figures at the end of its row: its bid in three aligned columns (on station in, left once there, how
 * long it could stay) once its node has priced it, dim when rough; until then, how far it is. `lead` goes first
 * (what an Engage would fire).
 */
export default function BidMeta({ c, lead }: { c: Candidate; lead?: string }) {
  const cells = bidCells(c)
  if (!cells) return <span className="prop-meta">{[lead, `${(c.distanceM / 1000).toFixed(1)} km`].filter(Boolean).join(' · ')}</span>
  return (
    <span className={`prop-meta bid${cells.rough ? ' bid--rough' : ''}`}>
      {lead && <span className="bid__lead">{lead}</span>}
      {cells.exposed && <span className="bid__exposed">{cells.exposed}</span>}
      <span className="bid__cell">{cells.on}</span>
      <span className="bid__cell">{cells.left}</span>
      <span className="bid__cell">{cells.stay}</span>
    </span>
  )
}
