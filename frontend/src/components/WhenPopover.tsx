import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { endReading, readEnd, readStart, startAt, startReading, type When } from '../data/when'
import './WhenPopover.css'

interface Props {
  /** Where it opens: under this point, in window pixels. */
  x: number
  y: number
  /** What the fields open with: a start ("", "14:30", "2026-11-02 06:00") and an end ("" for when done). */
  start: string
  end: string
  /** The node's clock, in seconds. */
  now: number
  /** What it sets, once both fields read right. */
  onSet: (w: When) => void
  onClose: () => void
  /** What the button says: "Set" for the next order, "Move" for one already given. */
  verb?: string
}

const STARTS = [
  { label: 'Now', text: '' },
  { label: '+5m', add: 5 },
  { label: '+15m', add: 15 },
  { label: '+1h', add: 60 },
]
const ENDS = ['done', '15m', '1h', '2h']

/**
 * When an order starts and ends (REWORK_PLAN section 2): two fields that take what an operator would
 * write, "14:30", "1h30", "tomorrow 06:00", "0630Z", and say beside them, as they are typed, what they
 * understood or why they can't take it. Enter sets, Esc closes, Tab goes from one to the other; the
 * small buttons fill a field rather than set anything.
 */
export default function WhenPopover({ x, y, start, end, now, onSet, onClose, verb = 'Set' }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const first = useRef<HTMLInputElement>(null)
  const [startText, setStartText] = useState(start)
  const [endText, setEndText] = useState(end)
  const [pos, setPos] = useState({ left: x, top: y })

  const s = readStart(startText, now)
  const from = s.ok ? (startAt(s.value, now) ?? now) : now
  const e = readEnd(endText, now, from)
  const ok = s.ok && e.ok

  useEffect(() => first.current?.select(), [])
  // Kept on screen: moved up or left when it would run off the window's edge.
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
    if (!s.ok || !e.ok) return
    onSet({ start: s.value, end: e.value })
    onClose()
  }
  // "+15m" adds to the start as typed: to its time, or to now.
  const add = (minutes: number) => {
    const base = s.ok && s.value && 'in' in s.value ? s.value.in / 60 : null
    const at = s.ok && s.value && 'at' in s.value ? s.value.at : null
    if (at) {
      const d = new Date((at + minutes * 60) * 1000)
      const pad = (n: number) => String(n).padStart(2, '0')
      setStartText(`${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`)
    } else setStartText(`${(base ?? 0) + minutes}m`)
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
        }
        if (ev.key === 'Enter') {
          ev.preventDefault()
          set()
        }
      }}
    >
      <label className="when-pop__row">
        <span className="when-pop__label">Start</span>
        <input
          ref={first}
          className="field when-pop__field"
          value={startText}
          placeholder="now"
          spellCheck={false}
          aria-invalid={!s.ok}
          onChange={(ev) => setStartText(ev.target.value)}
        />
        <span className={`when-pop__reading${s.ok ? '' : ' when-pop__reading--bad'}`}>{s.ok ? startReading(s.value, now) : s.why}</span>
      </label>
      <div className="when-pop__quick">
        {STARTS.map((q) => (
          <button key={q.label} type="button" className="when-pop__chip" onClick={() => ('add' in q ? add(q.add!) : setStartText(q.text!))}>
            {q.label}
          </button>
        ))}
      </div>
      <label className="when-pop__row">
        <span className="when-pop__label">End</span>
        <input
          className="field when-pop__field"
          value={endText}
          placeholder="done"
          spellCheck={false}
          aria-invalid={!e.ok}
          onChange={(ev) => setEndText(ev.target.value)}
        />
        <span className={`when-pop__reading${e.ok ? '' : ' when-pop__reading--bad'}`}>{e.ok ? endReading(e.value, from) : e.why}</span>
      </label>
      <div className="when-pop__quick">
        {ENDS.map((q) => (
          <button key={q} type="button" className="when-pop__chip" onClick={() => setEndText(q === 'done' ? '' : q)}>
            {q === 'done' ? 'Done' : q}
          </button>
        ))}
      </div>
      <div className="when-pop__foot">
        <span className="when-pop__hint">14:30 · 1h30 · tomorrow 06:00 · 0630Z</span>
        <button type="button" className="btn prop-button" onClick={() => (setStartText(''), setEndText(''))}>
          Clear
        </button>
        <button type="button" className="btn prop-button prop-button--primary" disabled={!ok} onClick={set}>
          {verb}
        </button>
      </div>
    </div>,
    document.body,
  )
}
