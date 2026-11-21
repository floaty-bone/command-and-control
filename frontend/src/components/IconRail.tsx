import type { ReactElement } from 'react'
import type { AlertLevel } from '../data/alerts'
import './IconRail.css'

export const RAIL_TABS = ['assets', 'tracks', 'zones', 'alerts', 'tasks', 'agent', 'settings'] as const
export type RailTab = (typeof RAIL_TABS)[number]

interface Props {
  tab: RailTab
  collapsed: boolean
  /** Tracks some sensor holds right now. */
  trackCount: number
  /** Alerts needing attention, and the most severe of their levels for the badge colour. */
  alertCount: number
  alertLevel: AlertLevel | null
  taskCount: number
  /** The agent is working on an ask. */
  agentWorking: boolean
  onSelect: (tab: RailTab) => void
}

/* Drawn rather than typed: a text glyph inherits a font's own weight and metrics and lands off-centre
   at small sizes. Teenage Engineering's pictogram language: flat geometry, a 1px line for the outline
   and a small solid square (`.s`) for the one part that matters. One 15px box, every straight line on
   a half-pixel and every solid on whole pixels, so both land on exact rows of pixels. */
const ICON: Record<RailTab, ReactElement> = {
  // A diamond with a solid core: one asset.
  assets: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M7.5 1.5 13.5 7.5 7.5 13.5 1.5 7.5z" />
      <rect className="s" x="6" y="6" width="3" height="3" />
    </svg>
  ),
  // A viewfinder: four corner brackets round a solid point, what the sensors hold.
  tracks: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1.5 5V1.5H5M10 1.5h3.5V5M13.5 10v3.5H10M5 13.5H1.5V10" />
      <rect className="s" x="6" y="6" width="3" height="3" />
    </svg>
  ),
  // A dashed area with solid corner handles: a drawn zone.
  zones: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M5 2.5h5M5 12.5h5M2.5 5v5M12.5 5v5" strokeDasharray="1 1" />
      <path className="s" d="M1 1h3v3H1zM11 1h3v3h-3zM1 11h3v3H1zM11 11h3v3h-3z" />
    </svg>
  ),
  // A solid warning triangle, the mark cut out of it.
  alerts: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path className="s" fillRule="evenodd" d="M7.5 1 14.5 14H.5zM7 6v4h1V6zM7 11v1.5h1V11z" />
    </svg>
  ),
  // A list: solid square bullets, a line each.
  tasks: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path className="s" d="M1 2h3v3H1zM1 6h3v3H1zM1 10h3v3H1z" />
      <path d="M6 3.5h8M6 7.5h8M6 11.5h5" />
    </svg>
  ),
  // A prompt and a solid block cursor: where the operator asks in plain words.
  agent: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1.5 3.5 5.5 7.5 1.5 11.5" />
      <rect className="s" x="8" y="10" width="6" height="3" />
    </svg>
  ),
  // Three sliders, each with a solid cap: the settings the work is done with (route presets).
  settings: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1 3.5h13M1 7.5h13M1 11.5h13" />
      <path className="s" d="M3 2h3v3H3zM9 6h3v3H9zM5 10h3v3H5z" />
    </svg>
  ),
}

/** Left nav dock: icon buttons pick what the track-list panel shows. */
export default function IconRail({ tab, collapsed, trackCount, alertCount, alertLevel, taskCount, agentWorking, onSelect }: Props) {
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
      {item('agent', agentWorking ? 'Agent (working)' : 'Agent')}
      {/* Settings sit apart at the rail's foot, as an editor's do: used seldom, always in the same place. */}
      <span className="rail__fill" />
      {item('settings', 'Settings')}
    </nav>
  )
}
