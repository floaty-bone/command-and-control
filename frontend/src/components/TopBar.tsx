import type { CSSProperties } from 'react'
import type { AlertLevel } from '../data/alerts'
import { ALERT_VAR } from '../lib/tokens'
import { useState } from 'react'
import type { Link, Peer } from '../lib/useNodePicture'
import type { HeldData } from '../data/onboard'
import LinkPopover, { type Impairment } from './LinkPopover'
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
  /** No snapshot yet: the node is being reached, or its picture is on its way. */
  connecting?: boolean
  /** Other nodes in the mesh. */
  peers: Peer[]
  link: Link
  /** What each node holds and is, for the popover's detail lines. */
  held: Map<string, HeldData>
  onSetLink: (impairment: Impairment, node?: string) => void
  onOpenAlerts: () => void
  /** Some of the picture is made up by a simulator (`indicators.simulated`), and so says so. */
  simulated: boolean
  /** Some of it is an exercise (`indicators.exercise`). */
  exercise: boolean
}

export default function TopBar({ tasks, alerts, alertLevel, linksDown, nodeOffline, connecting, peers, link, held, onSetLink, onOpenAlerts, simulated, exercise }: Props) {
  const [linkOpen, setLinkOpen] = useState(false)
  // A revoked node is out on purpose, not unreachable.
  const unreachable = peers.filter((p) => !p.up && !p.revoked)
  // This node and the peers it can reach.
  const nodes = 1 + peers.filter((p) => p.up).length
  return (
    <header className="topbar">
      <div className="topbar__left">
        {/* The star emblem: a five-pointed star tipped 12° left, with a V cut through it. */}
        <svg className="topbar__logo" viewBox="0.6 2.2 36.4 36.4" aria-hidden="true">
          <path
            transform="rotate(-12 20 21)"
            d="M18.57 28.47 Q18.79 29.14 18.22 29.55 L8.83 36.37 L13.1 23.24 L1.93 15.13 L13.53 15.13 Q14.23 15.13 14.45 15.8 Z M20 2 L23.3 12.16 Q23.52 12.83 23.3 13.49 L20.22 22.99 Q20 23.65 19.78 22.99 L16.7 13.49 Q16.48 12.83 16.7 12.16 Z M25.55 15.8 Q25.77 15.13 26.47 15.13 L38.07 15.13 L26.9 23.24 L31.17 36.37 L21.78 29.55 Q21.21 29.14 21.43 28.47 Z"
          />
        </svg>
      </div>
      {/* The status strip: one joined row of flat cells, Live's transport bar in miniature. Each
          cell's LED carries its state; the count is the bright text, the noun stays quiet. */}
      <div className="topbar__status">
        {/* Not real: said once, quietly, for as long as any of the picture is simulated. */}
        {simulated && <span className="topbar__cell topbar__cell--quiet">Simulated</span>}
        {exercise && <span className="topbar__cell topbar__cell--quiet">Exercise</span>}
        {/* Visible from any tab, and one click from the list: an alert shouldn't depend on the
            operator happening to have the right panel open. */}
        {alerts > 0 && alertLevel && (
          <button className="topbar__cell topbar__cell--button" onClick={onOpenAlerts}>
            <span className="topbar__led" style={{ background: ALERT_VAR[alertLevel] } as CSSProperties} />
            <Count n={alerts} one="Alert" many="Alerts" />
          </button>
        )}
        {tasks > 0 && (
          <span className="topbar__cell">
            <Count n={tasks} one="Task" many="Tasks" />
          </span>
        )}
        {/* One cell for the fleet's links: green and silent while everything is reporting, amber
            and counting while anything has gone quiet. With other nodes in the mesh, it opens the
            link: who is reachable, and how the link is set. */}
        {!nodeOffline && peers.length > 0 ? (
          <span className="topbar__link">
            <button
              className="topbar__cell topbar__cell--button"
              aria-expanded={linkOpen}
              onClick={() => setLinkOpen((o) => !o)}
            >
              {unreachable.length > 0 || link.impairment.cut ? (
                <>
                  <span className="topbar__led topbar__led--pending" />
                  {unreachable.length === 1 ? (
                    `${capitalise(unreachable[0].role)} node unreachable`
                  ) : unreachable.length > 1 ? (
                    <Count n={unreachable.length} one="node" many="nodes unreachable" />
                  ) : (
                    'Link cut'
                  )}
                </>
              ) : linksDown > 0 ? (
                <>
                  <span className="topbar__led topbar__led--pending" />
                  <Count n={linksDown} one="link down" many="links down" />
                </>
              ) : (
                <>
                  <span className="topbar__led topbar__led--active" />
                  Live
                  <span className="topbar__sep" />
                  <Count n={nodes} one="node" many="nodes" />
                </>
              )}
            </button>
            {linkOpen && <LinkPopover peers={peers} link={link} held={held} onSet={onSetLink} onClose={() => setLinkOpen(false)} />}
          </span>
        ) : nodeOffline ? (
          <span className="topbar__cell">
            <span className="topbar__led topbar__led--pending" />
            Node offline
          </span>
        ) : connecting ? (
          <span className="topbar__cell">
            <span className="topbar__led topbar__led--pending topbar__led--busy" />
            Connecting…
          </span>
        ) : linksDown > 0 ? (
          <span className="topbar__cell">
            <span className="topbar__led topbar__led--pending" />
            <Count n={linksDown} one="link down" many="links down" />
          </span>
        ) : (
          <span className="topbar__cell">
            <span className="topbar__led topbar__led--active" />
            Live
          </span>
        )}
      </div>
    </header>
  )
}

/** A count and its noun: the number bright, the word quiet. */
function Count({ n, one, many }: { n: number; one: string; many: string }) {
  return (
    <span>
      <span className="topbar__count">{n}</span> {n === 1 ? one : many}
    </span>
  )
}

function capitalise(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1)
}
