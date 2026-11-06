import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { fullText, whileText } from '../data/when'
import type { ZoneWindow } from '../data/zones'
import { DATE, ddmmyyyy, hhmm, join, readDate, Segments, TIME } from './WhenPopover'
import './WhenPopover.css'

interface Props {
  /** Where it opens: under this point, in window pixels. */
  x: number
  y: number
  /** The node's clock, in seconds. */
  now: number
  onAdd: (w: ZoneWindow) => void
  onClose: () => void
}

/**
 * A time a zone is in force (ROUTE_PLANNING_PLAN step 1.1), in the scheduler's fields: a date as 06/11/2026, from
 * 14:00 to 16:30. An end earlier than the start is the next day. The line at the foot says what is set, or why not.
 */
export default function ZoneWindowPopover({ x, y, now, onAdd, onClose }: Props) {
  const box = useRef<HTMLDivElement>(null)
  // By default the next whole hour, for two hours.
  const soon = new Date(Math.ceil(now / 3600) * 3600 * 1000)
  const [date, setDate] = useState(ddmmyyyy(soon))
  const [from, setFrom] = useState(hhmm(soon))
  const [to, setTo] = useState(hhmm(new Date(soon.getTime() + 7200 * 1000)))
  const [pos, setPos] = useState({ left: x, top: y })

  const day = readDate(date)
  const start = day && from ? join(day, from) : null
  let end = day && to ? join(day, to) : null
  if (start !== null && end !== null && end <= start) end += 86400
  const why = !day ? 'Not a date: 06/11/2026' : !from || !to ? 'Not a time: 14:30' : end !== null && end <= now ? 'That is in the past' : null

  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect()
    if (!r) return
    setPos({ left: Math.max(4, Math.min(x, window.innerWidth - r.width - 4)), top: y + r.height > window.innerHeight - 4 ? Math.max(4, y - r.height - 24) : y })
  }, [x, y])
  useEffect(() => {
    const away = (ev: PointerEvent) => !box.current?.contains(ev.target as Node) && onClose()
    window.addEventListener('pointerdown', away)
    return () => window.removeEventListener('pointerdown', away)
  }, [onClose])

  const add = () => {
    if (why || start === null || end === null) return
    onAdd({ start, end })
    onClose()
  }

  return createPortal(
    <div
      ref={box}
      className="when-pop"
      role="dialog"
      aria-label="In force"
      style={pos}
      onKeyDown={(ev) => {
        if (ev.key === 'Escape') {
          ev.stopPropagation()
          onClose()
        } else if (ev.key === 'Enter') {
          ev.preventDefault()
          add()
        }
      }}
    >
      <div className="when-pop__row">
        <span className="when-pop__label">On</span>
        <Segments value={date} sep="/" parts={DATE} onChange={setDate} label="Date" autoFocus />
      </div>
      <div className="when-pop__row">
        <span className="when-pop__label">From</span>
        <Segments value={from} sep=":" parts={TIME} onChange={setFrom} label="From" />
        <span className="when-pop__quiet">–</span>
        <Segments value={to} sep=":" parts={TIME} onChange={setTo} label="To" />
      </div>
      <div className={`when-pop__reading${why ? ' when-pop__reading--bad' : ''}`}>
        {why ?? (start !== null && end !== null ? `${fullText(start)}, ${whileText(end - start)}${start > now ? ` · in ${whileText(start - now)}` : ' · from now'}` : '')}
      </div>
      <div className="when-pop__foot">
        <button type="button" className="btn prop-button" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn prop-button prop-button--primary" disabled={!!why} onClick={add}>
          Add
        </button>
      </div>
    </div>,
    document.body,
  )
}
