import { FRAME, type Disposition } from '../data/disposition'
import { DISPOSITION_VAR } from '../lib/tokens'

// The same four outlines the map draws tracks with (lib/MarkerOverlay.ts), drawn at the 12px they are shown, one
// unit to a pixel, lines on half-pixels so each edge is one crisp pixel (BRUTALIST_THREAD_PLAN step 7).
const SHAPE = {
  rect: <rect x="-5.5" y="-3.5" width="11" height="7" />,
  diamond: <path d="M0 -5.5L5.5 0L0 5.5L-5.5 0Z" />,
  square: <rect x="-4.5" y="-4.5" width="9" height="9" />,
  cross: <path d="M-1.5 -4.5H1.5V-1.5H4.5V1.5H1.5V4.5H-1.5V1.5H-4.5V-1.5H-1.5Z" />,
}

/** Solid in its colour, as the tables' status squares are; `muted` draws the outline alone in grey: a choice not
 *  taken, beside the one that is. (The map draws them as flat outlines; MarkerOverlay.) */
export default function FrameIcon({ disposition, muted }: { disposition: Disposition; muted?: boolean }) {
  const color = DISPOSITION_VAR[disposition]
  return (
    <svg
      className="frame-icon"
      viewBox="-6 -6 12 12"
      aria-hidden="true"
      style={muted ? { stroke: 'var(--text-tertiary)', fill: 'none' } : { stroke: color, fill: color }}
    >
      {SHAPE[FRAME[disposition]]}
    </svg>
  )
}
