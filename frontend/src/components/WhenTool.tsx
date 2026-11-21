import { useRef, useState } from 'react'
import { endAt, startAt, whenLabel, type When } from '../data/when'
import WhenPopover from './WhenPopover'
import { IconClock } from './icons'

/**
 * When the next order goes: now, or later, and until when. A small tool in the Orders header, lit while
 * set to anything but now and until done; it opens the When popover, the order given next takes what is
 * set, and it goes back to now.
 */
export default function WhenTool({ when, now, onChange }: { when: When; now: number; onChange: (w: When) => void }) {
  const button = useRef<HTMLButtonElement>(null)
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  const set = when.start !== null || when.end !== null
  const start = startAt(when.start, now)
  return (
    <>
      <button
        ref={button}
        className={`btn prop-button when${set ? ' when--set' : ''}`}
        title="When the next order starts, and when it ends"
        aria-haspopup="dialog"
        aria-expanded={at !== null}
        onClick={(e) => {
          e.stopPropagation()
          if (at) return setAt(null)
          const r = button.current!.getBoundingClientRect()
          setAt({ x: r.left, y: r.bottom + 2 })
        }}
      >
        <IconClock />
        {whenLabel(when, now)}
      </button>
      {at && (
        <WhenPopover
          x={at.x}
          y={at.y}
          startAt={start ?? undefined}
          endAt={endAt(when.end, start ?? now) ?? undefined}
          now={now}
          onSet={onChange}
          onClose={() => setAt(null)}
        />
      )}
    </>
  )
}

