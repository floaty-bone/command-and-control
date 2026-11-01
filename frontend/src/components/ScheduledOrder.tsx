import { useState } from 'react'
import { leftText } from '../data/tasks'
import { shortTime, timeText, type When } from '../data/when'
import WhenPopover from './WhenPopover'

interface Props {
  /** "TASK-012", and what it is: "Hold · AO". */
  name: string
  what: string
  /** When it starts and ends, on the node's clock; no end runs it until done. */
  startAt: number
  endAt?: number
  /** The node's clock. */
  now: number
  onMove: (w: When) => void
  onStartNow: () => void
  onStop: () => void
}

/**
 * An order for later in a panel, on one line: what it is, when, the countdown, and start now and stop.
 * A click on its time opens the scheduler on it, and Move moves the order in place on its node.
 */
export default function ScheduledOrder({ name, what, startAt, endAt, now, onMove, onStartNow, onStop }: Props) {
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  return (
    <div className="prop sched">
      <span className="prop__label" title={`${name} · ${what}`}>
        {what}
      </span>
      <span className="prop__value">
        <button
          className="prop-time"
          title={`${name} starts ${timeText(startAt, now)}${endAt ? `, ends ${timeText(endAt, now)}` : ''}. Click to change`}
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect()
            setAt({ x: r.left, y: r.bottom + 2 })
          }}
        >
          {endAt ? `${shortTime(startAt, now)}–${shortTime(endAt, now)}` : shortTime(startAt, now)}
        </button>
        <span className="prop-meta sched__left">{leftText(startAt - now)}</span>
        <button className="sched__tool" title="Start it now" aria-label="Start it now" onClick={onStartNow}>
          <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
            <path d="M2 1v6l5-3z" fill="currentColor" />
          </svg>
        </button>
        <button className="sched__tool" title="Stop it before it starts" aria-label="Stop it" onClick={onStop}>
          <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden="true">
            <rect x="1.5" y="1.5" width="5" height="5" fill="currentColor" />
          </svg>
        </button>
      </span>
      {at && <WhenPopover x={at.x} y={at.y} startAt={startAt} endAt={endAt} now={now} verb="Move" onSet={onMove} onClose={() => setAt(null)} />}
    </div>
  )
}
