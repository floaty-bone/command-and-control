import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import type { AgentLimits } from '../gen/c2/v1alpha/api_pb'
import { fullText, whileText } from '../data/when'
import { DATE, ddmmyyyy, hhmm, join, readDate, Segments, TIME } from './WhenPopover'
import './WhenPopover.css'
import './LimitsPopover.css'

/** One of a job's limits, as its cell on the job's row names it. */
export type LimitKind = 'assets' | 'area' | 'orders' | 'until'

/** A job's limits as the operator edits them: what was picked, by id. Empty or zero is no limit. */
export type Bounds = Pick<AgentLimits, 'assetIds' | 'areaId' | 'maxOrders' | 'untilMs'>

interface Props {
  kind: LimitKind
  /** Where it opens: under this point, in window pixels. */
  x: number
  y: number
  bounds: Bounds
  /** Orders the job has given so far. */
  given: number
  /** What there is to pick from. */
  assets: { id: string; name: string }[]
  teams: { id: string; name: string }[]
  zones: { id: string; name: string }[]
  /** The browser's clock, in seconds. */
  now: number
  onSet: (b: Bounds) => void
  onClose: () => void
}

/**
 * One of a running job's limits, edited in place (REWORK_PLAN 3.2): which assets and teams it may
 * order, the zone its orders stay in, how many orders, until when. The same small menu as the
 * scheduler's; Set gives the agent the job's limits with this one changed.
 */
export default function LimitsPopover({ kind, x, y, bounds, given, assets, teams, zones, now, onSet, onClose }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const [picked, setPicked] = useState<string[]>(bounds.assetIds)
  const [area, setArea] = useState(bounds.areaId)
  const [capped, setCapped] = useState(bounds.maxOrders > 0)
  const [cap, setCap] = useState(String(bounds.maxOrders || Math.max(given + 1, 3)))
  const ends = Number(bounds.untilMs)
  const opened = new Date(ends > 0 ? ends : Math.ceil((now + 3600) / 300) * 300 * 1000)
  const [timed, setTimed] = useState(ends > 0)
  const [date, setDate] = useState(ddmmyyyy(opened))
  const [time, setTime] = useState(hhmm(opened))
  const [pos, setPos] = useState({ left: x, top: y })

  const day = readDate(date)
  const until = timed && day && time ? join(day, time) : null
  const count = Number(cap)
  const why =
    kind === 'orders' && capped && !(Number.isInteger(count) && count > 0)
      ? 'A number of orders: 1 or more'
      : kind === 'until' && timed && !day
        ? 'Not a date: 01/11/2026'
        : kind === 'until' && timed && !time
          ? 'Not a time: 14:30'
          : kind === 'until' && until !== null && until <= now
            ? 'That is in the past'
            : null
  const reading =
    why ??
    (kind === 'assets'
      ? picked.length
        ? `Only ${[...teams, ...assets].filter((a) => picked.includes(a.id)).map((a) => a.name).join(', ')}`
        : 'Any asset'
      : kind === 'area'
        ? area
          ? `Its orders stay in ${zones.find((z) => z.id === area)?.name ?? area}`
          : 'Anywhere'
        : kind === 'orders'
          ? capped
            ? `${given} given, ${Math.max(0, count - given)} left`
            : `No limit · ${given} given`
          : until !== null
            ? `${fullText(until)} · in ${whileText(until - now)}`
            : 'No end')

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
    onSet({
      assetIds: kind === 'assets' ? picked : bounds.assetIds,
      areaId: kind === 'area' ? area : bounds.areaId,
      maxOrders: kind === 'orders' ? (capped ? count : 0) : bounds.maxOrders,
      untilMs: kind === 'until' ? BigInt(until === null ? 0 : until * 1000) : bounds.untilMs,
    })
    onClose()
  }
  const tick = (id: string, on: boolean) => setPicked((all) => (on ? [...all, id] : all.filter((a) => a !== id)))

  return createPortal(
    <div
      ref={box}
      className="when-pop limits-pop"
      role="dialog"
      aria-label="Limits"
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
      {kind === 'assets' && (
        <div className="limits-pop__list" role="group" aria-label="Assets it may order">
          {[...teams, ...assets].map((a) => (
            <label key={a.id} className="limits-pop__pick">
              <input type="checkbox" className="when-pop__check" checked={picked.includes(a.id)} onChange={(e) => tick(a.id, e.target.checked)} />
              {a.name}
            </label>
          ))}
        </div>
      )}
      {kind === 'area' && (
        <div className="limits-pop__list" role="radiogroup" aria-label="Where its orders stay">
          {[{ id: '', name: 'Anywhere' }, ...zones].map((z) => (
            <label key={z.id} className="limits-pop__pick">
              <input type="radio" name="limits-area" className="when-pop__check" checked={area === z.id} onChange={() => setArea(z.id)} autoFocus={area === z.id} />
              {z.name}
            </label>
          ))}
        </div>
      )}
      {kind === 'orders' && (
        <div className="when-pop__row">
          <span className="when-pop__label">At most</span>
          <input type="checkbox" className="when-pop__check" aria-label="Limit the orders" checked={capped} onChange={(e) => setCapped(e.target.checked)} />
          {capped ? (
            <input
              className="field limits-pop__count"
              value={cap}
              inputMode="numeric"
              aria-label="Orders at most"
              autoFocus
              onFocus={(e) => e.target.select()}
              onChange={(e) => setCap(e.target.value.replace(/\D/g, ''))}
              onKeyDown={(e) => {
                if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return
                e.preventDefault()
                setCap(String(Math.max(1, (Number(cap) || 0) + (e.key === 'ArrowUp' ? 1 : -1))))
              }}
            />
          ) : (
            <span className="when-pop__quiet">No limit</span>
          )}
        </div>
      )}
      {kind === 'until' && (
        <div className="when-pop__row">
          <span className="when-pop__label">Until</span>
          <input type="checkbox" className="when-pop__check" aria-label="Ends at a time" checked={timed} onChange={(e) => setTimed(e.target.checked)} />
          {timed ? (
            <>
              <Segments value={date} sep="/" parts={DATE} onChange={setDate} label="End date" autoFocus />
              <Segments value={time} sep=":" parts={TIME} onChange={setTime} label="End time" />
            </>
          ) : (
            <span className="when-pop__quiet">No end</span>
          )}
        </div>
      )}

      <div className={`when-pop__reading${why ? ' when-pop__reading--bad' : ''}`}>{reading}</div>

      <div className="when-pop__foot">
        <button type="button" className="btn prop-button" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn prop-button prop-button--primary" disabled={!!why} onClick={set}>
          Set
        </button>
      </div>
    </div>,
    document.body,
  )
}
