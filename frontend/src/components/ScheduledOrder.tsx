import { useState } from 'react'
import { leftText } from '../data/tasks'
import { endField, startField, timeText, type When } from '../data/when'
import { Prop, RowButton } from './Inspector'
import WhenPopover from './WhenPopover'

interface Props {
  /** "TASK-012", and what it is: "Search · AO". */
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
 * An order for later in a panel (REWORK_PLAN section 2): what it is, with Start now and Stop, then when it
 * starts and ends as times with the countdown, each a click from the When popover that moves it in place.
 */
export default function ScheduledOrder({ name, what, startAt, endAt, now, onMove, onStartNow, onStop }: Props) {
  const [at, setAt] = useState<{ x: number; y: number } | null>(null)
  const open = (e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect()
    setAt({ x: r.left, y: r.bottom + 2 })
  }
  return (
    <>
      <Prop label={name}>
        <span className="prop-text">{what}</span>
        <RowButton onClick={onStartNow} title="Start it now">
          Start now
        </RowButton>
        <RowButton onClick={onStop} title="Stop it before it starts">
          Stop
        </RowButton>
      </Prop>
      <Prop label="Starts">
        <button className="prop-time" onClick={open} title="Change when it starts and ends">
          {timeText(startAt, now)}
          <span className="prop-meta">in {leftText(startAt - now)}</span>
        </button>
      </Prop>
      <Prop label="Ends">
        <button className="prop-time" onClick={open} title="Change when it starts and ends">
          {endAt ? timeText(endAt, now) : 'When done'}
          {endAt && <span className="prop-meta">after {leftText(endAt - startAt)}</span>}
        </button>
      </Prop>
      {at && (
        <WhenPopover
          x={at.x}
          y={at.y}
          start={startField(startAt, now)}
          end={endField(endAt, now)}
          now={now}
          verb="Move"
          onSet={onMove}
          onClose={() => setAt(null)}
        />
      )}
    </>
  )
}
