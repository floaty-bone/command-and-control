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
   at small sizes. One 15px box and a 1px stroke, every straight line on a half-pixel so it lands on
   exactly one row of pixels: crisp, not antialiased across two. */
const ICON: Record<RailTab, ReactElement> = {
  assets: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M7.5 1.5 13.5 7.5 7.5 13.5 1.5 7.5z" />
    </svg>
  ),
  // A reticle: what the fleet's sensors are looking at.
  tracks: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <circle cx="7.5" cy="7.5" r="4" />
      <path d="M7.5 0v4M7.5 11v4M0 7.5h4M11 7.5h4" />
    </svg>
  ),
  // A drawn area, dashed as the zones' own symbols are.
  zones: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1.5 2.5h12v10h-12z" strokeDasharray="2 2" />
    </svg>
  ),
  // A warning triangle.
  alerts: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M7.5 1.5 14 13.5H1z" />
      <path d="M7.5 5v4M7.5 10v1.5" />
    </svg>
  ),
  tasks: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1 3.5h13M1 7.5h13M1 11.5h8" />
    </svg>
  ),
  // A prompt: where the operator asks in plain words.
  agent: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M2 3.5 6 7.5 2 11.5M7.5 11.5h5.5" />
    </svg>
  ),
  // Sliders: the settings the work is done with (route presets, ROUTE_PLANNING_PLAN step 5.1).
  settings: (
    <svg viewBox="0 0 15 15" aria-hidden="true">
      <path d="M1 3.5h13M1 7.5h13M1 11.5h13" />
      <path d="M4.5 2v3M10.5 6v3M6.5 10v3" />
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
