import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { fullText, MAX_AHEAD_S, whileText, type When } from '../data/when'
import './WhenPopover.css'

interface Props {
  /** Where it opens: under this point, in window pixels. */
  x: number
  y: number
  /** What it opens with, on the node's clock: no start is now, no end is until done. */
  startAt?: number
  endAt?: number
  /** The node's clock, in seconds. */
  now: number
  /** What it sets, once it reads right. */
  onSet: (w: When) => void
  onClose: () => void
  /** What the button says: "Set" for the next order, "Move" for one already given. */
  verb?: string
}

export const pad = (n: number) => String(n).padStart(2, '0')
/** A day at local midnight, so days compare as numbers. */
export const dayOf = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate())
export const hhmm = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`
export const ddmmyyyy = (d: Date) => `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()}`
/** "01/11/2026" as a day, or null if it isn't a real one ("31/02/2026"). */
export const readDate = (text: string) => {
  const [d, m, y] = text.split('/').map(Number)
  const day = new Date(y, m - 1, d)
  return text && day.getDate() === d && day.getMonth() === m - 1 ? day : null
}
/** A day and an "HH:MM", as seconds. */
export const join = (day: Date, time: string) => {
  const [h, m] = time.split(':').map(Number)
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), h, m).getTime() / 1000
}

/**
 * When an order starts and ends: a small scheduler. Now or later; for later, a date as 01/11/2026 and a
 * time as 14:30; and, if it shouldn't run until done, the time it ends (on its start's day, or the next
 * if earlier). The line at the foot says what is set, in full, or why it can't be.
 */
export default function WhenPopover({ x, y, startAt, endAt, now, onSet, onClose, verb = 'Set' }: Props) {
  const box = useRef<HTMLDivElement>(null)
  // Later, by default a quarter of an hour ahead on the five minutes.
  const soon = new Date(Math.ceil((now + 900) / 300) * 300 * 1000)
  const opened = startAt && startAt > now ? new Date(startAt * 1000) : null

  const [later, setLater] = useState(opened !== null)
  const [date, setDate] = useState(ddmmyyyy(opened ?? soon))
  const [time, setTime] = useState(hhmm(opened ?? soon))
  const [ends, setEnds] = useState(endAt !== undefined)
  const [endTime, setEndTime] = useState(endAt ? hhmm(new Date(endAt * 1000)) : hhmm(new Date(((opened ?? soon).getTime() / 1000 + 3600) * 1000)))
  const [pos, setPos] = useState({ left: x, top: y })

  // What it reads as: a start (null for now), an end, and why not.
  const day = readDate(date)
  const start = later && time && day ? join(day, time) : null
  const from = start ?? now
  let end: number | null = null
  if (ends && endTime) {
    end = join(dayOf(new Date(from * 1000)), endTime)
    if (end <= from) end += 86400
  }
  const why =
    later && !day ? 'Not a date: 01/11/2026' : later && !time ? 'Not a time: 14:30' : start !== null && start <= now ? 'That is in the past' : start !== null && start > now + MAX_AHEAD_S ? 'More than 7 days ahead' : ends && !endTime ? 'Pick when it ends' : null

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

  const set = () => {
    if (why) return
    onSet({ start: start === null ? null : { at: start }, end: end === null ? null : { at: end } })
    onClose()
  }

  return createPortal(
    <div
      ref={box}
      className="when-pop"
      role="dialog"
      aria-label="When"
      style={pos}
      onKeyDown={(ev) => {
        if (ev.key === 'Escape') {
          ev.stopPropagation()
          onClose()
        } else if (ev.key === 'Enter') {
          ev.preventDefault()
          set()
        }
      }}
    >
      <div className="when-pop__seg" role="radiogroup" aria-label="Starts">
        <button type="button" role="radio" aria-checked={!later} onClick={() => setLater(false)}>
          Now
        </button>
        <button type="button" role="radio" aria-checked={later} onClick={() => setLater(true)}>
          Later
        </button>
      </div>

      {later && (
        <>
          <div className="when-pop__row">
            <span className="when-pop__label">Starts</span>
            <Segments value={date} sep="/" parts={DATE} onChange={setDate} label="Start date" autoFocus />
            <Segments value={time} sep=":" parts={TIME} onChange={setTime} label="Start time" />
          </div>
        </>
      )}

      <div className="when-pop__row">
        <span className="when-pop__label">Ends</span>
        <input type="checkbox" className="when-pop__check" aria-label="Ends at a time" checked={ends} onChange={(e) => setEnds(e.target.checked)} />
        {ends ? (
          <Segments value={endTime} sep=":" parts={TIME} onChange={setEndTime} label="End time" />
        ) : (
          <span className="when-pop__quiet">When done</span>
        )}
      </div>

      <div className={`when-pop__reading${why ? ' when-pop__reading--bad' : ''}`}>
        {why ??
          [
            start === null ? 'Now' : `${fullText(start)} · in ${whileText(start - now)}`,
            end !== null && `ends ${new Date(end * 1000).toDateString() === new Date(from * 1000).toDateString() ? hhmm(new Date(end * 1000)) : fullText(end)}, ${whileText(end - from)}`,
          ]
            .filter(Boolean)
            .join(' · ')}
      </div>

      <div className="when-pop__foot">
        <button type="button" className="btn prop-button" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn prop-button prop-button--primary" disabled={!!why} onClick={set}>
          {verb}
        </button>
      </div>
    </div>,
    document.body,
  )
}

/** The part before or after this one in the scheduler, so a date typed in full runs on into its time. */
function step(from: HTMLInputElement, by: number) {
  const all = [...(from.closest('.when-pop')?.querySelectorAll<HTMLInputElement>('.when-pop__hm') ?? [])]
  all[all.indexOf(from) + by]?.focus()
}

export interface Part {
  /** How many figures it takes, its range, and how far ↑ and ↓ move it. */
  len: number
  min: number
  max: number
  step: number
  name: string
}
export const DATE: Part[] = [
  { len: 2, min: 1, max: 31, step: 1, name: 'day' },
  { len: 2, min: 1, max: 12, step: 1, name: 'month' },
  { len: 4, min: 2000, max: 2099, step: 1, name: 'year' },
]
export const TIME: Part[] = [
  { len: 2, min: 0, max: 23, step: 1, name: 'hours' },
  { len: 2, min: 0, max: 59, step: 5, name: 'minutes' },
]

/**
 * A date (01/11/2026) or a time of day in 24 hours (14:30), as a desktop field has them: each part typed,
 * moving on to the next once it has its figures, or moved with ↑ and ↓; typing over a full part starts it
 * again. It says "" while any part isn't whole and in range.
 */
export function Segments(props: { value: string; sep: string; parts: Part[]; onChange: (v: string) => void; label: string; autoFocus?: boolean }) {
  const { value, sep, parts, onChange, label, autoFocus } = props
  const [vals, setVals] = useState(() => (value ? value.split(sep) : parts.map(() => '')))
  const put = (i: number, v: string) => {
    const next = vals.map((x, j) => (j === i ? v : x))
    setVals(next)
    const whole = next.every((x, j) => x.length === parts[j].len && Number(x) >= parts[j].min && Number(x) <= parts[j].max)
    onChange(whole ? next.join(sep) : '')
  }
  const fill = (i: number, n: number) => String(n).padStart(parts[i].len, '0')
  return (
    <span className="field when-pop__time" role="group" aria-label={label}>
      {parts.map((p, i) => (
        <span key={p.name} className="when-pop__part">
          {i > 0 && sep}
          <input
            value={vals[i]}
            inputMode="numeric"
            spellCheck={false}
            className="when-pop__hm"
            style={{ width: p.len * 7 + 2 }}
            aria-label={`${label}, ${p.name}`}
            autoFocus={autoFocus && i === 0}
            // Clicked or reached, its figures are selected, so what is typed replaces them.
            onFocus={(e) => e.target.select()}
            onMouseUp={(e) => {
              e.preventDefault()
              e.currentTarget.select()
            }}
            // Read from the field, not from the render: a full part moves the focus on before the next render.
            onBlur={(e) => {
              const v = e.target.value
              if (v !== '' && v.length < p.len) put(i, fill(i, Math.min(p.max, Math.max(p.min, Number(v)))))
            }}
            onChange={(e) => {
              const digits = e.target.value.replace(/\D/g, '')
              const typed = ((e.nativeEvent as InputEvent).data ?? '').replace(/\D/g, '')
              const next = digits.length > p.len ? typed || digits.slice(-p.len) : digits
              put(i, next)
              if (next.length === p.len) step(e.target, 1)
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
                e.preventDefault()
                const span = p.max - p.min + 1
                const n = Math.round((Number(vals[i] || p.min) + (e.key === 'ArrowUp' ? p.step : -p.step)) / p.step) * p.step
                put(i, fill(i, p.min + ((((n - p.min) % span) + span) % span)))
              } else if (e.key === 'Backspace' && vals[i] === '') step(e.currentTarget, -1)
              else if ((e.key === sep || e.key === '.' || e.key === '-') && vals[i] !== '') {
                e.preventDefault()
                step(e.currentTarget, 1)
              }
            }}
          />
        </span>
      ))}
    </span>
  )
}
