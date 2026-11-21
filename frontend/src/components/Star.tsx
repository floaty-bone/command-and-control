import { IconStar } from './icons'
import './Star.css'

/**
 * A row's star (IDENTITY_PLAN step 4): hollow and quiet, shown on hover; filled in the accent when set, the one lit
 * thing in its row. Every operator sees it. Clicking it doesn't select the row.
 */
export default function Star({ on, onToggle }: { on: boolean; onToggle: (on: boolean) => void }) {
  return (
    <button
      className={`star${on ? ' star--on' : ''}`}
      aria-label={on ? 'Unstar' : 'Star'}
      aria-pressed={on}
      title={on ? 'Unstar (S)' : 'Star (S)'}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation()
        onToggle(!on)
      }}
    >
      <IconStar filled={on} />
    </button>
  )
}
