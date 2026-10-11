import type { ReactElement } from 'react'
import type { AlertLevel } from '../data/alerts'
import './IconRail.css'

export type RailTab = 'assets' | 'tracks' | 'zones' | 'alerts' | 'tasks'

interface Props {
  tab: RailTab
  collapsed: boolean
  /** Tracks some sensor holds right now. */
  trackCount: number
  /** Alerts needing attention, and the most severe of their levels for the badge colour. */
  alertCount: number
  alertLevel: AlertLevel | null
  taskCount: number
  onSelect: (tab: RailTab) => void
}

/* Drawn rather than typed: a text glyph inherits a font's own weight and metrics and
   lands off-centre at small sizes. These share one stroke weight and one 20px box. */
const ICON: Record<RailTab, ReactElement> = {
  assets: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M10 2.6 17.4 10 10 17.4 2.6 10z" />
    </svg>
  ),
  // A reticle: what the fleet's sensors are looking at.
  tracks: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <circle cx="10" cy="10" r="5" />
      <path d="M10 2.5v3M10 14.5v3M2.5 10h3M14.5 10h3" />
    </svg>
  ),
  // A drawn area: an irregular polygon, like the zones themselves.
  zones: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M4 5.5 12.5 3.5 16.5 10 13 16.5 4.5 14.5z" strokeLinejoin="round" strokeDasharray="2.6 1.6" />
    </svg>
  ),
  // A warning triangle.
  alerts: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M10 3 17.5 16.5h-15z" strokeLinejoin="round" />
      <path d="M10 8.25v3.75M10 14.4v.1" />
    </svg>
  ),
  tasks: (
    <svg viewBox="0 0 20 20" aria-hidden="true">
      <path d="M3.5 6h13M3.5 10h13M3.5 14h8" />
    </svg>
  ),
}

/** Left nav dock: icon buttons pick what the track-list panel shows. */
export default function IconRail({ tab, collapsed, trackCount, alertCount, alertLevel, taskCount, onSelect }: Props) {
  const item = (key: RailTab, label: string, badge?: number, tone?: AlertLevel | null) => (
    <button
      key={key}
      className="rail__btn"
      aria-label={label}
      aria-pressed={!collapsed && tab === key}
      title={label}
      onClick={() => onSelect(key)}
    >
      {ICON[key]}
      {!!badge && <span className={`rail__badge${tone ? ` rail__badge--${tone}` : ''}`}>{badge}</span>}
    </button>
  )

  return (
    <nav className="rail">
      {item('assets', 'Assets')}
      {item('tracks', 'Tracks', trackCount || undefined)}
      {item('zones', 'Zones')}
      {item('alerts', 'Alerts', alertCount || undefined, alertLevel)}
      {item('tasks', 'Tasks', taskCount || undefined)}
    </nav>
  )
}
