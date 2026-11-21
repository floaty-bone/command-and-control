import { FRAME, type Disposition } from '../data/disposition'
import { DISPOSITION_VAR } from '../lib/tokens'

// The same four outlines the map draws tracks with (lib/MarkerOverlay.ts), at icon size, so a
// control that sets a disposition shows exactly the symbol it will put on the map.
const QUATREFOIL = (() => {
  const n = 64
  const points = Array.from({ length: n }, (_, i) => {
    const a = (i / n) * Math.PI * 2
    const r = 5.2 * (1 + 0.22 * Math.cos(4 * a))
    return `${(Math.cos(a) * r).toFixed(2)} ${(Math.sin(a) * r).toFixed(2)}`
  })
  return `M${points.join('L')}Z`
})()

const SHAPE = {
  circle: <circle r="5.5" />,
  diamond: <path d="M0 -7L7 0L0 7L-7 0Z" />,
  square: <rect x="-5" y="-5" width="10" height="10" />,
  quatrefoil: <path d={QUATREFOIL} />,
}

/** Solid in its colour, as the tables' status squares are; `muted` draws the outline alone in grey: a choice not
 *  taken, beside the one that is. (The map draws these frames as lit outlines; MarkerOverlay.) */
export default function FrameIcon({ disposition, muted }: { disposition: Disposition; muted?: boolean }) {
  const color = DISPOSITION_VAR[disposition]
  return (
    <svg
      className="frame-icon"
      viewBox="-8 -8 16 16"
      aria-hidden="true"
      style={muted ? { stroke: 'var(--text-tertiary)', fill: 'none' } : { stroke: color, fill: color }}
    >
      {SHAPE[FRAME[disposition]]}
    </svg>
  )
}
