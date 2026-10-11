import type { CSSProperties } from 'react'
import logo from '../assets/image.svg'
import type { AlertLevel } from '../data/alerts'
import { ALERT_VAR } from '../lib/tokens'
import './TopBar.css'

interface Props {
  /** Orders currently live across the fleet. */
  tasks: number
  /** Alerts needing attention, and the most severe of their levels. */
  alerts: number
  alertLevel: AlertLevel | null
  onOpenAlerts: () => void
}

export default function TopBar({ tasks, alerts, alertLevel, onOpenAlerts }: Props) {
  return (
    <header className="topbar">
      <div className="topbar__left">
        <span className="topbar__logo-wrap">
          <img className="topbar__logo" src={logo} alt="" />
        </span>
      </div>
      <div className="topbar__right">
        {/* Visible from any tab, and one click from the list: an alert shouldn't depend on the
            operator happening to have the right panel open. */}
        {alerts > 0 && alertLevel && (
          <button className="badge badge--button" onClick={onOpenAlerts}>
            <span className="dot" style={{ background: ALERT_VAR[alertLevel] } as CSSProperties} />
            {alerts} {alerts === 1 ? 'Alert' : 'Alerts'}
          </button>
        )}
        {tasks > 0 && (
          <span className="badge">
            {tasks} {tasks === 1 ? 'Task' : 'Tasks'}
          </span>
        )}
        <span className="badge">
          <span className="dot dot--active" /> Live
        </span>
      </div>
    </header>
  )
}
