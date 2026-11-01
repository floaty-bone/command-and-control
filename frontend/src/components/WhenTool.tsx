import { useRef, useState } from 'react'
import { whenLabel, type When } from '../data/when'
import WhenPopover from './WhenPopover'

/** The field text for what is set: a time as written, a while as minutes, nothing for now or done. */
function asText(w: When, now: number): { start: string; end: string } {
  const pad = (n: number) => String(n).padStart(2, '0')
  const at = (t: number) => {
    const d = new Date(t * 1000)
    const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`
    return d.toDateString() === new Date(now * 1000).toDateString() ? hm : `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${hm}`
  }
  const start = !w.start ? '' : 'in' in w.start ? `${Math.round(w.start.in / 60)}m` : at(w.start.at)
  const end = !w.end ? '' : 'for' in w.end ? `${Math.round(w.end.for / 60)}m` : at(w.end.at)
  return { start, end }
}

/**
 * When the next order goes: now, or later, and until when. A small tool in the Orders header, lit while
 * set to anything but now and until done; it opens the When popover, the order given next takes what is
 * set, and it goes back to now.
 */
export default function WhenTool({ when, now, onChange }: { when: When; now: number; onChange: (w: When) => void }) {
  const button = useRef<HTMLButtonElement>(null)
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  const set = when.start !== null || when.end !== null
  const text = asText(when, now)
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
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <circle cx="5" cy="5" r="4" fill="none" stroke="currentColor" strokeWidth="1" />
          <path d="M5 2.6V5l1.6 1.2" fill="none" stroke="currentColor" strokeWidth="1" />
        </svg>
        {whenLabel(when, now)}
      </button>
      {at && (
        <WhenPopover
          x={at.x}
          y={at.y}
          start={text.start}
          end={text.end}
          now={now}
          onSet={onChange}
          onClose={() => setAt(null)}
        />
      )}
    </>
  )
}

