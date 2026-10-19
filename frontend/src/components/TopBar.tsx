import type { CSSProperties } from 'react'
import logo from '../assets/image.svg'
import type { AlertLevel } from '../data/alerts'
import { ALERT_VAR } from '../lib/tokens'
import type { Peer } from '../lib/useNodePicture'
import './TopBar.css'

interface Props {
  /** Orders currently live across the fleet. */
  tasks: number
  /** Alerts needing attention, and the most severe of their levels. */
  alerts: number
  alertLevel: AlertLevel | null
  /** Fleet links that have timed out, which the Live badge reports (Lattice's data-link indicator). */
  linksDown: number
  /** The link to the node is down: what is shown is the last picture received. */
  nodeOffline: boolean
  /** Other nodes in the mesh. */
  peers: Peer[]
  onOpenAlerts: () => void
}

export default function TopBar({ tasks, alerts, alertLevel, linksDown, nodeOffline, peers, onOpenAlerts }: Props) {
  const unreachable = peers.filter((p) => !p.up)
  // This node and the peers it can reach.
  const nodes = 1 + peers.filter((p) => p.up).length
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
        {/* One badge for the fleet's links: green and silent while everything is reporting, amber
            and counting while anything has gone quiet. */}
        {nodeOffline ? (
          <span className="badge">
            <span className="dot dot--pending" /> Node offline
          </span>
        ) : unreachable.length > 0 ? (
          <span className="badge">
            <span className="dot dot--pending" />{' '}
            {unreachable.length === 1 ? `${capitalise(unreachable[0].role)} node unreachable` : `${unreachable.length} nodes unreachable`}
          </span>
        ) : linksDown > 0 ? (
          <span className="badge">
            <span className="dot dot--pending" /> {linksDown} {linksDown === 1 ? 'link' : 'links'} down
          </span>
        ) : (
          <span className="badge">
            <span className="dot dot--active" /> Live{peers.length > 0 && ` · ${nodes} nodes`}
          </span>
        )}
      </div>
    </header>
  )
}

function capitalise(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1)
}
