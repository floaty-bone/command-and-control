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
      <svg width="9" height="9" viewBox="0 0 10 10" aria-hidden="true">
        <path d="M5 .9 6.2 3.6l2.9.3-2.2 1.9.7 2.9L5 7.2 2.4 8.7l.7-2.9L.9 3.9l2.9-.3z" />
      </svg>
    </button>
  )
}
