import type { CSSProperties } from 'react'
import { ALERT_LEVEL_LABEL, byUrgency, isActive, type Alert } from '../data/alerts'
import { agoShort } from '../data/tracks'
import type { MenuTarget } from '../lib/menus'
import { ALERT_VAR } from '../lib/tokens'
import { byText } from '../lib/byText'
import DataTable, { type Column } from './DataTable'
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

  // A cleared alert's age is how long ago it cleared: the history reads as "what just happened".
  const since = (a: Alert) => (isActive(a) ? a.raisedAt : a.clearedAt ?? a.raisedAt)
  const columns: Column<Alert>[] = [
    {
      label: '',
      width: '6px',
      cell: (a) => (
        <span
          className={`dot alert-dot${a.acknowledged && isActive(a) ? ' alert-dot--acknowledged' : ''}`}
          style={{ '--level': ALERT_VAR[a.level] } as CSSProperties}
        />
      ),
    },
    { label: 'Subject', width: '84px', primary: true, cell: (a) => <span>{a.subject}</span>, sort: (x, y) => byText(x.subject, y.subject) },
    { label: 'Alert', width: 'minmax(0, 1fr)', cell: (a) => <span>{a.rule}</span>, sort: (x, y) => byText(x.rule, y.rule) },
    {
      label: 'Age',
      width: '44px',
      align: 'right',
      numeric: true,
      cell: (a) =>
        isActive(a) && !a.acknowledged ? (
          <button
            className="btn table__action"
            onClick={(e) => {
              e.stopPropagation()
              onAcknowledge(a.id)
            }}
          >
            Ack
          </button>
        ) : (
          agoShort(time, since(a))
        ),
      // Ascending is the newest first, as an age column reads.
      sort: (x, y) => since(y) - since(x),
    },
  ]

  return (
    <DataTable
      id="alerts"
      columns={columns}
      groups={[
        { key: 'active', label: 'Active', rows: sorted.filter(isActive) },
        { key: 'recent', label: 'Cleared', rows: sorted.filter((a) => !isActive(a)).slice(0, HISTORY) },
      ]}
      rowKey={(a) => a.id}
      isSelected={(a) => a.subjectId === selectedId}
      rowClass={(a) => !isActive(a) && 'row--stale'}
      rowTitle={(a) => `${ALERT_LEVEL_LABEL[a.level]}: ${a.subject} ${a.detail}`}
      onSelect={(a) => onSelect(a.subjectId)}
      onMenu={(e, a) => onMenu(e, { type: 'alert', id: a.id })}
    />
  )
}
