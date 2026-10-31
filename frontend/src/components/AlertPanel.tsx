import type { CSSProperties } from 'react'
import { ALERT_LEVEL_LABEL, byUrgency, isActive, type Alert } from '../data/alerts'
import { ago } from '../data/tracks'
import type { MenuTarget } from '../lib/menus'
import { ALERT_VAR } from '../lib/tokens'
import './AlertPanel.css'

/** Cleared alerts shown beneath the active ones. The node keeps them all; the panel needn't. */
const HISTORY = 20

interface Props {
  alerts: Alert[]
  /** Simulation clock, for alert ages. */
  time: number
  selectedId: string | null
  /** Selects the alert's subject: "what's wrong" is one click from "where". */
  onSelect: (subjectId: string) => void
  onAcknowledge: (alertId: string) => void
  /** Right-click on a row: App decides what that row's menu holds. */
  onMenu: (e: React.MouseEvent, target: MenuTarget) => void
}

/**
 * Most urgent first. An active alert shows a level-coloured dot, filled until acknowledged and a
 * ring after; a cleared one recedes, and is kept only as recent history.
 */
export default function AlertPanel({ alerts, time, selectedId, onSelect, onAcknowledge, onMenu }: Props) {
  if (!alerts.length) {
    return <p className="sidebar__empty">No alerts. Zone breaches and asset health will show here.</p>
  }
  const sorted = [...alerts].sort(byUrgency)
  const shown = [...sorted.filter(isActive), ...sorted.filter((a) => !isActive(a)).slice(0, HISTORY)]
  return (
    <div className="sidebar__list">
      {shown.map((a) => {
        const active = isActive(a)
        const classes = [
          'row',
          'alert-row',
          a.subjectId === selectedId && 'row--selected',
          !active && 'row--stale',
          a.acknowledged && 'alert-row--acknowledged',
        ]
        return (
          <div
            key={a.id}
            className={classes.filter(Boolean).join(' ')}
            onContextMenu={(e) => onMenu(e, { type: 'alert', id: a.id })}
          >
            <button
              className="alert-row__select"
              title={`${ALERT_LEVEL_LABEL[a.level]}: ${a.subject} ${a.detail}`}
              onClick={() => onSelect(a.subjectId)}
            >
              <span className="dot alert-row__dot" style={{ '--level': ALERT_VAR[a.level] } as CSSProperties} />
              <span className="row__main">
                <span className="row__name">{a.subject}</span>
                <span className="row__meta">{a.rule}</span>
              </span>
            </button>
            {active && !a.acknowledged ? (
              <button className="btn alert-row__ack" onClick={() => onAcknowledge(a.id)}>
                Ack
              </button>
            ) : (
              <span className="mono row__value">{active ? ago(time, a.raisedAt) : 'cleared'}</span>
            )}
          </div>
        )
      })}
    </div>
  )
}
