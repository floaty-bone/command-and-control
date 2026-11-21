import { useEffect, useLayoutEffect, useRef } from 'react'
import { kindLabel, type Asset } from '../data/assets'
import { PLATFORM_LABEL } from '../data/contacts'
import { DISPOSITION_LABEL } from '../data/disposition'
import { iffOf } from '../data/identity'
import { HEALTH_DOT, HEALTH_LABEL, healthOf } from '../data/health'
import { activity, targetLabel, TASK_DEFS, type Task } from '../data/tasks'
import { timeText } from '../data/when'
import { ago, flagsOf, isStale, uncertaintyAt, type Track } from '../data/tracks'
import { plusMinus } from '../data/uncertainty'
import { activeAt, limitsText, ZONE_KIND_LABEL, type Zone } from '../data/zones'
import { DISPOSITION_VAR } from '../lib/tokens'
import { PowerBar } from './Telemetry'
import './HoverCard.css'

/** What it answered when asked, for an air track an interrogator has asked: `IFF M5 ✓`, or `No IFF reply`. */
function iffWords(t: Track, time: number) {
  const iff = iffOf(t.transponder, time)
  return !iff || iff.text === '—' ? '' : iff.text === 'None' ? 'No IFF reply' : `IFF ${iff.text}`
}

interface Props {
  /** The asset or track under the pointer, already looked up so the card reads the live values. */
  asset: Asset | null
  task: Task | null
  /** Its next order for later, if it has one. */
  next?: Task | null
  track: Track | null
  /** A zone under the pointer, when it has times in force or levels to tell. */
  zone?: Zone | null
  /** A planned route's point: why it is there, then its height, when and what is left. */
  routePoint?: { title: string; values: string } | null
  time: number
  /** Where the pointer was when the card opened, in window pixels. */
  x: number
  y: number
}

const OFFSET = 12

/** The few facts worth a glance, beside the pointer: no click, no panel. Never takes the pointer. */
export default function HoverCard({ asset, task, next, track, zone, routePoint, time, x, y }: Props) {
  const ref = useRef<HTMLDivElement>(null)
  const at = useRef({ x, y })

  // Follows the pointer directly, not through React: the card re-renders on the clock, not the mouse.
  const place = () => {
    const el = ref.current
    if (!el) return
    const { width, height } = el.getBoundingClientRect()
    const { x: px, y: py } = at.current
    const left = px + OFFSET + width > window.innerWidth - 4 ? px - OFFSET - width : px + OFFSET
    const top = py + OFFSET + height > window.innerHeight - 4 ? py - OFFSET - height : py + OFFSET
    el.style.transform = `translate(${Math.max(4, left)}px, ${Math.max(4, top)}px)`
  }

  useLayoutEffect(() => {
    at.current = { x, y }
    place()
  }, [x, y, asset?.id, track?.id, zone?.id, routePoint?.title])

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      at.current = { x: e.clientX, y: e.clientY }
      place()
    }
    window.addEventListener('pointermove', onMove)
    return () => window.removeEventListener('pointermove', onMove)
  }, [])

  if (asset) {
    const health = healthOf(asset)
    const offline = health === 'offline'
    return (
      <div ref={ref} className="hover-card" role="tooltip">
        <div className="hover-card__title">
          <span className={`dot dot--${HEALTH_DOT[health]}`} />
          <span className="code">{asset.callsign}</span>
        </div>
        <div className="hover-card__meta">
          {kindLabel(asset)} · {offline || asset.source ? HEALTH_LABEL[health] : activity(asset, task, time)}
        </div>
        {/* What it will do next, and when: an order for later isn't visible on the map until it starts. */}
        {next?.startAt && (
          <div className="hover-card__meta">
            {[TASK_DEFS[next.spec.type].label, targetLabel(next.spec)].filter(Boolean).join(' ')} at {timeText(next.startAt, time)}
          </div>
        )}
        {/* A speed we aren't being told is worse than none, so an offline asset shows no figures. */}
        {!offline && (
          <div className="mono hover-card__values">
            {Math.round(asset.speed)} kn
            {!asset.source && (
              <>
                {' · '}
                <PowerBar source={asset.power} pct={asset.battery} />
                {Math.round(asset.battery)}%
              </>
            )}
          </div>
        )}
      </div>
    )
  }

  if (track) {
    const uncertain = uncertaintyAt(track, time)
    return (
      <div ref={ref} className={`hover-card${isStale(track, time) ? ' hover-card--stale' : ''}`} role="tooltip">
        <div className="hover-card__title">
          <span className="dot" style={{ background: DISPOSITION_VAR[track.disposition] }} />
          <span className="code">{track.name}</span>
        </div>
        <div className="hover-card__meta">
          {[PLATFORM_LABEL[track.platform], iffWords(track, time), DISPOSITION_LABEL[track.disposition], ...flagsOf(track)].filter(Boolean).join(' · ')}
          {track.source && ` · ${track.source}`}
        </div>
        <div className="mono hover-card__values">
          {[uncertain && plusMinus(uncertain), `${Math.round(track.speed)} kn`, ago(time, track.lastSeen)].filter(Boolean).join(' · ')}
        </div>
      </div>
    )
  }

  if (zone) {
    return (
      <div ref={ref} className={`hover-card${activeAt(zone, time) ? '' : ' hover-card--stale'}`} role="tooltip">
        <div className="hover-card__title">{zone.name}</div>
        <div className="hover-card__meta">{[ZONE_KIND_LABEL[zone.kind], zone.hostile && 'Hostile'].filter(Boolean).join(' · ')}</div>
        <div className="mono hover-card__values">{limitsText(zone, time)}</div>
      </div>
    )
  }

  if (routePoint) {
    return (
      <div ref={ref} className="hover-card" role="tooltip">
        <div className="hover-card__title">{routePoint.title}</div>
        <div className="mono hover-card__values">{routePoint.values}</div>
      </div>
    )
  }

  return null
}
